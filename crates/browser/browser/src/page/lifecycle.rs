//! The Page's rendering lifecycle (Blink LocalFrameView::
//! UpdateLifecyclePhases of the local root): every frame runs the same
//! style and layout step (`frame_step`), its ancestors first; the local
//! root's Paint paints every non-throttled frame once, and one finish step
//! ends the update. `FrameLifecycleHost` is the frame view each Document's
//! `DocumentLifecycle` reaches for Document::UpdateStyleAndLayout*.

use super::*;
use super::local_frame::{FrameTree, LocalFrame, LocalFramePaint};
use dom::document_lifecycle::LifecycleState;
use std::rc::Rc;

pub(super) mod assembly;
pub(super) mod rendering;
pub(super) mod link_highlight;
pub(super) mod page_animator;
pub(crate) mod frame_step;
pub(crate) mod frame_environment;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) use frame_environment::FrameMediaFactsFor;
use frame_step::{CommitRetainedPaintLifecycle, HasPaintReadyLayoutResult, StyleClean};

/// The frame view (Blink LocalFrameView) of one frame's Document.
pub(super) struct FrameLifecycleHost(Weak<FrameDocument>);

impl FrameLifecycleHost {
    /// The Document and its frame while it is current (Document::GetFrame).
    fn CurrentOwners(&self) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>)> {
        let document = self.0.upgrade()?;
        Some((document.CurrentFrame()?, document))
    }
    /// LocalFrame::SetView for the Document `lifecycle` belongs to.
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
        // document.cc:2630-2670: style and layout tree only, no layout.
        let Some((frame, doc)) = self.CurrentOwners() else {
            return;
        };
        if let Some(page) = frame.Page() {
            page.UpdateFrameStyle(&frame, &doc);
        }
    }
    fn UpdateStyleAndLayout(&self) {
        if let Some((frame, _)) = self.CurrentOwners() {
            Self::UpdateStyleAndLayoutForFrame(&frame);
        }
    }
    // Document::UpdateStyleAndLayoutForNode (document.cc:2982-2994): a
    // detached node has no LayoutObject and must not flush its Document's
    // lifecycle; a connected one is laid out inside a
    // DisplayLockUtilities::ScopedForcedUpdate(node, kLayout), so geometry
    // read inside a locked subtree (content-visibility: hidden, the closed
    // <details> content slot) is computed as in Chromium.
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        let Some((frame, doc)) = self.CurrentOwners() else {
            return;
        };
        let Some(scopes) = BeginForcedUpdateForNode(&frame, &doc, node_id, DisplayLockForcedPhase::Layout)
        else {
            return;
        };
        Self::UpdateStyleAndLayoutForFrame(&frame);
        EndForcedUpdate(&frame, scopes);
    }
}

use dom::persistent_document::{DisplayLockForcedEffect, DisplayLockForcedPhase, DisplayLockForcedScopeHandle};

/// The forced scopes of one DisplayLockUtilities::ScopedForcedUpdate: the
/// node's own Document's and, for a node in a child frame, the
/// `parent_frame_impl_` scope over the frame owner element in the parent's
/// Document (display_lock_utilities.cc:394-444, 456-474).
pub(super) struct ForcedUpdateScopes(Vec<(Rc<FrameDocument>, DisplayLockForcedScopeHandle)>);

/// DisplayLockUtilities::ScopedForcedUpdate::Impl::Impl(node, phase,
/// include_self = false, only_cv_auto = false, emit_warnings = true)
/// (display_lock_utilities.cc:394-444). `None` when `node_id` is not
/// connected to `doc`'s active Document (Node::InActiveDocument).
///
/// The forced-render warning is issued only when the V8 isolate is in a
/// context (display_lock_context.cc:504-511); this door does not carry that
/// fact, so no warning is requested.
#[allow(non_snake_case)]
pub(super) fn BeginForcedUpdateForNode(
    frame: &LocalFrame,
    doc: &Rc<FrameDocument>,
    node_id: u64,
    phase: DisplayLockForcedPhase,
) -> Option<ForcedUpdateScopes> {
    let scope = {
        let mut owner = doc.engines.document.borrow_mut();
        let document = owner.GetDocumentMut();
        let index = document
            .FindNodeById(node_id)
            .filter(|&index| document.IsActive() && document.IsConnectedToDocument(index))?;
        document.BeginNodeDisplayLockForcedScope(Some(index), phase, false, false, true, false)
    };
    let mut scopes = vec![(Rc::clone(doc), scope)];
    // parent_frame_impl_ = Impl(owner_node, phase, /*include_self=*/true),
    // repeated up the frame chain by that Impl's own constructor.
    let mut child = frame.Parent().zip(frame.state.Owner());
    while let Some((parent, owner_element)) = child {
        let Some(parent_doc) = parent.CurrentDocument() else {
            break;
        };
        let scope = {
            let mut owner = parent_doc.engines.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let Some(index) = document.FindNodeById(owner_element.Id()) else {
                break;
            };
            document.BeginNodeDisplayLockForcedScope(Some(index), phase, true, false, true, false)
        };
        scopes.push((Rc::clone(&parent_doc), scope));
        child = parent.Parent().zip(parent.state.Owner());
    }
    Some(ForcedUpdateScopes(scopes))
}

/// ScopedForcedUpdate::Impl::Destroy (display_lock_utilities.cc:456-474):
/// end each scope, then run what its contexts asked for once no Document is
/// borrowed: DisplayLockContext::NotifyForcedUpdateScopeEnded's
/// LocalFrameView::RemoveAllPendingUpdates (display_lock_context.cc:545-555)
/// and DocumentSpeculationRules::DisplayLockedRootsForceUpdateEnded on an
/// existing rules supplement.
#[allow(non_snake_case)]
pub(super) fn EndForcedUpdate(frame: &LocalFrame, scopes: ForcedUpdateScopes) {
    for (doc, scope) in scopes.0 {
        let (effects, rules) = {
            let mut owner = doc.engines.document.borrow_mut();
            let document = owner.GetDocumentMut();
            document.EndDisplayLockForcedUpdate(scope);
            (
                document.TakeDisplayLockForcedEffects(),
                document.ExistingDocumentSpeculationRules(),
            )
        };
        for effect in effects {
            match effect {
                DisplayLockForcedEffect::RemoveAllPendingUpdates => {
                    if let Some(page) = frame.Page() {
                        let _ = page.ApplyPaintMutation(paint::PaintMutation::CancelDeferredPropertyUpdates);
                    }
                }
                DisplayLockForcedEffect::NotifyExistingSpeculationRules { roots } => {
                    if let Some(rules) = rules.as_ref() {
                        rules.DisplayLockedRootsForceUpdateEnded(&roots);
                    }
                }
                // No console door from the Page to the Document's console.
                DisplayLockForcedEffect::ForcedRenderWarning { .. } => {}
            }
        }
    }
}

