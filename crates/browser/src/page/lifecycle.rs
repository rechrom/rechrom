//! The Page's rendering lifecycle, one place for the calls the engines ask
//! for (Blink LocalFrameView::UpdateLifecyclePhases of the local root).
//! Every frame, the main frame included, runs the same per-frame style and
//! layout step (`frame_step`), its ancestors first; the local root's Paint
//! then paints every non-throttled frame once, and one finish step ends the
//! rendering update. `FrameLifecycleHost` is the frame view (Blink
//! LocalFrameView) each bound Document's `DocumentLifecycle` reaches for
//! Document::UpdateStyleAndLayout*.

use super::*;
use super::local_frame::{LocalFrame, LocalFramePaint};
use paint::artifact::DocumentImageContainerRecords as _;
use std::rc::Rc;

/// The per-frame step: Document::UpdateStyleAndLayout for one frame.
pub(crate) mod frame_step;
/// Test fixtures over the engines' doors (no Page), and their tests.
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) use frame_step::FrameMediaFactsFor;
use frame_step::CommitRetainedPaintLifecycle;

/// The frame view (Blink LocalFrameView) of one frame and its Document, the
/// main frame's included. Every frame runs the same Document::
/// UpdateStyleAndLayout* steps (`PageState::UpdateFrameStyle`,
/// `PageState::UpdateStyleAndLayoutForFrame`), its ancestors first.
pub(super) struct FrameLifecycleHost(Weak<FrameDocument>);

impl FrameLifecycleHost {
    /// The Document this view serves and its frame, while it is the
    /// frame's current Document (Document::GetFrame).
    fn CurrentOwners(&self) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>)> {
        let document = self.0.upgrade()?;
        Some((document.CurrentFrame()?, document))
    }
    /// LocalFrame::SetView for the Document `lifecycle` belongs to: the view
    /// of `frame` bound to that Document.
    pub(super) fn Install(
        frame: Weak<FrameDocument>,
        lifecycle: &dom::document_lifecycle::DocumentLifecycle,
    ) {
        lifecycle.SetUpdateHost(Rc::new(Self(frame)));
    }

    /// Document::UpdateStyleAndLayout for `frame`'s current Document.
    fn UpdateStyleAndLayoutForFrame(frame: &LocalFrame) {
        if let Some(page) = frame.Page() {
            page.UpdateStyleAndLayoutForFrameOrFail(frame.state.Identity());
        }
    }
}

#[allow(non_snake_case)]
impl dom::document_lifecycle::DocumentUpdateHost for FrameLifecycleHost {
    fn UpdateStyleAndLayoutTree(&self) {
        // Document::UpdateStyleAndLayoutTree is style and layout-tree only
        // (document.cc:2630-2670): it runs no layout, so it also serves a
        // display:none iframe. Only the frame's current Document updates.
        let Some((frame, doc)) = self.CurrentOwners() else {
            return;
        };
        if let Some(page) = frame.Page() {
            page.UpdateFrameStyle(&frame, &doc);
        }
    }
    fn UpdateStyleAndLayout(&self) {
        let Some((frame, _)) = self.CurrentOwners() else {
            return;
        };
        Self::UpdateStyleAndLayoutForFrame(&frame);
    }
    // Document::UpdateStyleAndLayoutForNode (document.cc): a detached node
    // has no LayoutObject and must not flush its Document's lifecycle.
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        let Some((frame, doc)) = self.CurrentOwners() else {
            return;
        };
        let connected = {
            let owner = doc.document.borrow();
            let tree = owner.GetDocument();
            tree.IsActive()
                && tree
                    .FindNodeById(node_id)
                    .is_some_and(|index| tree.IsConnectedToDocument(index))
        };
        if connected {
            Self::UpdateStyleAndLayoutForFrame(&frame);
        }
    }
}

/// LocalFrameView::UpdateLifecycleToPrePaintClean for the local root: the
/// read barrier hit testing takes before its resident layer query. Every
/// frame's style and layout, the pending LayoutSelection, and PrePaint over
/// the root and child frames; no display list is recorded and no frame is
/// published. `None` when the local root has no layout to prepare.
#[allow(non_snake_case)]
pub(super) fn UpdateLifecycleToPrePaintClean(state: &Rc<PageState>) -> Option<()> {
    // LocalFrameView's pre-paint lifecycle commits FrameSelection's pending
    // LayoutSelection before context-menu queries read the native
    // per-LayoutText selection bits and endpoint offsets.
    state.CommitFrameLayoutSelection(&state.MainDocument());
    let resident_hit_test_ready = {
        let current_main = state.MainDocument();
        let layout = current_main.layout.borrow();
        layout
            .GetLayoutResult()
            .and_then(|result| PaintFragmentCursor::TryFromHandle(result.Handle()))
            .is_some_and(|fragments| {
                // PrePaint clears the flags of every object it visits
                // (pre_paint_tree_walk.cc:1584-1585), so a descendant
                // hit-test bit left on the LayoutView means a resident
                // node below changed its layout or wheel-handler region
                // after the last walk.
                !fragments
                    .PaintData()
                    .paint
                    .LivePrePaintInvalidation()
                    .is_some_and(|bits| bits.descendant_hit_test_inputs())
                    && state
                        .paint_engine
                        .borrow()
                        .Query()
                        .ResidentHitTest(fragments)
                        .is_some()
            })
    };
    // LayoutView::HitTest updates the same LocalFrameView lifecycle to
    // PrePaintClean before its resident layer query.
    if state.DocumentLifecycle().GetState()
        < dom::document_lifecycle::LifecycleState::PrePaintClean
        || state.FrameTree().NeedsLifecycle()
        || !resident_hit_test_ready
    {
        // LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive, then the
        // frames PrePaint walks.
        state
            .UpdateStyleAndLayoutRecursive(LayoutUpdateKind::Paint)
            .ok()?;
        let children = state.FrameTree().CollectPaintFrames().ok()?;
        // The PrePaint below consumes the dirty bits Paint marks for the
        // new blocking wheel targets; nothing is scheduled.
        let _consumed_by_pre_paint = state.ApplyPaintMutation(
            paint::PaintMutation::BlockingWheelEventHandlersChanged(
                super::local_frame_scroll::InteractionScrollOwner::Main(state)
                    .BlockingWheelTargets(),
            ),
        );
        // LocalFrameView::UpdateAllLifecyclePhasesExceptPaint: a
        // kPrePaintClean read barrier; no Paint continues this walk.
        state.UpdatePaintWithChildFrames(&children, paint::Until::PrePaint);
    }
    Some(())
}

