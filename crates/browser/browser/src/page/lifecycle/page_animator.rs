//! Blink PageAnimator. Run each rendering step for the whole frame tree
//! before advancing to the next step, preserving the scroll/rAF snapshot.
use super::*;
use foundation::begin_frame::BeginFrameArgs;

pub(in crate::page) struct PageAnimator<'a> {
    pub(in crate::page) state: &'a PageState,
    pub(in crate::page) args: &'a BeginFrameArgs,
}

impl PageAnimator<'_> {
    pub(in crate::page) fn BeginMainFrame(&self) {
        let args = self.args;
        // BeginMainFrame is a rendering opportunity for every attached local
        // frame. Painted frames take it at their paint commit; a frame this
        // update cannot paint (not laid out yet, throttled, or committed
        // after the Page's last paint) takes it here.
        self.state.MainFrame().DidBeginRenderingForUnpaintedFrames();
        let prologue_trace = browser_tracing::span("lifecycle", "Page.BeginMainFramePrologue");
        let render_start = self.state.InteractionEventClock().Now();
        // WindowPerformance::OnBeginMainFrame / SetRenderStartTime of every
        // local frame's Window (event timing is per Window).
        {
            let main = self.state.MainWindowPerformanceTiming().EventTimingSource();
            main.OnBeginMainFrame(args.source_id);
            main.SetRenderStartTimeForPendingEvents(render_start);
        }
        for frame in self.state.MainFrame().FramesInTreeOrder() {
            if Rc::ptr_eq(&frame, self.state.MainFrame()) {
                continue;
            }
            if let Some(performance) = frame
                .window_performance_timing
                .borrow()
                .ExistingEventTimingSource()
            {
                performance.OnBeginMainFrame(args.source_id);
                performance.SetRenderStartTimeForPendingEvents(render_start);
            }
        }
        drop(prologue_trace);
    }

    pub(in crate::page) fn SampleAnimatedImages(&self) -> io::Result<()> {
        let args = self.args;
        // BitmapImage / SVGImage animation: every frame's Document
        // advances its animated images at this BeginFrame.
        for frame in self.state.MainFrame().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let Some(resources) = doc.Resources() else {
                continue;
            };
            if resources.HasAnimatedImages() {
                resources.SampleAnimatedImages(
                    args.frame_time,
                    args.sequence_number,
                    &mut doc.ResourceClient(),
                )?;
            }
        }
        Ok(())
    }

    pub(in crate::page) fn AnimateScrolls(&self) -> io::Result<CompositorTimeTicks> {
        let args = self.args;
        // Page::Animate (page.cc:1524-1532): AutoscrollController::Animate
        // first, then PageAnimator::ServiceScriptedAnimations.
        let mut scroll_trace = browser_tracing::span("lifecycle", "Page.AnimateScrolls");
        let compositor_now = self.state.compositor_executor.TimeTicks(args.frame_time);
        // AutoscrollController::Animate updates selection and invokes the
        // same resident LayoutBox autoscroll on each rendering opportunity,
        // in the frame of the autoscrolling LayoutObject. Script listeners
        // borrow that frame's runtime only for this call.
        let autoscroll_frame = self.state.InteractionEngine().and_then(|engine| engine.AutoscrollAnimationFrame());
        let autoscroll_active = autoscroll_frame.is_some();
        if let Some(frame) = autoscroll_frame {
            // Preserve the compositor clock origin while crossing into
            // Blink's independent source input timestamp value type.
            let autoscroll_now = interaction::events::TimeTicks::FromInternalValue(
                compositor_now.since_origin().InMicroseconds(),
            );
            let result = self.state.WithFrameTurn(frame, |engine, document, script| {
                engine.Apply(
                    frame,
                    interaction::mutation::InteractionMutation::SelectionAutoscroll(autoscroll_now),
                    interaction::mutation::TurnScope::Document(document).WithScript(script),
                )
            });
            if let Some(Err(error)) = result {
                return Err(io::Error::other(error.to_string()));
            }
        }
        scroll_trace.set("autoscroll", autoscroll_active as u8 as f64);
        drop(scroll_trace);
        Ok(compositor_now)
    }

    pub(in crate::page) fn DispatchResizeAndScrollEvents(&self) -> io::Result<Vec<Rc<LocalFrame>>> {
        // PageAnimator::ServiceScriptedAnimations (page_animator.cc:
        // 122-358) runs each HTML "update the rendering" step for every
        // local frame's Document in tree order before the next step.
        //
        // Step 7 (page_animator.cc:248-254): Document::
        // FlushAutofocusCandidates. EnqueueAutofocus queues on the
        // top-level Document (element.cc:617-621), the local root's.
        {
            let _trace = browser_tracing::span("lifecycle", "Page.FlushAutofocusCandidates");
            let root = self.state.MainFrame().state.Identity();
            let result = self.state.WithFrameTurn(root, |engine, document, script| {
                engine.Apply(
                    root,
                    interaction::mutation::InteractionMutation::FlushAutofocusCandidates,
                    interaction::mutation::TurnScope::Document(document).WithScript(script),
                )
            });
            match result {
                None
                | Some(Ok(_))
                | Some(Err(interaction::output::InteractionError::DetachedFrame)) => {}
                Some(Err(error)) => return Err(io::Error::other(error)),
            }
        }
        // Step 8 (page_animator.cc:256-262). Dispatch trusted Window
        // resize events before scroll and rAF, never during layout.
        let frames = self.state.MainFrame().FramesInTreeOrder();
        for frame in &frames {
            if let Some(window) = frame.DomWindow() {
                // Blink: DOMVisualViewport (dom_visual_viewport.cc) uses the Page's
                // VisualViewport only for the main frame. Subframes use their
                // own LocalFrameView, so their resizes cannot resize the Page.
                if window.DispatchResizeEvent() && frame.IsMainFrame() {
                    self.state.visual_viewport.resize_pending.set(true);
                }
            }
        }
        // The outermost frame owns the visual viewport. Dispatch its
        // resize and scroll before requestAnimationFrame, outside layout.
        if let Some(window) = self.state.MainFrame().DomWindow() {
            self.state.visual_viewport.DispatchEvents(&window);
        }
        // Step 9 (page_animator.cc:263-272): the scroll steps, the scroll
        // events each frame's ScrollableAreas queued (they stay off the
        // ordinary task queue so page loading cannot delay scroll-driven
        // lazy loading).
        for frame in &frames {
            if let Some(window) = frame.DomWindow() {
                let _trace = browser_tracing::span("lifecycle", "Page.DispatchPendingScrollEvents");
                window.DispatchScrollEvents();
            }
        }
        Ok(frames)
    }

    pub(in crate::page) fn ServiceScriptedAnimations(
        &self,
        frames: &[Rc<LocalFrame>],
        compositor_now: CompositorTimeTicks,
    ) {
        let args = self.args;
        // Step 11 (page_animator.cc:289-320, EventTimingMatchingHTML is
        // stable): UpdateAnimationsForDocument → LocalFrameView::
        // ServiceScrollAnimations (local_frame_view.cc:3873-3904) ticks
        // the frame's ScrollAnimators and ProgrammaticScrollAnimators
        // (ScrollableArea::ServiceScrollAnimations) and then the document
        // timeline (DocumentAnimations::
        // UpdateAnimationTimingForAnimationFrame, document_animations.cc:
        // 189-207), then dispatches the frame's animation-frame events.
        // Scroll events the tick queues wait for the next frame's step 9;
        // requestAnimationFrame (step 14) observes the new offset.
        {
            let _trace = browser_tracing::span("lifecycle", "Page.ServiceScrollAnimations");
            if self.state.InteractionEngine().is_some_and(|engine| engine.TickAnimations(compositor_now)) {
                self.state.animation_begin_frame_requested.set(true);
            }
        }
        for frame in frames {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if animation::DOCUMENT_ANIMATIONS_ENABLED {
                // PageAnimator::ServiceScriptedAnimations (page_animator.cc:90-99).
                // A navigation can commit after this BeginFrame was issued.
                // Clamp to the new document's zero and apply the Window's
                // time resolution once, before either kind of animation runs.
                let (origin, timeline_time) = {
                    let clock = frame.window_performance_timing.borrow();
                    let time = clock.MonotonicTimeToDOMHighResTimeStamp(args.frame_time);
                    (clock.MonotonicOrigin(), time.max(0.0))
                };
                if animation::CSS_ANIMATIONS_ENABLED {
                    let _trace = browser_tracing::span("lifecycle", "Page.AnimateBeginFrame");
                    let frame_time = origin + std::time::Duration::from_secs_f64(timeline_time * 0.001);
                    self.state.ApplyFrameAnimationMutation(
                        frame,
                        &doc,
                        animation::AnimationMutation::BeginFrame {
                            source_id: args.source_id,
                            begin_frame_sequence: args.sequence_number,
                            frame_time,
                        },
                    );
                }
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::UpdateAnimationTimingForAnimationFrame {
                        timeline_time,
                    },
                );
            }
            // The CSS transition / animation events the timeline update
            // queued, and the other animation-frame events.
            match frame.DomWindow() {
                Some(window) => {
                    window.DispatchAnimationFrameEvents();
                }
                // A Document without a current Window has no listeners;
                // its queue empties.
                None => {
                    doc.document
                        .borrow()
                        .GetDocument()
                        .TakePendingAnimationFrameEvents();
                }
            }
        }
        // ElementFragmentAnchor::Installed enqueues deferred focus as an
        // animation frame task. Focus listeners may run script before rAF.
        for frame in frames {
            frame.ApplyPendingFragmentFocus();
        }
        // Step 14 (page_animator.cc:332-348): every frame's
        // requestAnimationFrame callbacks, after step 11 ran for all of
        // them.
        for frame in frames {
            if frame.CurrentDocument().is_none() {
                continue;
            }
            if let Some(window) = frame.DomWindow() {
                let _trace = browser_tracing::span("lifecycle", "Page.RunAnimationFrameCallbacks");
                window.ServiceScriptedAnimations(args.frame_time);
            }
        }
        if animation::DOCUMENT_ANIMATIONS_ENABLED {
            self.PostAnimate(frames);
        }
    }

    fn PostAnimate(&self, frames: &[Rc<LocalFrame>]) {
        // PageAnimator::PostAnimate (page_animator.cc:334-374) keeps all
        // document clocks locked if any controller has a pending callback.
        let pending_raf = frames.iter().any(|frame| {
            frame.DomWindow().is_some_and(|window| window.HasPendingAnimationFrames())
        });
        for frame in frames {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if doc.animation.borrow().HasScriptAnimations() {
                // PendingAnimations::Update (pending_animations.cc:62-200).
                let _trace = browser_tracing::span("lifecycle", "Page.UpdatePendingAnimations");
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::UpdatePendingAnimations,
                );
                let notified = doc.animation.borrow().ScriptAnimations().HasNotifications();
                if let (Some(window), true) = (frame.DomWindow(), notified) {
                    window.PostAnimationNotifications();
                }
            }
            self.state.ApplyFrameAnimationMutation(
                frame,
                &doc,
                animation::AnimationMutation::PostAnimate {
                    next_frame_has_pending_raf: pending_raf,
                },
            );
        }
    }

    pub(in crate::page) fn RenderingUpdateFinished(&self) {
        if !animation::CSS_ANIMATIONS_ENABLED {
            return;
        }
        // The end of the rendering update (LocalFrameView::
        // UpdateLifecyclePhases after paint, PendingAnimations::Update):
        // the CSS transitions this frame's style update played started
        // at its timeline time; a style update forced before the next
        // frame leaves the transitions it plays pending until then.
        let frames = self.state.MainFrame().FramesInTreeOrder();
        for frame in &frames {
            if let Some(doc) = frame.CurrentDocument() {
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::RenderingUpdateFinished,
                );
            }
        }
    }
}