/// LocalFrameView::UpdateLifecycleToPrePaintClean for the local root: the
/// read barrier hit testing takes before its resident layer query. `None`
/// when the local root has no layout to prepare.
#[allow(non_snake_case)]
pub(super) fn UpdateLifecycleToPrePaintClean(state: &PageState) -> Option<()> {
    state.paint.as_ref()?;
    // LayoutSelection::Commit before context-menu queries read the
    // per-LayoutText selection bits.
    for frame in state.FrameTree().FramesInTreeOrder() {
        if let Some(doc) = frame.CurrentDocument() {
            state.CommitFrameLayoutSelection(&doc);
        }
    }
    let main = state.MainFrame().CurrentDocument()?;
    // PrePaint clears the flags it visits (pre_paint_tree_walk.cc:
    // 1584-1585): a descendant hit-test bit left on the LayoutView means a
    // node changed its layout or wheel-handler region since the last walk.
    let resident_hit_test_ready = {
        let layout = main.Layout().borrow();
        layout
            .GetLayoutResult()
            .and_then(|result| PaintFragmentCursor::TryFromHandle(result.Handle()))
            .is_some_and(|fragments| {
                !fragments
                    .PaintData()
                    .paint
                    .LivePrePaintInvalidation()
                    .is_some_and(|bits| bits.descendant_hit_test_inputs())
                    && state.PaintEngine().borrow().Query().ResidentHitTest(fragments).is_some()
            })
    };
    let lifecycle = main.engines.document.borrow().GetDocument().Lifecycle().GetState();
    // LocalFrameView::UpdateLifecyclePhases walks every non-throttled local
    // frame (ForAllNonThrottledLocalFrameViews, local_frame_view.cc), so a
    // child Document whose lifecycle a style or layout invalidation rewound
    // (Document::ScheduleLayoutTreeUpdate, e.g. a focus change inside the
    // child between two inputs of one task) is cleaned too, even when the
    // invalidation did not pass through the child frame's
    // ScheduleAnimation (FrameTree::NeedsLifecycle). Otherwise
    // LayoutEmbeddedContent::NodeAtPoint (layout_embedded_content.cc:
    // 256-259) sees the child not PrePaintClean and stops at the <iframe>.
    let child_needs_lifecycle = state.FrameTree().FramesInTreeOrder().iter().any(|frame| {
        frame.CurrentDocument().is_some_and(|doc| {
            // LocalFrameView::ShouldThrottleRendering: a throttled view is
            // neither laid out nor painted by the update.
            if !doc.view.LifecycleUpdatesActive() || doc.view.should_throttle.get() {
                return false;
            }
            let owner = doc.engines.document.borrow();
            let document = owner.GetDocument();
            let child = document.Lifecycle().GetState();
            document.IsActive() && child < LifecycleState::PrePaintClean
        })
    });
    if lifecycle < LifecycleState::PrePaintClean
        || child_needs_lifecycle
        || state.FrameTree().NeedsLifecycle()
        || !resident_hit_test_ready
    {
        state.UpdateStyleAndLayoutRecursive(LayoutUpdateKind::Paint).ok()?;
        let children = state.PrepareFramesForPaint().ok()?;
        state.UpdatePaintWithChildFrames(&children, paint::Until::PrePaint);
    }
    Some(())
}

/// LocalFrameView::paint_frame_count_ for the local root. Presentation
/// sequences span navigations, but the first-paint gate is per Document.
#[derive(Default)]
pub(super) struct FramePresentation {
    sequence: u64,
    rendering_has_begun: bool,
}

impl FramePresentation {
    pub(super) fn DidCommitDocument(&mut self) {
        self.rendering_has_begun = false;
    }

    fn DidPaint(&mut self) {
        self.sequence += 1;
        self.rendering_has_begun = true;
    }

    pub(super) fn CurrentSequence(&self) -> Option<u64> {
        self.rendering_has_begun.then_some(self.sequence)
    }

    // Document::RenderingHasBegun (document.h:2147). Later stylesheets can
    // invalidate rendering without suppressing input or blocking another frame.
    pub(super) fn IsRenderingReady(&self, state: &PageState) -> bool {
        self.rendering_has_begun
            || (state.MainFrameLoader().Query().HasCommittedDocument()
                && state.MainFrame().CurrentDocument().is_some_and(|main| {
                    main.engines.document.borrow().GetDocument().HaveRenderBlockingResourcesLoaded()
                        && main.engines.document.HasRenderableRoot()
                }))
    }

    /// The presented frame as the host reads it (`WebViewClient::
    /// DidPresentFrame`), built from the lifecycle's owners when read.
    pub(super) fn PresentedFrame(&self, state: &PageState) -> Option<PageFrame> {
        if !state.widget.HasCompositor() { return None }
        let sequence = self.CurrentSequence()?;
        let main = state.MainFrame().CurrentDocument()?;
        let fragments = main.Layout().borrow().GetLayoutResult()?.Handle().clone();
        Some(PageFrame {
            sequence,
            compositor_scroll_sequence: state.widget.processed_compositor_scroll_sequence.get(),
            fragments,
            document_image_records_complete: state
                .CurrentPaintArtifact()
                .is_some_and(|artifact| artifact.HasExactDocumentImageContainerRecords()),
        })
    }
}

/// The local root's rendering phases borrow only the current frame's
/// scheduling and presentation state. Input dispatch stays with the embedder
/// entry point and can re-enter the lifecycle between observer deliveries.
pub(super) struct PageLifecycle<'a> {
    pub(super) state: &'a PageState,
    pub(super) begin_frame: &'a mut widget::PageBeginFrame,
    pub(super) presentation: &'a mut FramePresentation,
}

impl Page {
    pub(super) fn Lifecycle(&mut self) -> PageLifecycle<'_> {
        PageLifecycle {
            state: &self.state,
            begin_frame: &mut self.begin_frame,
            presentation: &mut self.presentation,
        }
    }

    /// LocalFrameView's paint_frame_count_ is non-zero for the main Document.
    /// The embedder's input gate reads it as WidgetInputHandlerManager's
    /// first-paint suppression (widget_input_handler_manager.cc
    /// `suppressing_input_events_state_`): input is dropped only before the
    /// Document's first paint, never because the current layout is dirty.
    pub fn HasPresentedFrame(&self) -> bool {
        self.HasRendering() && self.presentation.CurrentSequence().is_some()
    }

    pub fn IsRenderingReady(&self) -> bool {
        self.HasRendering() && self.presentation.IsRenderingReady(&self.state)
    }
}

impl PageLifecycle<'_> {
    /// Every synchronous hit test, queue flush and BeginMainFrame temporarily
    /// admits rendering. Restore the outer turn and its loader budget even
    /// when a nested update returns an I/O error.
    pub(super) fn WithRenderingOpportunity<T>(
        &mut self,
        update: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        let executing = std::mem::replace(&mut self.begin_frame.executing, true);
        let scope = self.state.MainFrameLoader().BeginRenderingOpportunity();
        let result = update(self);
        self.state.MainFrameLoader().EndRenderingOpportunity(scope);
        self.begin_frame.executing = executing;
        self.RequestBeginFrameIfNeeded();
        result
    }

    // cpp: browser/browser.cc:1731-1745
    pub(super) fn UpdateFrameAndStartVisibleDeferredImages(&mut self) -> io::Result<()> {
        self.UpdateDocumentLifecycle(true)
    }

    pub(super) fn UpdateFrameIfNeeded(&mut self) -> io::Result<()> {
        self.UpdateDocumentLifecycle(false)
    }

    fn UpdateDocumentLifecycle(&mut self, discover_images: bool) -> io::Result<()> {
        if let Some(paint) = &self.state.paint {
            return paint.UpdateFrame(self, discover_images);
        }
        if !self.state.MainFrame().CurrentDocument().is_some_and(|doc| doc.engines.style.is_some()) {
            return Ok(());
        }
        // The loader owns completion budgets. Discover stylesheets now and
        // consume completed sheets on loader turns, even without BeginFrames.
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                doc.LoadResources(0, true, false)?;
            }
        }
        Ok(())
    }

    pub(super) fn RunRenderingLifecycle(&mut self) -> io::Result<()> {
        // A task with a BeginFrameSource only schedules the rendering
        // opportunity, which runs the post-lifecycle steps
        // (document.cc:2500-2521, local_frame_view.cc:3906-3914).
        let deferred = self.LifecycleDeferredForBeginFrame();
        let mut windows = None;
        loop {
            self.RunInProcessCompositorTasks()?;
            if !self.Update(deferred, &mut windows)? {
                return Ok(());
            }
        }
    }
}