/// The Page's rendering update for one rendering opportunity
/// (LocalFrameView::UpdateLifecyclePhases(kPaintClean) of the local root,
/// then its post-lifecycle steps). BeginMainFrame (page/begin_frame.rs)
/// and every synchronous update call it.
impl Page {
    // cpp: browser/browser.cc:1731-1745
    pub(super) fn UpdateFrameAndStartVisibleDeferredImages(&mut self) -> io::Result<()> {
        self.UpdateFrameIfNeeded()?;
        let _trace = browser_tracing::span("lifecycle", "Page.StartVisibleDeferredImages");
        self.StartVisibleDeferredImages()?;
        Ok(())
    }

    pub(super) fn UpdateFrameIfNeeded(&mut self) -> io::Result<()> {
        // An ordinary task with a BeginFrameSource does not run the document
        // lifecycle: it only schedules the rendering opportunity
        // (Document::ScheduleLayoutTreeUpdate -> LocalFrameView::
        // ScheduleAnimation; core/dom/document.cc:2500-2521,
        // core/frame/local_frame_view.cc:3906-3914). The post-lifecycle steps
        // belong to that update (LocalFrameView::RunPostLifecycleSteps ->
        // ComputeIntersections; ValidationMessageClientImpl::UpdatePrePaint),
        // so a deferred task turn leaves them to its BeginMainFrame.
        let lifecycle_deferred = self.LifecycleDeferredForBeginFrame();
        self.UpdateFrameIfNeededInternal()?;
        if lifecycle_deferred {
            self.ScheduleDueIntersectionObservation();
            return Ok(());
        }
        self.RunResizeObserverSteps()?;
        // LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
        // DidLayout (local_frame_view.cc:1894-1920) for every frame's
        // document.fonts.ready.
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(window) = frame.DomWindow() {
                window.FontFaceSetDidLayout();
            }
        }
        // LocalFrameView::RunPaintLifecyclePhase pushes the artifact of every
        // lifecycle update that painted, also outside BeginMainFrame.
        let artifact = self.CurrentPaintArtifact().map(|artifact| Arc::clone(&artifact));
        if let Some(artifact) = artifact {
            let _trace = browser_tracing::span("lifecycle", "Page.PushPaintArtifactToCompositor");
            self.state.PushPaintArtifactAfterLifecycle(&artifact)?;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.UpdateIntersections");
        self.state.FrameTree().UpdateIntersections()
    }

    /// LocalFrameView::RunResizeObserverSteps (local_frame_view.cc:
    /// 2563-2610, 2636-2639): after the lifecycle, every non-throttled
    /// frame's Window delivers the observations deeper than its last
    /// delivered depth; a delivery may dirty style or layout, so the
    /// lifecycle runs again until nothing is delivered (the depth limit
    /// ends it, reporting the loop-limit error once and scheduling the next
    /// frame). Then the limits are cleared. The re-run lifecycle also paints
    /// (Blink repeats style, layout and pre-paint only).
    fn RunResizeObserverSteps(&mut self) -> io::Result<()> {
        let windows = self
            .state
            .FrameTree()
            .FramesInTreeOrder()
            .into_iter()
            .filter_map(|frame| frame.DomWindow())
            .collect::<Vec<_>>();
        if windows.is_empty() {
            return Ok(());
        }
        let _trace = browser_tracing::span("lifecycle", "Page.NotifyResizeObservers");
        loop {
            let mut delivered = false;
            let mut loop_limit = false;
            for window in &windows {
                match window.NotifyResizeObservers() {
                    webapi::dom_bindings::ResizeObserverSteps::Delivered => delivered = true,
                    webapi::dom_bindings::ResizeObserverSteps::LoopLimit => loop_limit = true,
                    webapi::dom_bindings::ResizeObserverSteps::Settled => {}
                }
            }
            if loop_limit {
                // LocalFrameView::ScheduleAnimation.
                self.state.ScheduleFrame();
                self.state.animation_begin_frame_requested.set(true);
                self.RequestBeginFrameIfNeeded();
                break;
            }
            if !delivered {
                break;
            }
            self.UpdateFrameIfNeededInternal()?;
        }
        for window in &windows {
            window.ClearResizeObserverLimit();
        }
        Ok(())
    }

    /// IntersectionObserverController::ScheduleIntersectionObserverForDocument
    /// and a delayed observer's next update both end in
    /// LocalFrameView::ScheduleAnimation (intersection_observer_controller.cc,
    /// local_frame_view.cc). Once the domain's deadline is due and its posted
    /// observer tasks have run, request that rendering opportunity; the
    /// BeginMainFrame's post-lifecycle step computes the intersections.
    fn ScheduleDueIntersectionObservation(&mut self) {
        let domain = self.state.FrameTree();
        let Some(deadline) = domain.intersection_deadline.get() else {
            return;
        };
        if deadline > std::time::Instant::now() || !domain.intersection_tasks.borrow().is_empty() {
            return;
        }
        domain.intersection_deadline.set(None);
        self.state.animation_begin_frame_requested.set(true);
        self.RequestBeginFrameIfNeeded();
    }

    /// The local root presented a frame of its current main Document
    /// (Document::RenderingHasBegun's frame half: LocalFrameView's
    /// paint_frame_count_ is non-zero for this Document).
    pub(crate) fn HasPresentedFrame(&self) -> bool {
        self.painted_sequence.is_some()
    }

    /// The presented frame as the host reads it (`WebViewClient::
    /// DidPresentFrame`, `Page::CurrentFrame`): the paint sequence, the
    /// compositor scroll generation reflected, and the resident LayoutView
    /// result the committed artifact was painted from. Built from the
    /// lifecycle's own owners when read; nothing is retained for it.
    pub(crate) fn PresentedFrame(&self) -> Option<PageFrame> {
        let sequence = self.painted_sequence?;
        let fragments = self
            .state
            .MainDocument()
            .layout
            .borrow()
            .GetLayoutResult()?
            .Handle()
            .clone();
        let document_image_records_complete = self
            .state
            .CurrentPaintArtifact()
            .is_some_and(|artifact| artifact.HasExactDocumentImageContainerRecords());
        Some(PageFrame {
            sequence,
            compositor_scroll_sequence: self.processed_compositor_scroll_sequence,
            fragments,
            document_image_records_complete,
        })
    }

