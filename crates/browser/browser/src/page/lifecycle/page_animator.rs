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
        self.state.FrameTree().DidBeginRenderingForUnpaintedFrames();
        let prologue_trace = browser_tracing::span("lifecycle", "Page.BeginMainFramePrologue");
        let render_start = self.state.InteractionEventClock().Now();
        // WindowPerformance::OnBeginMainFrame / SetRenderStartTime of every
        // local frame's Window (event timing is per Window).
        {
            let main = self.state.MainWindowPerformanceTiming().EventTimingSource();
            main.OnBeginMainFrame(args.source_id);
            main.SetRenderStartTimeForPendingEvents(render_start);
        }
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if Rc::ptr_eq(&frame, &self.state.FrameTree().main_frame) {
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
        for frame in self.state.FrameTree().FramesInTreeOrder() {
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
            let root = self.state.FrameTree().root;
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
        let frames = self.state.FrameTree().FramesInTreeOrder();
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
                    doc.engines.document
                        .borrow()
                        .GetDocument()
                        .TakePendingAnimationFrameEvents();
                }
            }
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
            if doc.engines.animation.borrow().HasScriptAnimations() {
                // PendingAnimations::Update (pending_animations.cc:62-200).
                let _trace = browser_tracing::span("lifecycle", "Page.UpdatePendingAnimations");
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::UpdatePendingAnimations,
                );
                let notified = doc.engines.animation.borrow().ScriptAnimations().HasNotifications();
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
        let frames = self.state.FrameTree().FramesInTreeOrder();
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