impl PageLifecycle<'_> {
    // cpp: browser/browser.cc:1761-1771
    /// The local root's resource pass at a rendering opportunity
    /// (FrameDocument::LoadResources with its style resolution).
    pub(super) fn ResolveStylesAndLoadResources(&mut self, completion_allowance: usize) -> io::Result<()> {
        let Some(local_root) = self.state.MainFrame().CurrentDocument() else {
            return Ok(());
        };
        local_root
            .LoadResources(completion_allowance, true, false)
            .map(|_| ())
    }

    /// True asks for another lifecycle pass within the same opportunity.
    /// Keep the original observer delivery set across these passes, even if
    /// a callback attaches or detaches frames.
    fn Update(
        &mut self,
        deferred: bool,
        windows: &mut Option<Vec<Rc<LocalDOMWindow>>>,
    ) -> io::Result<bool> {
        self.UpdateFrameIfNeededInternal()?;
        if deferred {
            self.ScheduleDueIntersectionObservation();
            self.ScheduleDueAnimationService();
            return Ok(false);
        }
        let windows = windows.get_or_insert_with(|| {
            self.state.FrameTree().FramesInTreeOrder().iter().filter_map(|frame| frame.DomWindow()).collect()
        });
        if self.RunResizeObserverSteps(windows) {
            return Ok(true);
        }
        // FontFaceSetDocument::DidLayout (local_frame_view.cc:1894-1920).
        if dom::font_loading::FONT_LOADING_API {
            for frame in self.state.FrameTree().FramesInTreeOrder() {
                if let Some(window) = frame.DomWindow() {
                    window.FontFaceSetDidLayout();
                }
            }
        }
        // RunPaintLifecyclePhase pushes every painted artifact.
        let artifact = self.presentation.CurrentSequence()
            .and_then(|_| self.state.CurrentPaintArtifact())
            .map(|artifact| Arc::clone(&artifact));
        if let Some(artifact) = artifact.filter(|_| self.state.widget.HasCompositor()) {
            let _trace = browser_tracing::span("lifecycle", "Page.PushPaintArtifactToCompositor");
            self.state.widget.PushPaintArtifactAfterLifecycle(&artifact)?;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.UpdateIntersections");
        self.state.FrameTree().UpdateIntersections()?;
        Ok(false)
    }

    /// UpdateLifecyclePhasesInternal's post-layout IntersectionObserver step
    /// (local_frame_view.cc:2563-2584): the content-visibility: auto
    /// activation observations are computed and delivered once layout is
    /// clean; the first observation of a context is synchronous, so a
    /// subtree in the viewport unlocks and style and layout run again before
    /// the first paint. Returns whether they ran again.
    fn RunPostLayoutIntersectionObserverSteps(&mut self) -> io::Result<bool> {
        let mut relaid_out = false;
        loop {
            let needs_to_repeat_lifecycle = {
                let _trace =
                    browser_tracing::span("lifecycle", "Page.RunPostLayoutIntersectionObserverSteps");
                self.state.FrameTree().RunPostLayoutIntersectionObserverSteps()?
            };
            if !needs_to_repeat_lifecycle {
                return Ok(relaid_out);
            }
            relaid_out = true;
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateStyleAndLayout");
            self.state.UpdateStyleAndLayoutRecursive(LayoutUpdateKind::Paint)?;
        }
    }

    /// LocalFrameView::RunResizeObserverSteps (local_frame_view.cc:
    /// 2563-2610, 2636-2639): deliver and rerun the lifecycle until nothing
    /// is delivered or the depth limit schedules the next frame.
    fn RunResizeObserverSteps(&mut self, windows: &[Rc<LocalDOMWindow>]) -> bool {
        if windows.is_empty() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.NotifyResizeObservers");
        let mut delivered = false;
        let mut loop_limit = false;
        for window in windows {
            use webapi::dom_bindings::ResizeObserverSteps::*;
            match window.NotifyResizeObservers() {
                Delivered => delivered = true,
                LoopLimit => loop_limit = true,
                Settled => {}
            }
        }
        if loop_limit {
            // LocalFrameView::ScheduleAnimation.
            self.state.ScheduleFrame();
            self.state.animation_begin_frame_requested.set(true);
            self.RequestBeginFrameIfNeeded();
        } else if delivered {
            return true;
        }
        for window in windows {
            window.ClearResizeObserverLimit();
        }
        false
    }

    /// IntersectionObserverController::ScheduleIntersectionObserverForDocument
    /// -> LocalFrameView::ScheduleAnimation once the deadline is due and the
    /// posted observer tasks ran.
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

    /// DocumentTimeline::DocumentTimelineTiming::TimerFired
    /// (document_timeline.cc) -> ScheduleServiceOnNextFrame ->
    /// LocalFrameView::ScheduleAnimation: a frame's document timeline whose
    /// WakeAfter time is due asks for the next animation frame.
    fn ScheduleDueAnimationService(&mut self) {
        if !animation::CSS_ANIMATIONS_ENABLED {
            return;
        }
        let now = std::time::Instant::now();
        let mut due = false;
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                due |= doc.engines.animation.borrow_mut().TakeDueService(now);
            }
        }
        if due {
            browser_tracing::instant("animation", "Page.AnimationServiceTimerFired", &[]);
            self.state.animation_begin_frame_requested.set(true);
            self.RequestBeginFrameIfNeeded();
        }
    }

    fn UpdateFrameIfNeededInternal(&mut self) -> io::Result<()> {
        // Caret geometry can reshape a text slice while paint records: the
        // heap boundary spans the whole update.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateFrameIfNeeded");
        let Some(main) = self.state.MainFrame().CurrentDocument() else {
            return Ok(());
        };
        // ScrollableArea::DidCompositorScroll committed an offset: the caret
        // updates after the layout step, not before a property-only scroll.
        let defer_caret_for_scroll = main.engines.document.HasPendingScrollUpdates();
        // FrameSelection::DidLayout; a deferred task turn only services the
        // caret's blink timer and selection/focus scheduling.
        if !defer_caret_for_scroll
            && (!self.LifecycleDeferredForBeginFrame() || self.FramesNeedAppearanceUpdate())
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateCaret");
            self.UpdateFramesAppearance(false);
            // ValidationMessageClientImpl::UpdatePrePaint.
            if let Some(engine) = self.state.InteractionEngine() {
            engine.DidUpdateLifecycle(self.state.FrameTree().root);
        }
        }
        // WidgetBase's needs_begin_main_frame.
        if self.DeferLifecycleForBeginFrame() || !self.state.widget.NeedsBeginMainFrame() {
            return Ok(());
        }
        // Document::RenderingHasBegun (document.h:2147): until the first
        // frame, render-blocking resources and the renderable root throttle
        // the local root (LocalFrameView::lifecycle_updates_throttled_).
        if !self.presentation.rendering_has_begun {
            let blocked = !self.presentation.IsRenderingReady(self.state);
            self.state.FrameTree().MainFrameView().lifecycle_updates_throttled.set(blocked);
            if blocked {
                return Ok(());
            }
        }
        {
            // LocalFrameView::UpdateLifecyclePhases(kPaintClean) starts with
            // the lifecycle observers' WillStartLifecycleUpdate and the
            // start-of-lifecycle tasks (local_frame_view.cc:2374-2396), before
            // any phase runs.
            let _trace = browser_tracing::span("lifecycle", "Page.WillStartLifecycleUpdate");
            self.state.FrameTree().WillStartLifecycleUpdate();
        }
        self.state.SnapshotCanvasPaintResources();
        self.state.UpdateBaseBackgroundColors();
        // An update without pending style work (an offset or a paint
        // resource changed) discovers no resources; completions are tasks.
        if !self.presentation.rendering_has_begun
            || self.state.FrameTree().NeedsLifecycle()
            || !self.state.FrameStyleAndImpactClean(&main)
        {
            self.ResolveStylesAndLoadResources(0)?;
        }
        self.ApplyPendingCompositorAnimationUpdates()?;
        self.UpdateLifecyclePhases(&main, &mut trace, defer_caret_for_scroll)
    }

    /// LocalFrameView::UpdateLifecyclePhases(kPaintClean) of the local root
    /// `main`: the all-frames-PaintClean early return, every frame's style
    /// and layout, the pre-paint hooks, one Paint over the root and its
    /// child frames (RunPaintLifecyclePhase; Paint chooses the direct scroll
    /// and animation updates), then one finish step.
    fn UpdateLifecyclePhases(
        &mut self,
        main: &Rc<FrameDocument>,
        trace: &mut browser_tracing::Span,
        defer_caret_for_scroll: bool,
    ) -> io::Result<()> {
        let mut paint_clean = self.FramesPaintClean();
        if !paint_clean {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateStyleAndLayout");
            self.state.UpdateStyleAndLayoutRecursive(LayoutUpdateKind::Paint)?;
            // StyleEngine::UpdateColorSchemeBackground runs with each frame's
            // style update (style_engine.cc:4236, 4586): the root element's
            // used color-scheme just resolved selects each LocalFrameView's
            // color-adjust backdrop before Paint reads it.
            self.state.UpdateBaseBackgroundColors();
        }
        // LocalFrameView::UpdateLifecyclePhasesInternal runs the post-layout
        // snapshot clients once per update, then style and layout again if
        // one invalidated them (local_frame_view.cc:2461-2513): the
        // scroll-marker groups apply their selected markers here.
        if self.state.RunScrollMarkerSnapshotSteps() {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateStyleAndLayout");
            self.state.UpdateStyleAndLayoutRecursive(LayoutUpdateKind::Paint)?;
            paint_clean = self.FramesPaintClean();
        }
        // The post-layout steps' ExecutePendingScrollMarkerSelectionUpdates
        // (local_frame_view.cc:2815): a newly selected ::scroll-marker
        // scrolls into view in its group's own scroller.
        if self.state.ExecutePendingScrollMarkerSelectionUpdates() {
            paint_clean = self.FramesPaintClean();
        }
        // Every update runs the post-layout IntersectionObserver step, a
        // clean one included (a scroll moves content-visibility: auto
        // subtrees across the viewport margin).
        let relaid_out = self.RunPostLayoutIntersectionObserverSteps()?;
        if paint_clean && !relaid_out {
            return self.FinishRenderingUpdate(main, None, Vec::new(), Vec::new());
        }
        // Layout ran since the previous rendering update: in this one, or in
        // a Document::UpdateStyleAndLayout measurement in between.
        let main_revision = main.view.revision.get();
        let main_laid_out = main.view.painted_revision.replace(main_revision) != main_revision;
        if defer_caret_for_scroll {
            self.UpdateFramesAppearance(false);
        }
        // An offset cc already applied left every frame PaintClean.
        if self.FramesPaintClean() {
            return self.FinishRenderingUpdate(main, None, Vec::new(), Vec::new());
        }
        // Replaced-content sizes change only with layout or resources.
        if main_laid_out
            || self.state.paint_resources_dirty.get()
            || !main.engines.document.borrow().GetStyleImpact().IsEmpty()
            || !self.presentation.rendering_has_begun
        {
            self.ReconcileResponsiveAutoSizes()?;
            let _trace = browser_tracing::span("lifecycle", "Page.ConfigureDocumentImageContainers");
            self.ConfigureDocumentImageContainers()?;
        }
        let child_paint = self.state.PrepareFramesForPaint()?;
        // PaintArtifactCompositor::DirectlyUpdate* needs a resident artifact
        // and no full paint-property update pending; otherwise
        // LocalFrameView::RemoveAllPendingUpdates (local_frame_view.cc:5527).
        // Blink executes the pending updates only after PrePaintTreeWalk::
        // Walk visited every dirty object (pre_paint_tree_walk.cc:106-109),
        // so a layout in the same update is still walked and painted. The
        // direct update here replaces that walk and the paint, so it is
        // admissible only while the resident Layout result is the one the
        // last Paint walked: after a layout the ordinary walk and paint run
        // (the animated values join them as ordinary property updates).
        let direct_compositor_ready = !main_laid_out
            && !self.state.paint_resources_dirty.get()
            && !self.state.PaintEngine().borrow().AnimationTargetedNodes().is_empty()
            && self.state.widget.LayerTree().is_some_and(|tree| tree.HasResidentPaintArtifact());
        if !direct_compositor_ready {
            let _ = self.state.ApplyPaintMutation(paint::PaintMutation::CancelDeferredPropertyUpdates);
        }
        // RunPaintLifecyclePhase with the PaintController held open for the
        // document-image containers; Paint starts PrePaint with the deferred
        // updates (pre_paint_tree_walk.cc:109) or a pending scroll offset.
        let record = |state: &PageState| state.UpdatePaintWithChildFrames(&child_paint, paint::Until::PaintRecorded);
        let mut recorded = record(self.state);
        if matches!(recorded.scroll_update, Some(Ok(_))) {
            // DirectlyUpdateScrollOffsetTransform recorded nothing; other
            // Paint work (a child frame, a resource, the caret) still records.
            let other_paint_work = self.state.paint_resources_dirty.get()
                || !main.engines.document.borrow().GetStyleImpact().IsEmpty()
                || child_paint.iter().any(|child| {
                    child.runtime.engines.document.borrow().GetDocument().Lifecycle().GetState()
                        != LifecycleState::PaintClean
                });
            trace.set("scroll_records_reused", (!other_paint_work) as u8 as f64);
            if !other_paint_work {
                return self.FinishRenderingUpdate(main, None, child_paint, Vec::new());
            }
            recorded = record(self.state);
        }
        if let Some(update) = recorded.composited_animation_update.take() {
            // PaintArtifactCompositor::DirectlyUpdate*; a rejected node gets
            // this update's full Paint (local_frame_view.cc:2965-2975,3348).
            let directly_updated =
                self.state.widget.UpdateProperties(&update);
            self.state.widget.DidMutateMainCompositor()?;
            if directly_updated {
                // The directly updated cc property values reach the impl
                // tree only through the commit each accepted node requested
                // (LayerTreeHost::SetNeedsCommit, property_tree_manager.cc:
                // 120-136,179-206); the artifact keeps its identity, so the
                // test presenter's PaintInto must not reuse the frame it
                // presented before the update.
                self.state.widget.InvalidatePreparedArtifact();
                self.StartCompositorAnimations(main, &update.bindings)?;
                let lifecycle = main.engines.document.borrow().GetDocument().Lifecycle().clone();
                CommitRetainedPaintLifecycle(&lifecycle);
                main.engines.document.borrow_mut().DidCommitPaint();
                self.state.ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
                self.state.widget.ClearNeedsBeginMainFrame();
                // A direct update never enters the paint lifecycle: no
                // post-paint observers, no LocalDOMWindow::DidPaint.
                self.UpdateCursor();
                return Ok(());
            }
            // Rejected: continue from the PrePaint Paint retained.
            recorded = record(self.state);
        }
        debug_assert!(recorded.composited_animation_update.is_none());
        let requirements = self.state.PaintEngine().borrow().Artifact()
            .expect("successful paint has artifact")
            .DocumentImageContainerRequirements();
        let rerecord = {
            let _trace = browser_tracing::span("lifecycle", "Page.ConfigurePaintDocumentImageContainers");
            self.ConfigurePaintDocumentImageContainers(requirements)?
        };
        if rerecord {
            // Re-record once so every display item names its exact key.
            record(self.state);
        }
        let output = self
            .state
            .UpdatePaintWithChildFrames(&child_paint, paint::Until::Paint)
            .output
            .expect("Until::Paint commits the held recording");
        // Frame-local node ids must be resolved against the same LayoutView
        // that contributed the fragment to this shared paint artifact.
        let mut bindings = Vec::new();
        if animation::CSS_ANIMATIONS_ENABLED {
            for doc in std::iter::once(main).chain(child_paint.iter().map(|child| &child.runtime)) {
                let targets = doc.engines.animation.borrow().CompositorCandidates()
                    .into_iter()
                    .map(|candidate| candidate.key.node_id)
                    .collect::<BTreeSet<_>>();
                if targets.is_empty() {
                    continue;
                }
                let _document_lease = crate::page::LeaseLayoutDocument(&doc.engines.document);
                let layout = doc.Layout().borrow();
                let layout_output = layout.GetLayoutResult()
                    .expect("a committed Paint borrows the resident LayoutView result");
                let nodes = targets.into_iter().collect::<Vec<_>>();
                let properties = self.state.PaintEngine().borrow()
                    .CompositedAnimationPropertyBindings(&layout_output, &nodes);
                if !properties.is_empty() {
                    bindings.push((doc.clone(), properties));
                }
            }
        }
        self.FinishRenderingUpdate(main, Some(output), child_paint, bindings)
    }

    /// LocalFrameView::UpdateLifecyclePhases' early return.
    fn FramesPaintClean(&self) -> bool {
        self.presentation.rendering_has_begun && self.state.AllFramesPaintClean()
    }

    /// The end of every rendering update (a committed Paint `output`, the
    /// direct scroll update or a retained artifact): RunPaintLifecyclePhase's
    /// tail, LocalDOMWindow::DidPaint, the presented frame, then the
    /// compositor animations bound to the committed property nodes.
    fn FinishRenderingUpdate(
        &mut self,
        main: &FrameDocument,
        output: Option<paint::PaintOutput>,
        child_paint: Vec<LocalFramePaint>,
        bindings: Vec<(Rc<FrameDocument>, Vec<paint::artifact::CompositedAnimationPropertyBinding>)>,
    ) -> io::Result<()> {
        let painted = output.is_some();
        if let Some(output) = output {
            let _trace = browser_tracing::span("lifecycle", "Page.CommitPaintToLayout");
            self.state.FrameTree().CommitPaint(child_paint);
            self.state.MainWindowPerformanceTiming().EventTimingSource().OnPaintFinished();
            // local_frame_view.cc:3185-3227.
            let artifact = output.IntoArtifact();
            self.state.CountPaintUseCounters(&artifact);
            // RunPaintLifecyclePhase's PaintTiming::NotifyPaint and the
            // paint timing detectors' presentation-time registration.
            self.NotifyPaintTiming(main, &artifact);
            self.state.MainFrameLoader().DidBeginRendering();
            // The hover state is marked dirty by the layout itself
            // (LocalFrameView::PerformPostLayoutTasks, PageState::
            // UpdateFrameLayout), not by the paint commit.
        }
        let lifecycle = main.engines.document.borrow().GetDocument().Lifecycle().clone();
        CommitRetainedPaintLifecycle(&lifecycle);
        // LocalFrameView::paint_frame_count_ across the main Documents.
        self.presentation.DidPaint();
        main.engines.document.borrow_mut().DidCommitPaint();
        if painted {
            self.state.ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
        }
        self.state.paint_resources_dirty.set(false);
        self.state.widget.ClearNeedsBeginMainFrame();
        if let Some(window) = self.state.MainFrame().DomWindow() {
            let _trace = browser_tracing::span("lifecycle", "Page.ScriptsDidPaint");
            window.DidPaint();
        }
        if let (Some(frame), Some(artifact)) = (self.presentation.PresentedFrame(self.state), self.state.CurrentPaintArtifact()) {
            self.state.view_client.borrow_mut().DidPresentFrame(&frame, &artifact);
        }
        // The artifact enters the compositor before its KeyframeModels.
        for (doc, properties) in bindings {
            self.StartCompositorAnimations(&doc, &properties)?;
        }
        self.state.StartLinkHighlightAnimation()?;
        self.UpdateCursor();
        Ok(())
    }
}