    /// Animation::CancelAnimationOnCompositor and the restarts of changed
    /// compositor animations (CSSAnimations::MaybeApplyPendingUpdate), on
    /// the main AnimationHost in this lifecycle. A replaced main Document's
    /// KeyframeModels are cancelled with them.
    fn ApplyPendingCompositorAnimationUpdates(&mut self) -> io::Result<()> {
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyPendingPropertyAnimations");
        let main = self.state.MainDocument();
        let (replacements, mut removals) = {
            let mut animations = main.animation_engine.borrow_mut();
            (
                animations.TakeCompositorAnimationReplacements(),
                animations.TakeCompositorAnimationRemovals(),
            )
        };
        removals.extend(
            std::mem::take(&mut *main.pending_property_animation_removals.borrow_mut())
                .into_iter()
                .map(|identity| layerize::commit::animation::PropertyAnimationMutation::Remove {
                    identity,
                }),
        );
        let mut mutated = false;
        for mutation in replacements.into_iter().chain(removals) {
            mutated |= self.state.ApplySourcePropertyAnimation(mutation)?;
        }
        if mutated {
            self.DidMutateMainCompositor()?;
        }
        Ok(())
    }

    /// CompositorAnimations::CheckCanStartAnimationOnCompositor and
    /// Animation::StartAnimationOnCompositor for the composited property
    /// bindings this Paint committed: the main Document's AnimationEngine
    /// plans the cc KeyframeModels; they reach the main AnimationHost in
    /// this lifecycle task, so the same commit carries the property values
    /// and the models (animation_host.cc:485-518).
    fn StartCompositorAnimations(
        &mut self,
        bindings: &[paint::artifact::CompositedAnimationPropertyBinding],
    ) -> io::Result<()> {
        if bindings.is_empty() {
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
            })
            .collect::<Vec<_>>();
        let main = self.state.MainDocument();
        let executor = self.state.compositor_executor.clone();
        let starts = main
            .animation_engine
            .borrow()
            .PlanCompositorAnimationStarts(&bindings, &|time| executor.TimeTicks(time));
        let mut started = Vec::with_capacity(starts.len());
        for CompositorAnimationStart {
            key,
            property,
            installation,
            mutation,
        } in starts
        {
            if self.state.ApplySourcePropertyAnimation(mutation)? {
                started.push((key, property, installation));
            }
        }
        if started.is_empty() {
            return Ok(());
        }
        self.DidMutateMainCompositor()?;
        let mut animations = main.animation_engine.borrow_mut();
        for (key, property, installation) in started {
            animations.DidStartAnimationOnCompositor(key, property, installation);
        }
        Ok(())
    }

    pub(super) fn UpdateFrameIfNeededInternal(&mut self) -> io::Result<()> {
        if !self.external_compositor {
            // Single-thread compositing: the tasks posted to the in-process
            // compositor task runner run as main-thread tasks
            // (widget_input_handler_manager.cc:1257-1258).
            loop {
                let task = self.state.compositor_task_runner.borrow().TakeTask();
                match task {
                    Some(CompositorThreadTask::ImplInput(input)) => self.RouteImplInput(input)?,
                    Some(_) => unreachable!("only input-handler requests run in process"),
                    None => break,
                }
            }
        }
        if self
            .state
            .main_compositor_mutated_outside_lifecycle
            .replace(false)
        {
            self.DidMutateMainCompositor()?;
        }
        // Blink's lifecycle stays on the Oilpan-owning thread through
        // PrePaint and Paint; caret geometry can reshape a text slice while
        // paint records, so the allocation boundary spans the whole update.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateFrameIfNeeded");
        trace.set("dirty", self.state.dirty.get() as u8 as f64);
        trace.set("presented", 0.0);
        // ScrollableArea::DidCompositorScroll committed the offset before
        // this lifecycle refreshes the scroll paint properties; a caret
        // geometry query in between would lay out for a property-only
        // scroll. The caret then updates after the frames' layout step.
        let defer_caret_for_scroll = self.state.MainDocument().document.HasPendingScrollUpdates();
        // FrameSelection::UpdateAppearance runs in the lifecycle
        // (LocalFrameView::PerformPostLayoutTasks -> FrameSelection::
        // DidLayout). A task turn whose lifecycle is deferred only services
        // the caret's own blink timer and selection/focus scheduling.
        if !defer_caret_for_scroll
            && (!self.LifecycleDeferredForBeginFrame() || self.FramesNeedAppearanceUpdate())
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateCaret");
            self.UpdateFramesAppearance(false);
            // ValidationMessageClientImpl::UpdatePrePaint: the bubble follows
            // its anchor.
            self.state
                .interaction_engine
                .DidUpdateLifecycle(self.state.FrameTree().root);
        }
        if self.DeferLifecycleForBeginFrame() {
            trace.set("deferred_for_begin_frame", 1.0);
            return Ok(());
        }
        // WidgetBase's needs_begin_main_frame: nothing scheduled a visual
        // update (LocalFrameView::ScheduleAnimation) since the last one.
        if !self.state.dirty.get() {
            trace.set("clean", 1.0);
            return Ok(());
        }
        // Document::RenderingHasBegun (document.h:2147): once the first frame
        // is presented, Blink no longer consults the render-blocking or
        // renderable-root gates (a document-tree search for <body>).
        if !self.HasPresentedFrame() {
            let document_committed = self.state.MainFrameLoader().Query().HasCommittedDocument();
            let render_blocking_resources = !self
                .state
                .MainDocument()
                .document
                .borrow()
                .GetDocument()
                .HaveRenderBlockingResourcesLoaded();
            let renderable_root = self.state.MainDocument().document.HasRenderableRoot();
            trace.set("document_committed", document_committed as u8 as f64);
            trace.set("render_blocking_resources", render_blocking_resources as u8 as f64);
            trace.set("renderable_root", renderable_root as u8 as f64);
            let blocked = !document_committed || render_blocking_resources || !renderable_root;
            // LocalFrameView::lifecycle_updates_throttled_ of the local root.
            self.state
                .FrameTree()
                .MainFrameView()
                .lifecycle_updates_throttled
                .set(blocked);
            if blocked {
                trace.set("rendering_ready", 0.0);
                return Ok(());
            }
        }
        trace.set("rendering_ready", 1.0);
        // Source: HTMLCanvasElement::Paint / CanvasRenderingContext::
        // PaintRenderingResultsToCanvas: each frame's canvases hand Layout
        // one immutable front buffer for this whole update.
        self.state.SnapshotCanvasPaintResources();
        // LocalFrameView::SetBaseBackgroundColor's facts, which Paint owns:
        // an unchanged value is rejected, a committed artifact takes a new
        // one in place, and without one the next recording publishes it.
        // Kept: the Page's setters still write cells; they will send the
        // mutation themselves.
        let base_background = self.state.ApplyPaintMutation(
            paint::PaintMutation::SetBaseBackgroundColor {
                color: self.state.base_background_color.get(),
                paints_opaque: self.state.should_paint_base_background_color.get(),
                clear: self.state.should_clear_document_background.get(),
            },
        );
        if base_background.paint {
            self.state.paint_resources_dirty.set(true);
        }
        // Resource completions are separate Page tasks. A rendering update
        // whose Documents have no pending style work (an offset or a paint
        // resource changed) must not discover or decode resources before
        // presenting; later task turns poll the completions.
        let resources_needed = !self.HasPresentedFrame()
            || self.state.FrameTree().NeedsLifecycle()
            || self.editing_paint_dirty
            || self.document_image_environment_dirty
            || !self.state.FrameStyleAndImpactClean(&self.state.MainDocument());
        trace.set("retained_input_only", (!resources_needed) as u8 as f64);
        if resources_needed {
            self.ResolveStylesAndLoadResources(0)?;
        }
        self.ApplyPendingCompositorAnimationUpdates()?;
        self.UpdateLifecyclePhases(&mut trace, defer_caret_for_scroll)
    }

    /// LocalFrameView::UpdateLifecyclePhases(kPaintClean) of the local
    /// root: returns at once when every frame is already PaintClean;
    /// otherwise every frame's style and layout
    /// (UpdateStyleAndLayoutIfNeededRecursive), the pre-paint hooks, the
    /// one Paint over the root and its non-throttled child frames
    /// (RunPaintLifecyclePhase, which chooses PrePaint's start and the
    /// direct scroll and animation updates itself), then one finish step.
    fn UpdateLifecyclePhases(
        &mut self,
        trace: &mut browser_tracing::Span,
        defer_caret_for_scroll: bool,
    ) -> io::Result<()> {
        if self.FramesPaintClean() {
            trace.set("frame_retained", 1.0);
            return self.FinishRenderingUpdate(None, Vec::new(), Vec::new(), trace);
        }
        let main_layout_revision = self.state.MainDocument().view.revision.get();
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateStyleAndLayout");
            self.state
                .UpdateStyleAndLayoutRecursive(LayoutUpdateKind::Paint)?;
        }
        let main_laid_out = self.state.MainDocument().view.revision.get() != main_layout_revision;
        trace.set("layout_advanced", main_laid_out as u8 as f64);
        if defer_caret_for_scroll {
            self.UpdateFramesAppearance(false);
        }
        // An offset cc already applied (or a layout that changed nothing
        // Paint reads) left every frame PaintClean.
        if self.FramesPaintClean() {
            trace.set("layout_clean_frame_retained", 1.0);
            return self.FinishRenderingUpdate(None, Vec::new(), Vec::new(), trace);
        }
        // The replaced-content sizes these read change only with the main
        // frame's layout or its resources; a scroll or paint-only update
        // keeps them.
        if main_laid_out
            || self.state.paint_resources_dirty.get()
            || !self.state.MainDocument().document.borrow().GetStyleImpact().IsEmpty()
            || self.document_image_environment_dirty
            || !self.HasPresentedFrame()
        {
            self.ReconcileResponsiveAutoSizes()?;
            let _trace = browser_tracing::span("lifecycle", "Page.ConfigureDocumentImageContainers");
            self.ConfigureDocumentImageContainers()?;
        }
        let child_paint = {
            let _trace = browser_tracing::span("lifecycle", "Page.PreparePaintInputs");
            // LocalFrameView::RunPrePaintLifecyclePhase's pre-paint hooks for
            // every frame Paint walks: FrameSelection's pending
            // LayoutSelection commit and the editing state Layout paints.
            for frame in self.state.FrameTree().FramesInTreeOrder() {
                if let Some(doc) = frame.CurrentDocument() {
                    self.state.CommitFrameLayoutSelection(&doc);
                    doc.document.borrow().EmitEditingState(doc.editing.clone(), |document, mutation| {
                        doc.layout.borrow_mut().Apply(document, mutation);
                    });
                }
            }
            // EventHandlerRegistry's blocking wheel targets feed this
            // PrePaint (PaintPropertyTreeBuilder reads LocalFrameView's
            // blocking wheel event handler state while building hit-test
            // data), which consumes the dirty bits Paint marks.
            let _consumed_by_pre_paint = self.state.ApplyPaintMutation(
                paint::PaintMutation::BlockingWheelEventHandlersChanged(
                    local_frame_scroll::InteractionScrollOwner::Main(&self.state)
                        .BlockingWheelTargets(),
                ),
            );
            // ForAllNonThrottledLocalFrameViews: the child frames Paint
            // walks, collected once for this update.
            self.state.FrameTree().CollectPaintFrames()?
        };
        // PaintArtifactCompositor::DirectlyUpdate* needs a resident artifact
        // on the main half; otherwise LocalFrameView::RemoveAllPendingUpdates
        // (local_frame_view.cc:5527): this update's full PrePaint supersedes
        // the pending deferred property updates.
        // A resource frame that arrived while animation style was sampled
        // must reach the recording first (Blink rejects the deferred update
        // when the object already needs a full paint-property update).
        let direct_compositor_ready = !self.state.paint_resources_dirty.get()
            && !self.state.paint_engine.borrow().AnimationTargetedNodes().is_empty()
            && self.state.HasResidentPaintArtifact();
        trace.set("animation_direct_compositor_ready", direct_compositor_ready as u8 as f64);
        if !direct_compositor_ready {
            let _superseded = self
                .state
                .ApplyPaintMutation(paint::PaintMutation::CancelDeferredPropertyUpdates);
        }
        // RunPaintLifecyclePhase with the PaintController held open: the
        // document-image containers this recording names are configured
        // before the commit (Until::PaintRecorded). Paint starts its PrePaint
        // with the pending deferred updates (LocalFrameView::
        // ExecuteAllPendingUpdates, pre_paint_tree_walk.cc:109) or a pending
        // scroll offset (DirectlyUpdateScrollOffsetTransform) itself.
        let mut recorded = self
            .state
            .UpdatePaintWithChildFrames(&child_paint, paint::Until::PaintRecorded);
        if matches!(recorded.scroll_update, Some(Ok(_))) {
            // PaintArtifactCompositor::DirectlyUpdateScrollOffsetTransform:
            // the scroll translations changed in place; nothing recorded.
            // Other Paint work of this update (a child frame, a resource, the
            // caret) still records, now from an ordinary PrePaint.
            let other_paint_work = self.state.paint_resources_dirty.get()
                || self.editing_paint_dirty
                || self.document_image_environment_dirty
                || child_paint.iter().any(|child| {
                    child.runtime.document.borrow().GetDocument().Lifecycle().GetState()
                        != dom::document_lifecycle::LifecycleState::PaintClean
                });
            trace.set("scroll_records_reused", (!other_paint_work) as u8 as f64);
            if !other_paint_work {
                return self.FinishRenderingUpdate(None, child_paint, Vec::new(), trace);
            }
            recorded = self
                .state
                .UpdatePaintWithChildFrames(&child_paint, paint::Until::PaintRecorded);
        }
        if let Some(update) = recorded.composited_animation_update.take() {
            // PaintArtifactCompositor::DirectlyUpdate* in this lifecycle task,
            // on the main half. A rejected node keeps
            // kChangedOnlySimpleValues and this update's full Paint updates
            // PAC (paint_property_tree_builder.cc; local_frame_view.cc:
            // 2965-2975,3348).
            let directly_updated = self
                .state
                .DirectlyUpdateCompositedAnimationProperties(&update);
            self.DidMutateMainCompositor()?;
            trace.set(
                "composited_animation_direct_update_rejected",
                (!directly_updated) as u8 as f64,
            );
            if directly_updated {
                // The first direct update supplies the canonical binding of
                // the cc KeyframeModels; later BeginFrames no longer sample
                // the same property on the document sequence.
                self.StartCompositorAnimations(&update.bindings)?;
                CommitRetainedPaintLifecycle(&self.state.DocumentLifecycle());
                self.state.MainDocument().document.borrow_mut().DidCommitPaint();
                // Ends the rendering update in Paint too
                // (PaintMutation::CancelDeferredPropertyUpdates).
                self.state
                    .ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
                self.state.dirty.set(false);
                // DirectlyUpdateCompositedOpacityValue / DirectlyUpdateTransform
                // never enter Blink's paint lifecycle: no post-paint
                // observers, no LocalDOMWindow::DidPaint.
                self.UpdateCursor();
                return Ok(());
            }
            // Rejected: continue from the PrePaint Paint retained.
            recorded = self
                .state
                .UpdatePaintWithChildFrames(&child_paint, paint::Until::PaintRecorded);
        }
        debug_assert!(recorded.composited_animation_update.is_none());
        let compositor_animation_nodes = self
            .state
            .MainDocument()
            .animation_engine
            .borrow()
            .CompositorCandidates()
            .into_iter()
            .map(|candidate| candidate.key.node_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let output = {
            trace.set("full_paint", 1.0);
            let requirements = self
                .state
                .paint_engine
                .borrow()
                .Artifact()
                .expect("successful paint has artifact")
                .DocumentImageContainerRequirements();
            let rerecord = {
                let _trace = browser_tracing::span(
                    "lifecycle",
                    "Page.ConfigurePaintDocumentImageContainers",
                );
                self.ConfigurePaintDocumentImageContainers(requirements)?
            };
            if rerecord {
                // The background, mask and border-image variants arrived:
                // re-record once so every display item names its exact key.
                self.state
                    .UpdatePaintWithChildFrames(&child_paint, paint::Until::PaintRecorded);
            }
            // End the held PaintController cycle (kPaintClean); its commit
            // validates the clients of the root and every child LayoutView.
            self.state
                .UpdatePaintWithChildFrames(&child_paint, paint::Until::Paint)
                .output
                .expect("Until::Paint commits the held recording")
        };
        // The bindings of the compositor KeyframeModels to the property nodes
        // this Paint committed.
        let bindings = self
            .state
            .paint_engine
            .borrow()
            .CompositedAnimationPropertyBindings(&compositor_animation_nodes);
        self.FinishRenderingUpdate(Some(output), child_paint, bindings, trace)
    }

    /// Every frame of the Page is at kPaintClean with nothing pending that
    /// Paint reads, and the presented artifact covers the Page's resources:
    /// LocalFrameView::UpdateLifecyclePhases' early return.
    fn FramesPaintClean(&self) -> bool {
        self.HasPresentedFrame()
            && !self.editing_paint_dirty
            && !self.document_image_environment_dirty
            && self.state.AllFramesPaintClean()
    }

    /// The end of one rendering update, the same for every outcome: a
    /// committed Paint (`output`), the direct scroll update, or a retained
    /// artifact. The painted frames' post-paint steps, the local root's
    /// kPaintClean and the presented frame (LocalFrameView::
    /// RunPaintLifecyclePhase's tail; LocalDOMWindow::DidPaint;
    /// ChromeClient::NotifyPresentationTime), then the compositor
    /// animations bound to the committed property nodes.
    fn FinishRenderingUpdate(
        &mut self,
        output: Option<paint::PaintOutput>,
        child_paint: Vec<LocalFramePaint>,
        bindings: Vec<paint::artifact::CompositedAnimationPropertyBinding>,
        trace: &mut browser_tracing::Span,
    ) -> io::Result<()> {
        let painted = output.is_some();
        if let Some(output) = output {
            let _commit_trace = browser_tracing::span("lifecycle", "Page.CommitPaintToLayout");
            // Each painted child frame's post-paint steps; Paint's commit
            // already validated its clients.
            self.state.FrameTree().CommitPaint(child_paint);
            self.state
                .MainWindowPerformanceTiming()
                .EventTimingSource()
                .OnPaintFinished();
            // Paint's commit returned the committed artifact for these
            // inspections only; PaintEngine keeps it (local_frame_view.cc:
            // 3185-3227).
            let artifact = output.IntoArtifact();
            self.state.CountPaintUseCounters(&artifact);
            drop(artifact);
            self.state.MainFrameLoader().DidBeginRendering();
            self.editing_paint_dirty = false;
            self.document_image_environment_dirty = false;
            // LocalFrameView::PerformPostLayoutTasks marks hover dirty; the
            // synthetic move waits for the next BeginFrame so script cannot
            // re-enter the layout that just completed.
            self.hover_state_dirty = self.cursor_position.is_some();
        }
        CommitRetainedPaintLifecycle(&self.state.DocumentLifecycle());
        // LocalFrameView::paint_frame_count_, continued across the main
        // frame's Documents.
        self.painted_sequence = Some(
            self.painted_sequence
                .map_or(self.previous_document_frame_sequence + 1, |sequence| sequence + 1),
        );
        {
            let _trace = browser_tracing::span("lifecycle", "Page.DidCommitPaint");
            self.state.MainDocument().document.borrow_mut().DidCommitPaint();
            if painted {
                self.state
                    .ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
            }
            self.state.paint_resources_dirty.set(false);
            self.state.dirty.set(false);
        }
        if let Some(window) = self.MainWindow() {
            let _trace = browser_tracing::span("lifecycle", "Page.ScriptsDidPaint");
            window.DidPaint();
        }
        if let Some(frame) = self.PresentedFrame() {
            let _trace = browser_tracing::span("lifecycle", "Page.DidPresentFrame");
            if let Some(artifact) = self.state.CurrentPaintArtifact() {
                self.state
                    .view_client
                    .borrow_mut()
                    .DidPresentFrame(&frame, &artifact);
            }
        }
        // The complete PaintArtifact enters the Page-domain compositor
        // before its KeyframeModels: the element ids name the property nodes
        // of this exact artifact.
        self.StartCompositorAnimations(&bindings)?;
        trace.set("presented", 1.0);
        let _cursor_trace = browser_tracing::span("lifecycle", "Page.UpdateCursor");
        self.UpdateCursor();
        Ok(())
    }
}