/// The compositor half of each local Document's animations
/// (CompositorAnimations), run in the rendering update: cancellations and
/// restarts before the lifecycle, starts after Paint commits the property
/// nodes they bind to.
impl PageLifecycle<'_> {
    /// Animation::CancelAnimationOnCompositor and the restarts of changed
    /// compositor animations (CSSAnimations::MaybeApplyPendingUpdate), on
    /// the main AnimationHost in this lifecycle. A replaced Document's
    /// KeyframeModels are cancelled with them.
    pub(super) fn ApplyPendingCompositorAnimationUpdates(&mut self) -> io::Result<()> {
        if !animation::CSS_ANIMATIONS_ENABLED {
            return Ok(());
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyPendingPropertyAnimations");
        let mut mutated = false;
        for frame in self.state.MainFrame().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let (replacements, mut removals) = {
                let mut animations = doc.animation.borrow_mut();
                (
                    animations.TakeCompositorAnimationReplacements(),
                    animations.TakeCompositorAnimationRemovals(),
                )
            };
            removals.extend(
                std::mem::take(&mut *doc.pending_property_animation_removals.borrow_mut())
                    .into_iter()
                    .map(|identity| animation::compositor_animations::PropertyAnimationMutation::Remove {
                        identity,
                    }),
            );
            for mutation in replacements.into_iter().chain(removals) {
                mutated |= self.state.widget.ApplySourcePropertyAnimation(mutation)?;
            }
        }
        if mutated {
            self.state.widget.DidMutateMainCompositor()?;
        }
        Ok(())
    }
}