/// The lifecycle doors of the Page's frames.
impl PageState {
    /// Document::UpdateStyleAndLayoutTree for frame `token`'s Document.
    pub(crate) fn UpdateStyleAndLayoutTree(&self, token: u64) {
        let tree = self.FrameTree().clone();
        let (Some(frame), Some(doc)) = (tree.FrameOrMain(token), tree.FrameDocument(token)) else {
            return;
        };
        self.UpdateFrameStyle(&frame, &doc);
    }

    /// SelectionEditor's posted text-overflow layout invalidations for `doc`
    /// (LayoutMutation::Selection). Returns whether layout was invalidated.
    pub(super) fn ApplyFrameTextOverflowLayoutInvalidations(&self, doc: &FrameDocument) -> bool {
        let pending =
            std::mem::take(&mut *doc.pending_text_overflow_layout_invalidations.borrow_mut());
        if pending.is_empty() {
            return false;
        }
        let invalidated = {
            let mut layout = doc.Layout().borrow_mut();
            let owner = doc.engines.document.borrow();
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
            doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        }
        invalidated
    }

    /// Document::UpdateStyleAndLayout for frame `token`'s Document, its
    /// ancestors first (LocalOwner()->GetDocument().UpdateStyleAndLayout).
    pub(super) fn UpdateStyleAndLayoutForFrame(&self, token: u64) -> io::Result<()> {
        if self.MainFrame().CurrentDocument().is_some_and(|doc| doc.engines.layout.is_some()) {
            return self.RunLayoutForFrame(token);
        }
        self.UpdateStyleAndLayoutTree(token);
        Ok(())
    }