/// The lifecycle doors of the Page's frames: Document::UpdateStyleAndLayout*
/// for one frame's Document (the per-frame step itself is `frame_step`),
/// the per-frame animation output, the paint update over the root and its
/// child frames, and the visual-update requests.
impl PageState {
    /// Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954)
    /// over the main frame's Document: its style update, then the element's
    /// ensured style when it is outside the flat tree
    /// (Element::EnsureComputedStyle).
    pub(super) fn UpdateStyleAndLayoutTreeForNode(&self, node: dom::Node) {
        let main_frame = self.FrameTree().main_frame.clone();
        let main = self.MainDocument();
        self.UpdateFrameStyle(&main_frame, &main);
        let mut document = main.document.borrow_mut();
        let Some(element) = node.AsElement(document.GetDocument()) else {
            return;
        };
        let mut heap_scope = foundation::LayoutHeapScope::new();
        main.style
            .borrow_mut()
            .UpdateForElement(&mut document, element)
            .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
        heap_scope.DeferCollection();
    }

    /// Document::UpdateStyleAndLayoutTree for frame `token`'s Document (the
    /// local root's token names the main frame).
    pub(crate) fn UpdateStyleAndLayoutTree(&self, token: u64) {
        let tree = self.FrameTree().clone();
        let (Some(frame), Some(doc)) = (tree.FrameOrMain(token), tree.FrameDocument(token)) else {
            return;
        };
        self.UpdateFrameStyle(&frame, &doc);
    }