impl PageState {
    /// CompositorAnimations::CheckCanStartAnimationOnCompositor and
    /// Animation::StartAnimationOnCompositor for the composited property
    /// bindings this Paint committed: the owning Document's AnimationEngine
    /// plans the cc KeyframeModels; they reach the main AnimationHost in
    /// this lifecycle task, so the same commit carries the property values
    /// and the models (animation_host.cc:485-518).
    pub(in crate::page) fn StartCompositorAnimations(
        &self,
        doc: &DocumentEngines,
        bindings: &[paint::artifact::CompositedAnimationPropertyBinding],
    ) -> io::Result<()> {
        if !animation::CSS_ANIMATIONS_ENABLED || bindings.is_empty() {
            return Ok(());
        }
        use animation::compositor_animations::{
            CompositorAnimationBinding, CompositorAnimationStart, CompositorTargetProperty,
        };
        let bindings = bindings
            .iter()
            .map(|binding| CompositorAnimationBinding {
                node_id: binding.node_id,
                property: match binding.property {
                    paint::artifact::CompositedAnimationProperty::Transform => {
                        CompositorTargetProperty::Transform
                    }
                    paint::artifact::CompositedAnimationProperty::Opacity => {
                        CompositorTargetProperty::Opacity
                    }
                },
                element_id: binding.element_id.GetInternalValue(),
                composited: self.widget.LayerTree()
                    .is_some_and(|tree| tree.HasComposited(binding.element_id)),
                reference_box: binding.reference_box,
                is_for_svg_child: binding.is_for_svg_child,
            })
            .collect::<Vec<_>>();
        let executor = self.compositor_executor.clone();
        let (starts, removals) = {
            let mut animations = doc.animation.borrow_mut();
            let starts = animations.PlanCompositorAnimationStarts(
                &bindings,
                &|time| executor.TimeTicks(time),
            );
            (starts, animations.TakeCompositorAnimationRemovals())
        };
        for removal in removals {
            self.widget.ApplySourcePropertyAnimation(removal)?;
        }
        let mut started = Vec::with_capacity(starts.len());
        for CompositorAnimationStart {
            key,
            property,
            installation,
            mutation,
        } in starts
        {
            if self.widget.ApplySourcePropertyAnimation(mutation)? {
                started.push((key, property, installation));
            }
        }
        if started.is_empty() {
            return Ok(());
        }
        let mut animations = doc.animation.borrow_mut();
        for (key, property, installation) in started {
            animations.DidStartAnimationOnCompositor(key, property, installation);
        }
        Ok(())
    }
}