    pub(super) fn RunLayoutForFrame(&self, token: u64) -> io::Result<()> {
        let tree = self.FrameTree().clone();
        let frame = tree.FrameOrMain(token).ok_or_else(|| io::Error::other("detached LocalFrame"))?;
        if let Some(parent) = frame.Parent() {
            self.UpdateStyleAndLayoutForFrame(parent.state.Identity())?;
        }
        let doc = tree.FrameDocument(token).ok_or_else(|| io::Error::other("detached frame Document"))?;
        // A display:none owner has no embedded geometry (frame_view.cc:
        // 282-305). A synchronous read still updates the active Document's
        // style (document.cc:3143-3157), without failing the navigation.
        let Some(laid_out) = self.UpdateFrameStyleAndLayout(&frame, &doc, LayoutUpdateKind::Layout)
        else {
            self.UpdateFrameStyle(&frame, &doc);
            return Ok(());
        };
        if laid_out {
            // Paint must commit the new resident geometry.
            self.ScheduleFrame();
        }
        Ok(())
    }

    /// `UpdateStyleAndLayoutForFrame`, reporting a failure to the client.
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
        let owner = doc.engines.document.borrow();
        StyleClean(owner.GetDocument())
            && owner.GetStyleImpact().IsEmpty()
            && !owner.GetDocument().HasPendingGeometryInputs()
    }

    /// Every non-throttled frame's Document is at kPaintClean with nothing
    /// pending, the local root's result is paint-ready and its artifact
    /// covers the Page's resources. A child frame not laid out yet does not
    /// count.
    pub(super) fn AllFramesPaintClean(&self) -> bool {
        if self.FrameTree().NeedsLifecycle() || self.paint_resources_dirty.get() {
            return false;
        }
        let frames_clean = self.FrameTree().FramesInTreeOrder().iter().all(|frame| {
            let Some(doc) = frame.CurrentDocument() else {
                return !frame.IsLocalRoot();
            };
            if frame.IsLocalRoot() {
                if !HasPaintReadyLayoutResult(&doc) {
                    return false;
                }
            } else if !doc.view.DidFirstLayout() || doc.view.ShouldSkipLifecycle(&doc) {
                return true;
            }
            !doc.engines.document.HasPendingScrollUpdates()
                && doc.engines.document.borrow().GetDocument().Lifecycle().GetState()
                    == LifecycleState::PaintClean
                && self.FrameStyleAndImpactClean(&doc)
        });
        frames_clean && !self.PaintResourcesRequireRepaint()
    }

    /// The committed artifact lacks a document image's exact
    /// SVGImageForContainer record or a canvas's DrawImage record
    /// (HTMLCanvasPainter, a context created after the first paint).
    fn PaintResourcesRequireRepaint(&self) -> bool {
        let (Some(artifact), Some(main)) = (self.CurrentPaintArtifact(), self.MainFrame().CurrentDocument())
        else {
            return true;
        };
        let layout = main.Layout().borrow();
        !artifact.HasExactDocumentImageContainerRecords()
            || layout.Query().Canvases().iter().any(|canvas| {
                artifact.image_dependencies.dependencies(canvas.resource_id).is_empty()
            })
    }

    /// Each frame's canvases (HTMLCanvasElement::DidDraw, one front buffer
    /// for the whole update) and image catalog (ImageResourceContent::
    /// NotifyObservers) reach its Layout, which rejects unchanged values.
    /// Kept: their owners do not yet send these doors themselves (R11 gap).
    fn SnapshotCanvasPaintResources(&self) {
        let _trace = browser_tracing::span("lifecycle", "Page.SnapshotCanvasPaintResources");
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let mut invalidation = foundation::LifecycleInvalidation::NONE;
            {
                let owner = doc.engines.document.borrow();
                let canvases = owner.GetDocument().SnapshotCanvasPaintResources();
                let mut engine = doc.Layout().borrow_mut();
                if engine.Query().Canvases()[..] != canvases[..] {
                    invalidation |= engine.Apply(
                        owner.GetDocument(),
                        layout::mutation::LayoutMutation::CanvasesChanged(canvases.into()),
                    );
                }
                if let Some(resources) = doc.Resources() {
                    invalidation |= engine.Apply(
                        owner.GetDocument(),
                        layout::mutation::LayoutMutation::ImagesChanged(resources.Images()),
                    );
                }
            }
            if invalidation.layout {
                doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
            }
            if invalidation.paint || invalidation.paint_resources {
                self.paint_resources_dirty.set(true);
            }
        }
    }

    /// LayoutSelection::Commit of `doc`'s pending selection
    /// (LocalFrameView::RunPrePaintLifecyclePhase).
    fn CommitFrameLayoutSelection(&self, doc: &FrameDocument) {
        if !doc.editing.selections.layout_selection.borrow().HasPendingSelection() {
            return;
        }
        let owner = doc.engines.document.borrow();
        let document = owner.GetDocument();
        // The selection engine lends the traversal for this commit. An empty
        // selection still clears any pending highlight in LayoutSelection.
        let commit: &mut crate::LayoutSelectionVisitor<'_> = &mut |range| {
            doc.Layout().borrow_mut().Apply(
                document,
                layout::mutation::LayoutMutation::Selection(
                    layout::queries::selection::SelectionMutation::CommitLayoutSelection {
                        range,
                        hidden: false,
                    },
                ),
            );
        };
        if let Some(frame) = doc.Interaction() {
            frame.Query().WithLayoutSelection(document, commit);
        } else {
            commit(None);
        }
    }

    /// RunPrePaintLifecyclePhase's hooks for every frame (LayoutSelection
    /// commit, editing state), the blocking wheel targets this PrePaint's
    /// hit-test data reads, and the child frames Paint walks
    /// (ForAllNonThrottledLocalFrameViews), collected once per update.
    fn PrepareFramesForPaint(&self) -> io::Result<Vec<LocalFramePaint>> {
        let _trace = browser_tracing::span("lifecycle", "Page.PreparePaintInputs");
        for frame in self.FrameTree().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                self.CommitFrameLayoutSelection(&doc);
                doc.engines.document.borrow().EmitEditingState(doc.editing.clone(), |document, mutation| {
                    doc.Layout().borrow_mut().Apply(document, mutation);
                });
            }
        }
        let _consumed_by_pre_paint = self.ApplyPaintMutation(
            paint::PaintMutation::BlockingWheelEventHandlersChanged(
                self.MainFrame()
                    .CurrentDocument()
                    .expect("the main frame has a current Document")
                    .BlockingWheelEventHandlerTargets(),
            ),
        );
        self.FrameTree().CollectPaintFrames()
    }

    /// DocumentAnimations' `mutation` on `frame`'s Document `doc`.
    pub(super) fn ApplyFrameAnimationMutation(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        mutation: animation::AnimationMutation,
    ) {
        let output = doc.engines.animation.borrow_mut().ApplyMutation(mutation).unwrap_or_else(|_| {
            dom::error::invalid_argument("animation time must be finite and frame ordered")
        });
        self.ApplyFrameAnimationOutput(frame, doc, output);
    }

    /// `doc`'s animation output: animation styles reach the Document
    /// (Element::SetNeedsAnimationStyleRecalc), deferred property updates the
    /// local root's Paint (SetNeedsUpdateDeferredPaintProperties), and a
    /// running animation requests the next animation frame.
    pub(super) fn ApplyFrameAnimationOutput(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        output: animation::AnimationOutput,
    ) {
        for mutation in output.document {
            let effects = doc.engines.document.ApplyAnimationMutation(mutation);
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
        // The CSS transition / animation events: Document::
        // EnqueueAnimationFrameEvent, for the next animation frame's step 11.
        if animation::CSS_ANIMATIONS_ENABLED && !output.events.is_empty() {
            let invalidation = doc.engines.document.EnqueueCSSAnimationEvents(output.events);
            frame.ApplyInvalidation(invalidation);
        }
    }

    /// LocalFrameView::SetNeedsLayout for the local root: its Document's
    /// lifecycle returns to kStyleClean.
    pub(super) fn InvalidateLayoutOutput(&self) {
        if let Some(main) = self.MainFrame().CurrentDocument() {
            main.engines.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        }
    }

    /// LocalFrameView::GetPaintArtifact (local_frame_view.cc:4399-4406),
    /// borrowed from PaintEngine (paint_controller.h:96-99).
    pub(super) fn CurrentPaintArtifact(&self) -> Option<std::cell::Ref<'_, Arc<paint::artifact::PaintArtifact>>> {
        std::cell::Ref::filter_map(self.paint.as_ref()?.paint().borrow(), |paint| paint.Artifact()).ok()
    }

    /// LocalFrameView::UpdateBaseBackgroundColorRecursively
    /// (local_frame_view.cc:1805-1811): every local frame's view holds the
    /// Page's base background color (LocalFrame::CreateView sets it for each
    /// frame, local_frame.cc:484), and each view decides on its own whether
    /// ViewPainter paints it (ShouldPaintBaseBackgroundColor, :1800-1803) and
    /// which color it is (BaseBackgroundColor, :1746-1752). A child frame
    /// paints no base backdrop unless its color-scheme backdrop applies, so
    /// the parent shows through it. Layout and Paint reject unchanged facts.
    pub(super) fn UpdateBaseBackgroundColors(&self) {
        let color = self.base_background_color.get();
        let paints = self.should_paint_base_background_color.get();
        let clear = self.should_clear_document_background.get();
        let forced_colors = !matches!(
            self.settings.forced_colors.get(),
            style::media_queries::forced_colors::ForcedColors::kNone
        );
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let facts = FrameBaseBackgroundFacts(&frame, &doc, color, paints, clear, forced_colors);
            let mut invalidation = foundation::LifecycleInvalidation::NONE;
            if frame.IsLocalRoot() {
                // The local root's PaintController publishes its view's
                // facts on the artifact catalog.
                invalidation |= self.ApplyPaintMutation(paint::PaintMutation::SetBaseBackgroundColor {
                    color: facts.color,
                    paints_opaque: facts.paints_opaque,
                    clear: facts.clear,
                });
            }
            {
                // A Document whose arena is lent up the stack (its parser)
                // takes the facts at the next update.
                let Ok(owner) = doc.engines.document.Cell().try_borrow() else {
                    continue;
                };
                invalidation |= doc.Layout().borrow_mut().Apply(
                    owner.GetDocument(),
                    layout::mutation::LayoutMutation::SetBaseBackgroundColor(facts),
                );
            }
            if !invalidation.paint {
                continue;
            }
            self.paint_resources_dirty.set(true);
            if !frame.IsLocalRoot() {
                // LocalFrameView::SetBaseBackgroundColor / SetUseColorAdjust-
                // Background: LayoutView::SetBackgroundNeedsFullPaintInvalidation
                // (local_frame_view.cc:1760-1761, 1789-1797). The local
                // root's host setters invalidate its view themselves.
                frame.InvalidatePaint();
            }
        }
    }

    /// FrameCaret::SetVisibleIfActive's frame half (frame_caret.cc:254-279):
    /// Paint updates the caret's effect node in place, then the local root's
    /// PaintArtifactCompositor::DirectlyUpdateCompositedOpacityValue writes
    /// the opacity into the main cc effect tree and requests a commit
    /// (property_tree_manager.cc). `false` when no caret effect is
    /// composited yet: the caller repaints the caret instead.
    pub(super) fn SetCaretVisibleIfActive(&self, visible: bool) -> bool {
        self.ApplyPaintMutation(paint::PaintMutation::SetCaretVisibleIfActive { visible });
        let Some(effect) = self.PaintEngine().borrow().Query().CaretEffectNode() else {
            return false;
        };
        let update = paint::artifact::CompositedAnimationPropertyUpdate {
            effects: vec![effect],
            ..Default::default()
        };
        let directly_updated = self.widget.UpdateProperties(&update);
        if directly_updated {
            // The value reaches the impl tree through the commit the update
            // requested; the test presenter must not reuse its last frame.
            let _ = self.widget.DidMutateMainCompositor();
            self.widget.InvalidatePreparedArtifact();
        }
        directly_updated
    }

    /// The Page's one door into Paint; the caller routes the invalidation.
    pub(super) fn ApplyPaintMutation(&self, mutation: paint::PaintMutation) -> foundation::LifecycleInvalidation {
        let Some(paint) = &self.paint else {
            return foundation::LifecycleInvalidation::NONE;
        };
        paint.ApplyPaint(mutation)
    }

    /// One Paint Update over the local root's LayoutView and the prepared
    /// child LocalFrameViews, each root fragment and Document borrowed for
    /// the call (LayoutView::GetPhysicalFragment(0)).
    pub(super) fn UpdatePaintWithChildFrames(
        &self,
        child_paint: &[LocalFramePaint],
        until: paint::Until,
    ) -> paint::PaintUpdateResult {
        let records = matches!(until, paint::Until::PaintRecorded);
        if !records && browser_tracing::enabled() {
            if let Some(tree) = self.widget.LayerTree() { tree.TraceLayerTree(); }
        }
        if !matches!(until, paint::Until::Paint) {
            self.visual_viewport.UpdatePaintPropertyNodesIfNeeded(self.MainFrame());
        }
        let main = self.MainFrame().CurrentDocument().expect("the local root paints its Document");
        let layout = main.Layout().borrow();
        let layout_output = layout.GetLayoutResult().expect("Paint borrows the resident LayoutView result");
        let _svg_resources = layout.Pointer().SVGResourceQueryScope();
        let child_layouts = child_paint.iter().map(|child| child.runtime.Layout().borrow()).collect::<Vec<_>>();
        let child_outputs = FrameTree::ChildLayoutResults(&child_layouts);
        let child_documents = FrameTree::ChildDocuments(child_paint);
        let views = FrameTree::PaintInputs(
            &layout_output,
            &*layout,
            child_paint,
            &child_layouts,
            &child_outputs,
            &child_documents,
        );
        // Each child LocalFrameView by its owner's DisplayItemClient, which
        // names the frame of its LayoutShiftTracker's reports.
        let child_owner_clients: Vec<u64> = views
            .iter()
            .map(|view| view.owner.paint.DisplayItemClientId())
            .collect();
        // Borrowed after the visual viewport, which may write the Document.
        let dom = main.engines.document.borrow();
        let document = records.then(|| dom.GetDocument().CanvasDocumentIdentity());
        let mut result = self.PaintEngine().borrow_mut().Update(
            paint::PaintUpdateInput {
                layout: &layout_output,
                dom: dom.GetDocument(),
                frames: Some(views.as_slice()),
                editing: if records { main.editing.PaintState(dom.GetDocument()) } else { Default::default() },
                lifecycle: None,
                document,
            },
            until,
        );
        drop(dom);
        // Each LocalFrameView's LayoutShiftTracker::NotifyPrePaintFinished
        // shift of this update's PrePaint walks (ReportShift, or the
        // pointerdown buffer), for that frame's Window, one entry per walk.
        for shift in std::mem::take(&mut result.layout_shift) {
            let document = match shift.frame {
                None => Some(&main),
                Some(owner) => child_owner_clients
                    .iter()
                    .position(|client| *client == owner)
                    .map(|index| &child_paint[index].runtime),
            };
            let Some(document) = document else {
                continue;
            };
            let rect = |rect: &paint::artifact::PaintRect| webapi::realm_global::ReportedRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            };
            let sources = shift
                .sources
                .iter()
                .map(|source| webapi::realm_global::ReportedLayoutShiftSource {
                    node: Some(source.node_id),
                    previous_rect: rect(&source.old_visual_rect),
                    current_rect: rect(&source.new_visual_rect),
                })
                .collect();
            let start_time = self.CompositorClock().InputTime(std::time::Instant::now());
            document.NotifyLayoutShift(start_time, shift.score, shift.weighted_score, sources);
        }
        result
    }
}