    /// SelectionEditor's posted text-overflow layout invalidations for `doc`
    /// (LayoutMutation::Selection), run as the posted task (PageState::
    /// RunTextOverflowLayoutInvalidationTasks) for every frame. Returns
    /// whether layout was invalidated.
    pub(super) fn ApplyFrameTextOverflowLayoutInvalidations(&self, doc: &FrameDocument) -> bool {
        let pending =
            std::mem::take(&mut *doc.pending_text_overflow_layout_invalidations.borrow_mut());
        if pending.is_empty() {
            return false;
        }
        let invalidated = {
            let mut layout = doc.layout.borrow_mut();
            let owner = doc.document.borrow();
            pending.into_iter().fold(false, |changed, node_id| {
                layout
                    .Apply(owner.GetDocument(), layout::mutation::LayoutMutation::Selection(
                        layout::queries::selection::SelectionMutation::InvalidateTextOverflowLayoutForNode {
                            node_id,
                        },
                    ))
                    .layout
                    || changed
            })
        };
        if invalidated {
            doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        }
        invalidated
    }

    /// Document::UpdateStyleAndLayout for frame `token`'s Document: its
    /// ancestors first (LocalOwner()->GetDocument().UpdateStyleAndLayout,
    /// document.cc), then the frame itself, the main frame included. A
    /// layout that ran leaves a visual update pending: Paint must commit
    /// that new resident geometry.
    pub(super) fn UpdateStyleAndLayoutForFrame(&self, token: u64) -> io::Result<()> {
        let tree = self.FrameTree().clone();
        let frame = tree
            .FrameOrMain(token)
            .ok_or_else(|| io::Error::other("detached LocalFrame"))?;
        if let Some(parent) = frame.Parent() {
            self.UpdateStyleAndLayoutForFrame(parent.state.Identity())?;
        }
        let doc = tree
            .FrameDocument(token)
            .ok_or_else(|| io::Error::other("detached frame Document"))?;
        let laid_out = self
            .UpdateFrameStyleAndLayout(&frame, &doc, LayoutUpdateKind::Layout)
            .ok_or_else(|| io::Error::other("child frame owner has no LayoutObject"))?;
        if laid_out {
            // Document::UpdateStyleAndLayoutForNode may replace the resident
            // LayoutResult but runs no PrePaint/Paint; the Document's
            // lifecycle is below kPaintClean until the next update paints.
            self.ScheduleFrame();
        }
        Ok(())
    }

    /// `UpdateStyleAndLayoutForFrame`, reporting a failure to the PageClient.
    /// Returns whether the update completed.
    pub(super) fn UpdateStyleAndLayoutForFrameOrFail(&self, token: u64) -> bool {
        match self.UpdateStyleAndLayoutForFrame(token) {
            Ok(()) => true,
            Err(error) => {
                self.MainFrame().WebClient().borrow_mut().DidFail(&error.to_string());
                false
            }
        }
    }

    /// `doc` has no pending style recalc and no Paint-visible impact since
    /// its last committed Paint.
    pub(super) fn FrameStyleAndImpactClean(&self, doc: &FrameDocument) -> bool {
        let owner = doc.document.borrow();
        let document = owner.GetDocument();
        let pending = document.StyleState();
        document.Lifecycle().GetState() >= dom::document_lifecycle::LifecycleState::StyleClean
            && !pending.all_dirty
            && pending.changes.is_empty()
            && owner.GetStyleImpact().IsEmpty()
            && !document.HasPendingGeometryInputs()
    }

    /// Whether every non-throttled frame's Document is at kPaintClean with
    /// nothing pending that Style, Layout or Paint reads, the local root's
    /// resident result is paint-ready, and its committed artifact covers
    /// the Page's resources. A frame not laid out yet (its owner has no
    /// LayoutObject) is not painted and does not count.
    pub(super) fn AllFramesPaintClean(&self) -> bool {
        if self.FrameTree().NeedsLifecycle() || self.paint_resources_dirty.get() {
            return false;
        }
        let resident = self.MainDocument().layout.borrow().GetLayoutResult().is_some_and(|result| {
            PaintFragmentCursor::TryFromHandle(result.Handle()).is_some()
        });
        if !resident {
            return false;
        }
        let frames_clean = self.FrameTree().FramesInTreeOrder().iter().all(|frame| {
            let Some(doc) = frame.CurrentDocument() else {
                return true;
            };
            if !self.IsMainDocument(&doc)
                && (!doc.view.DidFirstLayout() || doc.view.ShouldSkipLifecycle(&doc))
            {
                return true;
            }
            !doc.document.HasPendingScrollUpdates()
                && doc.document.borrow().GetDocument().Lifecycle().GetState()
                    == dom::document_lifecycle::LifecycleState::PaintClean
                && self.FrameStyleAndImpactClean(&doc)
        });
        frames_clean && !self.PaintResourcesRequireRepaint()
    }