/// LocalFrameView::UseColorAdjustBackground (local_frame_view.h).
#[derive(Clone, Copy, PartialEq)]
enum UseColorAdjustBackground {
    kNo,
    kIfBaseNotTransparent,
    kYes,
}

/// Whether `style` resolves to the dark used color-scheme
/// (ComputedStyle::UsedColorScheme).
fn UsesDarkColorScheme(style: &layout_style::style::computed_style::ComputedStyle) -> bool {
    matches!(
        style.UsedColorScheme(),
        layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
    )
}

/// StyleEngine::UpdateColorSchemeBackground (style_engine.cc:4589-4643) for
/// `frame`'s Document `doc`: the LocalFrameView's UseColorAdjustBackground
/// and StyleEngine::ColorAdjustBackgroundColor (style_engine.cc:4707-4712).
fn UpdateColorSchemeBackground(
    frame: &LocalFrame,
    doc: &FrameDocument,
    in_main_frame: bool,
    forced_colors: bool,
) -> (UseColorAdjustBackground, Color) {
    const WHITE: Color = Color {
        red: 1.0,
        green: 1.0,
        blue: 1.0,
        alpha: 1.0,
    };
    if forced_colors {
        // style_engine.cc:4598-4602: the main frame takes kIfBaseNotTransparent
        // with StyleEngine::ForcedBackgroundColor (the forced Canvas system
        // color, style_engine.cc:4673-4681). That color does not reach the
        // Page yet, so the view keeps its base color; child frames stay
        // transparent as in Blink.
        return (UseColorAdjustBackground::kNo, WHITE);
    }
    // style_engine.cc:4608-4620: the root element's used color-scheme (light
    // without a root element or its style).
    // Not translated: SupportsDarkColorScheme for a root without style and
    // the AboutBlankPageRespectsDarkModeOnUserAction adjustment.
    let (root_is_dark, on_initial_empty_document) = {
        let Ok(owner) = doc.engines.document.Cell().try_borrow() else {
            return (UseColorAdjustBackground::kNo, WHITE);
        };
        let document = owner.GetDocument();
        let root_is_dark = document
            .DocumentElement()
            .and_then(|root| document.ResolvedStyleFor(root))
            .and_then(|resolved| resolved.ComputedStyle())
            .is_some_and(UsesDarkColorScheme);
        // FrameLoader::IsOnInitialEmptyDocument: the frame's Document is its
        // initial about:blank.
        (root_is_dark, document.IsInitialEmptyDocument())
    };
    // style_engine.cc:4621-4624: color_scheme_background_.
    let color_scheme_background = if root_is_dark {
        Color {
            red: 18.0 / 255.0,
            green: 18.0 / 255.0,
            blue: 18.0 / 255.0,
            alpha: 1.0,
        }
    } else {
        WHITE
    };
    let use_color_adjust_background = if in_main_frame {
        // style_engine.cc:4625-4629.
        if root_is_dark {
            UseColorAdjustBackground::kIfBaseNotTransparent
        } else {
            UseColorAdjustBackground::kNo
        }
    } else {
        // style_engine.cc:4630-4638: an iframe paints a solid backdrop only
        // when its owner element's used color-scheme (StyleEngine::
        // owner_color_scheme_, set from HTMLFrameOwnerElement::GetColorScheme
        // through Document::WillChangeFrameOwnerProperties,
        // html_frame_owner_element.cc:885-889, document.cc:6843) differs from
        // its root element's, and not on the initial empty document.
        // Otherwise iframes are transparent.
        let owner_is_dark = frame
            .state
            .Owner()
            .zip(frame.Parent().and_then(|parent| parent.CurrentDocument()))
            .is_some_and(|(owner, parent)| {
                let Ok(parent) = parent.engines.document.Cell().try_borrow() else {
                    return false;
                };
                let document = parent.GetDocument();
                document
                    .FindNodeById(owner.Id())
                    .and_then(|node| document.ResolvedStyleFor(node))
                    .and_then(|resolved| resolved.ComputedStyle())
                    .is_some_and(UsesDarkColorScheme)
            });
        if root_is_dark != owner_is_dark && !on_initial_empty_document {
            UseColorAdjustBackground::kYes
        } else {
            UseColorAdjustBackground::kNo
        }
    };
    (use_color_adjust_background, color_scheme_background)
}