    /// The committed artifact does not yet name every resource the Page
    /// holds: a document image without its exact per-container record
    /// (SVGImageForContainer is resolved before the PaintRecord), or a
    /// canvas whose context was created after the canvas element's first
    /// paint (HTMLCanvasPainter installs its DrawImage record).
    fn PaintResourcesRequireRepaint(&self) -> bool {
        let Some(artifact) = self.CurrentPaintArtifact() else {
            return true;
        };
        !artifact.HasExactDocumentImageContainerRecords()
            || self
                .constraints
                .borrow()
                .canvases
                .iter()
                .any(|canvas| artifact.image_dependencies.dependencies(canvas.resource_id).is_empty())
    }

    /// Each frame's document resources reach its Layout before this
    /// update: HTMLCanvasElement::DidDraw (the canvases' current front
    /// buffers, snapshotted once for the whole update; LayoutHTMLCanvas::
    /// InvalidatePaint) and ImageResourceContent::NotifyObservers (the
    /// frame's image catalog; LayoutImage::ImageChanged). Layout rejects an
    /// unchanged catalog by identity, invalidates the clients whose entry
    /// changed and reports whether layout or only Paint must run.
    /// Kept: the frame's ConstraintSpace still holds the catalogs its
    /// resource clients write (R11 ConstraintSpace removal, unfinished); the
    /// writers will send these doors themselves.
    fn SnapshotCanvasPaintResources(&self) {
        let _trace = browser_tracing::span("lifecycle", "Page.SnapshotCanvasPaintResources");
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let mut invalidation = foundation::LifecycleInvalidation::NONE;
            let canvases = doc.document.borrow().GetDocument().SnapshotCanvasPaintResources();
            if doc.constraints.borrow().canvases[..] != canvases[..] {
                let canvases: Arc<[_]> = canvases.into();
                doc.constraints.borrow_mut().canvases = canvases.clone();
                let owner = doc.document.borrow();
                invalidation |= doc.layout.borrow_mut().Apply(
                    owner.GetDocument(),
                    layout::mutation::LayoutMutation::CanvasesChanged(canvases),
                );
            }
            {
                let images = doc.constraints.borrow().images.clone();
                let owner = doc.document.borrow();
                invalidation |= doc.layout.borrow_mut().Apply(
                    owner.GetDocument(),
                    layout::mutation::LayoutMutation::ImagesChanged(images),
                );
            }
            if invalidation.layout {
                doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
            }
            if invalidation.paint || invalidation.paint_resources {
                self.paint_resources_dirty.set(true);
            }
        }
    }

    /// FrameSelection's pending LayoutSelection for `doc`, committed before
    /// PrePaint reads the native per-LayoutText selection bits
    /// (LayoutSelection::Commit from LocalFrameView::
    /// RunPrePaintLifecyclePhase).
    fn CommitFrameLayoutSelection(&self, doc: &FrameDocument) {
        if !doc.editing.selections.layout_selection.borrow().HasPendingSelection() {
            return;
        }
        let owner = doc.document.borrow();
        let selection = interaction::embedder::editing::CurrentDOMSelectionForFocus(
            owner.GetDocument(),
            &doc.editing.selections,
        );
        interaction::embedder::editing::CommitLayoutSelectionForFocus(
            owner.GetDocument(),
            &mut doc.layout.borrow_mut(),
            selection,
            false,
        );
    }

    /// DocumentAnimations' `mutation` on `frame`'s Document `doc`, and its
    /// output.
    pub(super) fn ApplyFrameAnimationMutation(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        mutation: animation::AnimationMutation,
    ) {
        let output = doc
            .animation_engine
            .borrow_mut()
            .ApplyMutation(mutation)
            .unwrap_or_else(|_| {
                dom::error::invalid_argument("animation time must be finite and frame ordered")
            });
        self.ApplyFrameAnimationOutput(frame, doc, output);
    }

    /// The output of `doc`'s animations: sampled animation styles reach the
    /// Document (Element::SetNeedsAnimationStyleRecalc), the deferred
    /// transform/opacity updates reach the local root's Paint
    /// (LocalFrameView::SetNeedsUpdateDeferredPaintProperties), and a
    /// running animation schedules the frame's next animation frame.
    pub(super) fn ApplyFrameAnimationOutput(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        output: animation::AnimationOutput,
    ) {
        for mutation in output.document {
            let effects = doc.document.ApplyAnimationMutation(mutation);
            frame.ApplyInvalidation(effects.invalidation);
        }
        for mutation in output.paint {
            let mutation = match mutation {
                animation::PaintMutation::SetTargetedProperties { node_ids } => {
                    paint::PaintMutation::ScheduleDeferredPropertyUpdates { node_ids }
                }
                animation::PaintMutation::Commit => paint::PaintMutation::CancelDeferredPropertyUpdates,
            };
            let invalidation = self.ApplyPaintMutation(mutation);
            frame.ApplyInvalidation(invalidation);
        }
        for effect in output.effects {
            match effect {
                animation::AnimationEffect::RequestBeginFrame => {
                    frame.ApplyInvalidation(foundation::LifecycleInvalidation::ANIMATION_FRAME)
                }
            }
        }
    }

    /// LocalFrameView::SetNeedsLayout for the local root: its Document's
    /// lifecycle returns to kStyleClean.
    pub(super) fn InvalidateLayoutOutput(&self) {
        self.DocumentLifecycle().ScheduleLayout();
    }

    /// LocalFrameView::GetPaintArtifact (local_frame_view.cc:4399-4406): the
    /// current artifact is read from its one owner, PaintEngine's persistent
    /// PaintController data (paint_controller.h:96-99). Callers borrow it;
    /// only the Layerize push shares the `Arc`, as PaintArtifactCompositor
    /// retains the artifact it was updated with.
    pub(super) fn CurrentPaintArtifact(
        &self,
    ) -> Option<std::cell::Ref<'_, Arc<paint::artifact::PaintArtifact>>> {
        std::cell::Ref::filter_map(self.paint_engine.borrow(), |paint| paint.Artifact()).ok()
    }

    /// The one door through which Page changes Paint (AGENTS.md 1.6, "Live
    /// objects change only through their owner"): PaintEngine changes its
    /// own objects in place, synchronously, and reports the lifecycle phases
    /// it made dirty. The caller decides whether that value reaches the
    /// frame's lifecycle or is consumed by the PrePaint it is about to run.
    pub(super) fn ApplyPaintMutation(&self, mutation: paint::PaintMutation) -> foundation::LifecycleInvalidation {
        self.paint_engine.borrow_mut().Apply(mutation)
    }

    /// One Update of the rendering update's Paint over the root LayoutView
    /// and the prepared child LocalFrameViews
    /// (ForAllNonThrottledLocalFrameViews). Every LayoutView's root fragment
    /// and Document is borrowed for the call (LayoutView::
    /// GetPhysicalFragment(0)); Paint advances each Document's lifecycle
    /// itself (RunPrePaintLifecyclePhase / RunPaintLifecyclePhase).
    /// `Until::PaintRecorded` records with the PaintController held open,
    /// `Until::Paint` ends that cycle with the commit, `Until::PrePaint` is
    /// the read barrier.
    pub(super) fn UpdatePaintWithChildFrames(
        &self,
        child_paint: &[LocalFramePaint],
        until: paint::Until,
    ) -> paint::PaintUpdateResult {
        let records = matches!(until, paint::Until::PaintRecorded);
        if !matches!(until, paint::Until::Paint) {
            self.SyncVisualViewportPaintState();
        }
        let main = self.MainDocument();
        let layout = main.layout.borrow();
        let layout_output = layout
            .GetLayoutResult()
            .expect("Paint borrows the resident LayoutView result");
        let _svg_resources = layout.Pointer().SVGResourceQueryScope();
        let child_layouts = child_paint
            .iter()
            .map(|child| child.runtime.layout.borrow())
            .collect::<Vec<_>>();
        let child_outputs = local_frame::FrameTree::ChildLayoutResults(&child_layouts);
        let child_documents = local_frame::FrameTree::ChildDocuments(child_paint);
        let views = local_frame::FrameTree::PaintInputs(
            &layout_output,
            &layout,
            child_paint,
            &child_layouts,
            &child_outputs,
            &child_documents,
        );
        // Borrowed after SyncVisualViewportPaintState, which may write the
        // Document; Paint's Update leases it for the call.
        let dom = main.document.borrow();
        let document = records.then(|| dom.GetDocument().CanvasDocumentIdentity());
        self.paint_engine.borrow_mut().Update(
            paint::PaintUpdateInput {
                layout: &layout_output,
                dom: dom.GetDocument(),
                frames: Some(views.as_slice()),
                editing: if records {
                    main.editing.PaintState()
                } else {
                    Default::default()
                },
                lifecycle: None,
                document,
            },
            until,
        )
    }
}

/// The Page's update requests (Blink PageAnimator::ScheduleVisualUpdate,
/// WidgetBase's needs_begin_main_frame). Frames and services ask for a
/// frame through these; only the lifecycle clears the request.
impl PageState {
    /// A change that needs the lifecycle on the next frame.
    pub(super) fn ScheduleVisualUpdate(&self) {
        self.dirty.set(true);
    }
    /// Requests a frame (LocalFrameView::ScheduleAnimation).
    pub(super) fn ScheduleFrame(&self) {
        self.dirty.set(true);
    }
}

/// The resource client a child frame's font completions report to while its
/// layout polls them: the frame's own visual update (Document::
/// ScheduleVisualUpdate), never the local root's lifecycle flags. Font
/// completion dispatches no DOM listener.
struct FrameLayoutFontClient<'a> {
    frame: &'a LocalFrame,
}
impl document_resources::DocumentResourceFetcherClient for FrameLayoutFontClient<'_> {
    fn HasJavaScript(&self) -> bool {
        false
    }
    fn Host(&self) -> &dyn document_resources::DocumentResourceHost {
        self
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        unreachable!("font completion cannot dispatch an image event");
    }
    fn DispatchStyleSheetEvent(&mut self, _: u64, _: String, _: bool) {
        unreachable!("font completion cannot dispatch a stylesheet event");
    }
}
impl document_resources::DocumentResourceHost for FrameLayoutFontClient<'_> {
    fn InvalidateLifecycle(&self, invalidation: foundation::LifecycleInvalidation) {
        if invalidation.needs_lifecycle() {
            self.frame.ScheduleVisualUpdate();
        }
    }
    fn PresentVideoFrame(&self, _: u64, _: image_resource::VideoFrameResource) {
        unreachable!("font completion presents no video frame");
    }
    fn DocumentImageFrameChanged(&self, _: Arc<image_resource::DocumentImageFrame>) {}
    fn DidFailResource(&self, url: &str, error: &str) {
        if let Some(page) = self.frame.Page() {
            document_resources::DocumentResourceHost::DidFailResource(&*page, url, error);
        }
    }
}