/// The base background facts of `frame`'s LocalFrameView, whose
/// base_background_color_ is the Page's color (`paints` false is
/// WebViewImpl::SetBaseBackgroundColorOverrideTransparent, a transparent
/// base): ShouldUseColorAdjustBackground (local_frame_view.cc:1739-1744),
/// BaseBackgroundColor (:1746-1752) and ShouldPaintBaseBackgroundColor
/// (:1800-1803).
fn FrameBaseBackgroundFacts(
    frame: &LocalFrame,
    doc: &FrameDocument,
    color: Color,
    paints: bool,
    clear: bool,
    forced_colors: bool,
) -> layout::values::BaseBackgroundFacts {
    // Blink: LocalFrameView::ShouldPaintBaseBackgroundColor and
    // StyleEngine::UpdateColorSchemeBackground branch on
    // Document::IsInMainFrame (local_frame_view.cc:1800-1803,
    // style_engine.cc:4599, 4625).
    let in_main_frame = frame.IsMainFrame();
    let base_is_transparent = !paints
        || (color.red == 0.0 && color.green == 0.0 && color.blue == 0.0 && color.alpha == 0.0);
    let (use_color_adjust_background, color_scheme_background) =
        UpdateColorSchemeBackground(frame, doc, in_main_frame, forced_colors);
    let should_use_color_adjust_background = match use_color_adjust_background {
        UseColorAdjustBackground::kYes => true,
        UseColorAdjustBackground::kIfBaseNotTransparent => !base_is_transparent,
        UseColorAdjustBackground::kNo => false,
    };
    layout::values::BaseBackgroundFacts {
        color: if should_use_color_adjust_background {
            color_scheme_background
        } else {
            color
        },
        paints_opaque: should_use_color_adjust_background || (in_main_frame && paints),
        clear,
    }
}

/// PageAnimator::ScheduleVisualUpdate: WidgetBase's needs_begin_main_frame.
impl PageState {
    pub(super) fn ScheduleVisualUpdate(&self) {
        self.ScheduleFrame();
    }
    /// Requests a frame (LocalFrameView::ScheduleAnimation).
    pub(super) fn ScheduleFrame(&self) {
        if self.paint.is_some() {
            self.widget.SetNeedsBeginMainFrame();
        }
    }
}

// WebViewImpl's page scale steps around the main frame's style and layout
// (page_scale_constraints.rs holds PageScaleConstraintsSet).
impl PageState {
    /// WebViewImpl::UpdatePageDefinedViewportConstraints, before style and
    /// layout so media queries and viewport units see the layout size.
    pub(super) fn UpdatePageDefinedViewportConstraints(
        &self,
        frame: &local_frame::LocalFrame,
        doc: &FrameDocument,
    ) -> bool {
        let mut set = self.visual_viewport.constraints.borrow_mut();
        if set.widget.is_none() {
            return false;
        }
        let meta = if set.viewport_meta_enabled {
            doc.engines.document.borrow().GetDocument().ViewportMetaContent()
        } else {
            None
        };
        let Some(size) = set.UpdatePageDefinedConstraints(frame.generation.get(), meta) else {
            return false;
        };
        drop(set);
        if doc.view.layout_size.get() != size {
            if let Some(window) = doc.Window() {
                window.ResizeViewport(
                    size.width,
                    size.height,
                    self.FrameEnvironment().device_pixel_ratio,
                );
            }
            self.ResizeLayoutViewport(document::ViewportMutation { size });
        }
        true
    }

    /// WebViewImpl::ResizeAfterLayout. Only a change to the frame bounds
    /// requires another layout pass. Pinches never resize the CSS viewport.
    pub(super) fn RefreshPageScaleFactor(&self, doc: &FrameDocument) -> bool {
        let viewport = &self.visual_viewport;
        let Some(page) = viewport.constraints.borrow().resolved else {
            // A narrower desktop window can leave the old pan outside the
            // visible range, even though no page-defined constraints apply.
            if viewport.zoom.borrow().VisualOffset() != gfx::Vector2dF::default() {
                viewport.ClampToBoundaries(self.VisibleViewportSize(), self.MainFrameSize());
            }
            return false;
        };
        let Some(mut geometry) = doc.view.layout_viewport.get() else {
            return false;
        };
        let Some(facts) = viewport.ViewportFacts(self.MainFrame()) else {
            return false;
        };
        let widget = self.WidgetSize();
        let width = self.WidgetViewportSize().width();
        let contents = facts
            .document_size
            .width()
            .max(self.ZoomedSize(page.layout).width());
        let (initial, minimum, maximum) = page.FitToContentsWidth(width, contents);
        let mut zoom = viewport.zoom.borrow_mut();
        let mut settings = zoom.Settings();
        // DidChangeContentsSize: follow late growth only while still at
        // the old fit scale and the page requested a smaller or auto scale.
        let mut set = viewport.constraints.borrow_mut();
        // A host may lock gestures while still fitting the mobile document.
        let (minimum, maximum) = if set.touch_zoom { (minimum, maximum) } else { (initial, initial) };
        let grew = contents > std::mem::replace(&mut set.contents_width, contents);
        let reset = std::mem::take(&mut set.needs_reset)
            || (grew
                && zoom.Scale() == settings.minimum_scale
                && page.initial.is_none_or(|v| v < settings.minimum_scale));
        drop(set);
        let scale = if reset {
            initial
        } else {
            zoom.Scale().clamp(minimum, maximum)
        };
        if scale != zoom.Scale() {
            viewport.resize_pending.set(true);
        }
        settings.minimum_scale = minimum;
        settings.maximum_scale = maximum;
        zoom.SetScaleAndSettings(scale, settings);
        self.widget.UpdatePageScale(&zoom);
        // WebViewImpl::MainFrameSize: at minimum scale the entire visual
        // viewport must fit inside the scrollable frame.
        let size = layout::values::IntSize {
            width: (widget.width as f32 / minimum).ceil() as i32,
            height: (widget.height as f32 / minimum).ceil() as i32,
        };
        let frame_size = self.ZoomedSize(layout::values::Size {
            width: size.width.into(),
            height: size.height.into(),
        });
        drop(zoom);
        viewport.ClampToBoundaries(facts.size, frame_size);
        let expanded = (size != geometry.size).then_some(size);
        if geometry.root_scroller_visible_size == expanded {
            return false;
        }
        geometry.root_scroller_visible_size = expanded;
        doc.SetLayoutSize(doc.view.layout_size.get(), Some(geometry))
    }
}
