//! The frame tree's `FrameHost` for Interaction
//! (`interaction::embedder::frame`): the LocalFrame, the one lifecycle door,
//! the borrowed per-query `FrameView` (LocalFrameView + Document + LayoutView
//! + the Page's PaintLayers + StyleEngine, built under the Document lease),
//! Layout's mutation door, ScrollableArea::SetScrollOffset, scroll-result
//! routing, scrollbar paint invalidation, the editing-style computation and
//! drag-image paint. Assembly only: every computation over a view runs in
//! Interaction; this file resolves the frame's owners, borrows them and
//! routes the doors to the Page lifecycle.
mod queries;
use layout::mutation::{FrameUpdate, ScrollUpdate};

use super::local_frame::LocalFrame;
use super::*;
use interaction::embedder::frame::{
    AssertNoFrameViewOpen, DragImageRequest, DragImageResult, EditingStyleAnswer,
    EditingStyleQuery, FrameHost, FrameMutation, ScrollQuery, FrameRef, FrameView, FrameViewError, FrameViewProof,
    FrameViewScope, FrameViewState, InteractionFrameId, LifecycleTarget, PageViewState,
    PaintedDragImage, ScrollOffsetMutation, ScrollbarPaintInvalidation, WidgetScreenGeometry,
};

/// The FrameHost of one Page's frame tree, shared by every frame's
/// Interaction (bound by `InteractionEngine::Attach` with the frame's
/// identity). Holds the tree weakly: the tree owns the frames whose
/// Interactions hold this host.
pub(crate) struct FrameViewHost {
    tree: Weak<LocalFrame>,
}

#[allow(non_snake_case)]
impl FrameViewHost {
    pub(crate) fn For(tree: &Rc<LocalFrame>) -> Rc<Self> {
        Rc::new(Self {
            tree: Rc::downgrade(tree),
        })
    }

    /// A frame binding for calls that originate in the Page.
    pub(crate) fn Binding(frame: &Rc<LocalFrame>) -> Option<interaction::mutation::FrameHostBinding> {
        let tree = frame.LocalFrameRoot()?;
        Some(interaction::mutation::FrameHostBinding {
            frame: frame.state.Identity(),
            host: Self::For(&tree),
        })
    }

    /// Script can reenter layout after the lifecycle update's scope has
    /// closed. Text, range and caret queries and scrolling a selection into
    /// view may allocate inline mappings or shape results during the callback.
    pub(super) fn EnterLayoutHeap() -> foundation::LayoutHeapScope {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        heap
    }

    /// LocalFrame::GetDocument of `frame` while the frame is attached to a
    /// live Page and that Document is its current one.
    fn Owners(
        &self,
        frame: InteractionFrameId,
    ) -> Result<(Rc<LocalFrame>, Rc<LocalFrame>, DocumentEngines), FrameViewError> {
        let tree = self.tree.upgrade().ok_or(FrameViewError::Detached)?;
        let local = tree.FindFrame(frame).ok_or(FrameViewError::Detached)?;
        let doc = local.CurrentDocument().ok_or(FrameViewError::Detached)?;
        if !local.IsCurrentRuntime(&doc) || local.Page().is_none() {
            return Err(FrameViewError::Detached);
        }
        if doc.layout.is_none() { return Err(FrameViewError::NoLayout); }
        Ok((tree, local, doc))
    }
}

/// The scrollbar has no resident composited PaintedScrollbarLayer: Blink's
/// ordinary targeted scrollbar paint invalidation, in the owning frame, then
/// the pending compositor scroll offsets of that main frame.
fn InvalidateCompositedScrollbarPaint(frame: &LocalFrame, element: foundation::CompositorElementId) {
    let Some(page) = frame.Page() else {
        return;
    };
    let frames = page.MainFrame();
    // The child frames' scrollbars first, then the local root's own.
    let local_root = frames.CurrentDocument();
    let requested_main_frame = frames.InvalidateCompositorScrollbarElement(element)
        || local_root.is_some_and(|main| {
        let target = {
            let _document_lease = super::LeaseLayoutDocument(&main.document);
            let target = main.Layout().borrow().Query().CompositorScrollbarOwner(element);
            target
        };
        let invalidated =
            target.is_some_and(|target| main.document.borrow_mut().InvalidatePaintForNode(target));
        if invalidated {
            page.ScheduleFrame();
        }
        invalidated
    });
    if requested_main_frame {
        frames.CommitCompositorScrollOffsets();
    }
}

/// The Page / WebViewImpl / VisualViewport values every frame's view lends
/// (LocalFrame::GetPage).
#[allow(non_snake_case)]
fn PageView(frame: &LocalFrame) -> Option<PageViewState> {
    let page = frame.Page()?;
    let (page_scale, visual_viewport_offset, page_scalable) = {
        let zoom = page.visual_viewport.zoom.borrow();
        let settings = zoom.Settings();
        (
            zoom.Scale(),
            zoom.VisualOffset(),
            settings.minimum_scale != settings.maximum_scale,
        )
    };
    // A scalable desktop page also takes this path during hit testing. Read
    // the widget and frame sizes without borrowing the document's LayoutView.
    let visual_viewport_size = page.VisibleViewportSize();
    let visual_viewport_max_scroll_offset = if page_scalable || page_scale != 1.0 {
        page.visual_viewport.zoom.borrow()
            .MaximumScrollOffset(visual_viewport_size, page.MainFrameSize())
    } else {
        gfx::Vector2dF::default()
    };
    let accepts_load_drops = page
        .view_client
        .try_borrow()
        .is_ok_and(|client| client.AcceptsLoadDrops());
    // The outermost main frame's widget size (the Page's available size at
    // its layout zoom), as the non-located context menu reads it.
    let widget_viewport_size = page.WidgetViewportSize();
    // ChromeClient::GetScreenInfo and the preferred color scheme the cursor
    // reads; the native cursor size is part of it.
    let cursor_screen_info = page.CursorScreenInfo();
    // Page::GetSettings's editing behavior and the UI locale the embedder
    // installed.
    let text_settings = page
        .settings
        .interaction_text_settings
        .try_borrow()
        .ok()
        .and_then(|settings| settings.clone());
    Some(PageViewState {
        page_scale,
        visual_viewport_offset,
        visual_viewport_origin_y: page.widget.ViewportInsets().top as f32,
        page_scalable,
        visual_viewport_size,
        page_focused: page.IsPageFocused(),
        has_begin_frame_source: page.has_begin_frame_source.get(),
        scroll_animator_enabled: page.settings.scroll_animator_enabled.get(),
        accepts_load_drops,
        widget_screen: page.chrome_client.context_menu_widget_geometry.get().map(|widget| WidgetScreenGeometry {
            screen_origin_dip: widget.screen_origin_dip,
            blink_to_dip_scale: widget.blink_to_dip_scale,
        }),
        widget_viewport_size,
        system_cursor_size_dip: cursor_screen_info
            .map(|info| info.host_metrics.system_cursor_size_dip),
        cursor_screen_info,
        text_settings,
        visual_viewport_max_scroll_offset,
    })
}

/// LayoutView::HitTest's lifecycle barrier: the local root's LocalFrameView
/// is updated to PrePaintClean before a resident layer query; a child
/// frame's query prepares the same local-root lifecycle.
#[allow(non_snake_case)]
pub(super) fn PreparePrePaintClean(frame: &LocalFrame) -> Result<(), FrameViewError> {
    let state = frame.Page().ok_or(FrameViewError::Detached)?;
    if state.paint.is_none() { return Err(FrameViewError::NoLayout); }
    let has_layout = state
        .MainFrame()
        .CurrentDocument()
        .ok_or(FrameViewError::Detached)?
        .Layout()
        .borrow()
        .Query()
        .HasCompletedLayoutForHitTest();
    if !has_layout || !state.DocumentLifecycle().IsActive() {
        return Err(FrameViewError::NoLayout);
    }
    // The same synchronous lifecycle barrier used by native geometry
    // bindings completes before borrowing a source output or running JS.
    let _ = state.UpdateStyleAndLayoutForFrame(state.MainFrame().state.Identity());
    // LayoutView::HitTest updates the LocalFrameView lifecycle to
    // PrePaintClean before its resident layer query.
    super::lifecycle::UpdateLifecycleToPrePaintClean(&state).ok_or(FrameViewError::NoLayout)?;
    Ok(())
}

/// Node::UpdateStyleAndLayoutTree's forced ancestor style/tree phase for
/// `node` of `doc` (node.cc:2038-2044; document.cc:2933-2958): force only the
/// ancestor style/tree phase through the DisplayLock forced scope, then sync
/// the existing attachment owner. A child frame's cursor is admitted only
/// after its own lifecycle preparation.
#[allow(non_snake_case)]
pub(super) fn UpdateStyleAndLayoutTreeForNode(frame: &LocalFrame, doc: &DocumentEngines, node: u64) {
    // A child frame's lifecycle runs inside its local root's
    // (LocalFrameView::UpdateLifecyclePhases walks every local frame).
    if !frame.IsLocalRoot() {
        let document = doc.document.borrow();
        assert!(
            document.GetDocument().Lifecycle().GetState()
                >= dom::document_lifecycle::LifecycleState::PrePaintClean,
            "child cursor admitted only after its own lifecycle preparation"
        );
        return;
    }
    let state = frame.Page().expect("live selection document");
    let Some(scope) = doc.document.BeginForcedUpdate(
        node,
        dom::persistent_document::DisplayLockForcedPhase::StyleAndLayoutTree,
        false,
    ) else {
        return;
    };
    // Document::UpdateStyleAndLayoutTree for the selection's frame.
    state.UpdateStyleAndLayoutTree(frame.state.Identity());
    dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
    doc.document.Apply(document::DocumentInput::EndForcedUpdate(scope));
}

#[allow(non_snake_case)]
fn Painted(bitmap: Arc<interaction::embedder::drag::DragImageBitmap>) -> PaintedDragImage {
    PaintedDragImage {
        width: bitmap.width,
        height: bitmap.height,
        row_bytes: bitmap.row_bytes,
        rgba8: bitmap.rgba8.clone(),
    }
}

impl FrameHost for FrameViewHost {
    fn QueryProvider(&self) -> Option<&dyn interaction::embedder::frame::IFrameQueryProvider> {
        Some(self)
    }

    // --- The Page's LocalFrame. ---
    fn Root(&self) -> InteractionFrameId {
        self.tree.upgrade().map_or(0, |tree| tree.state.Identity())
    }
    fn Parent(&self, frame: InteractionFrameId) -> Option<InteractionFrameId> {
        let tree = self.tree.upgrade()?;
        let parent = tree.FindFrame(frame)?.Parent()?;
        Some(parent.state.Identity())
    }
    fn Children(&self, frame: InteractionFrameId) -> Vec<InteractionFrameId> {
        self.tree.upgrade().map_or_else(Vec::new, |tree| {
            tree.ChildrenOf(frame)
                .iter()
                .map(|child| child.state.Identity())
                .collect()
        })
    }
    fn FrameOfNode(&self, node: &dom::Node) -> Option<InteractionFrameId> {
        let tree = self.tree.upgrade()?;
        let owner = |frame: &Rc<LocalFrame>| {
            let doc = frame.CurrentDocument()?;
            if !frame.IsCurrentRuntime(&doc) {
                return None;
            }
            let dom = doc.document.Cell().try_borrow().ok()?;
            node.Index(dom.GetDocument())?;
            Some(frame.state.Identity())
        };
        owner(&tree).or_else(|| tree.Descendants().iter().find_map(owner))
    }
    fn OwnerElement(&self, frame: InteractionFrameId) -> Option<dom::Node> {
        self.tree.upgrade()?.FindSubframe(frame)?.state.Owner()
    }
    fn ContentFrame(&self, parent: InteractionFrameId, owner: &dom::Node) -> FrameRef {
        let Some(tree) = self.tree.upgrade() else {
            return FrameRef::None;
        };
        tree.ChildrenOf(parent)
            .iter()
            .find(|child| child.state.Owner() == Some(*owner))
            .map_or(FrameRef::None, |child| FrameRef::Local(child.state.Identity()))
    }
    fn Generation(&self, frame: InteractionFrameId) -> Option<u64> {
        let tree = self.tree.upgrade()?;
        let frame = tree.FindFrame(frame)?;
        Some(frame.generation.get())
    }
    /// The view under the frame Document's lease: shared borrows of the
    /// Document, its LayoutEngine and StyleEngine and the Page's
    /// PaintEngine; `Busy` when any is borrowed mutably up the stack.
    fn WithFrame(
        &self,
        frame: InteractionFrameId,
        read: &mut dyn FnMut(&FrameView<'_>),
    ) -> Result<(), FrameViewError> {
        let (tree, local, doc) = self.Owners(frame)?;
        let page = local.Page().ok_or(FrameViewError::Detached)?;
        let page_view = PageView(&local).ok_or(FrameViewError::Detached)?;
        let (device_pixel_ratio, layout_zoom_factor) = {
            let environment = page.FrameEnvironment();
            (environment.device_pixel_ratio, environment.layout_zoom_factor)
        };
        // EventHandler::HitTestResultInFrame checks LocalFrameView::Size
        // against a physical HitTestLocation. The root's layout_size is
        // in CSS pixels. Its widget, like a child FrameView, is already zoomed.
        let size = if local.IsLocalRoot() {
            page.MainFrameSize()
        } else {
            local.View().size.get()
        };
        let physical_size = foundation::PhysicalSize::new(
            foundation::LayoutUnit::from_f64(size.width() as f64),
            foundation::LayoutUnit::from_f64(size.height() as f64),
        );
        // A hit test or an IME bounds query can materialize a ShapeResult
        // while reading a clean frame outside the rendering opportunity.
        // Keep its temporary allocations alive through the whole view lease.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        // LayoutObject::GetNode reads the live node on the frame Document's
        // sequence for as long as the view lives.
        let lease = super::LeaseLayoutDocument(&doc.document).ok_or(FrameViewError::Busy)?;
        let _heap = Self::EnterLayoutHeap();
        let dom_ref = doc.document.Cell().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let layout = doc.Layout().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let paint = page.PaintEngine().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let style = doc.Style().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let document = doc.document.Handle();
        // When the local root's cursor update re-selects the cursor: Blink
        // runs EventHandler::UpdateCursor only from its cursor update timer,
        // which LayoutObject::StyleWillChange schedules when an object's
        // cursor changes (layout_object.cc:3417-3424, event_handler.cc:
        // 2391-2399); mouse moves select the cursor themselves. The key is
        // the Document and the frames' count of those requests, under no
        // pending style or layout change, so a clean tree whose cursors did
        // not change keeps the cursor instead of hit testing again after
        // every DOM or layout change.
        let cursor_style_generation = page
            .MainFrame()
            .FramesInTreeOrder()
            .into_iter()
            .filter_map(|frame| frame.CurrentDocument())
            .map(|frame_doc| {
                frame_doc
                    .Layout()
                    .try_borrow()
                    .map_or(0, |layout| layout.Query().CursorStyleGeneration())
            })
            .fold(0u64, u64::wrapping_add);
        let cursor_cache_key = {
            let dom_document = dom_ref.GetDocument();
            let style_state = dom_document.StyleState();
            let clean = !page.widget.NeedsBeginMainFrame()
                && !style_state.all_dirty
                && style_state.changes.is_empty()
                && style_state.dirty_style_elements.is_empty()
                && page.FrameStyleAndImpactClean(&doc)
                && page.AllFramesPaintClean();
            if clean {
                dom_document
                    .CollectionMembershipKey()
                    .map(|(owner, _)| (local.generation.get(), owner.Id(), cursor_style_generation))
            } else {
                None
            }
        };
        let state = FrameViewState {
            // Blink: LocalFrameView::GetScrollableArea returns the
            // RootFrameViewport only for the main frame (local_frame_view.cc).
            is_main_frame: local.IsMainFrame(),
            attached: local.state.Lifecycle().GetState()
                == dom::frame_lifecycle::FrameLifecycleState::Attached,
            has_view: dom_ref.GetDocument().IsActive(),
            did_first_layout: local.DidFirstLayout(),
            lifecycle_updates_active: local.LifecycleUpdatesActive(),
            // This host only defers lifecycle for render-blocking resources.
            // No separate hidden-frame rendering policy is installed.
            should_throttle_rendering: false,
            size: local.View().size.get(),
            generation: local.generation.get(),
            local_root: tree.state.Identity(),
            prepared_revision: local.layout_revision.get(),
            device_pixel_ratio,
            layout_zoom_factor,
            physical_size,
            needs_occlusion_tracking: local.needs_occlusion_tracking.get(),
            rect_in_parent_stable_since: local.View().rect_in_parent_stable_since.get(),
            rect_in_parent_stable_since_for_iov2: local
                .View()
                .rect_in_parent_stable_since_for_iov2
                .get(),
            cursor_cache_key,
        };
        // Hit nodes hand the frame's editing positions on (PositionForPoint,
        // CaretPosition), served by the Document's Interaction.
        let editing_positions: Rc<dyn interaction::embedder::editing::ResidentEditingPositionQueries> =
            match doc.Interaction() {
                Some(interaction) => interaction.EditingPositions(),
                None => Rc::new(interaction::embedder::editing::DetachedEditingPositions),
            };
        let scope = FrameViewScope::Enter();
        let view = FrameView {
            frame,
            document: &document,
            dom: &dom_ref,
            layout: (&*layout).into(),
            paint: paint.Query(),
            style: style.Query(),
            hit_test: &doc.hit_test,
            editing_positions,
            paths: &paint_skia::path_hit_test::SkiaPathHitTestFactory,
            native_paths: Arc::new(paint_skia::svg_shape_path::SkiaNativePathFactory),
            view: state,
            page: &page_view,
            tree: self,
            proof: FrameViewProof::new(&lease, &scope),
        };
        read(&view);
        Ok(())
    }

    // --- LocalFrame / LocalFrameView / Document owner doors. ---
    fn UpdateLifecycle(
        &self,
        frame: InteractionFrameId,
        target: LifecycleTarget,
    ) -> Result<(), FrameViewError> {
        AssertNoFrameViewOpen("FrameHost::UpdateLifecycle");
        let (_, local, doc) = self.Owners(frame)?;
        let page = local.Page().ok_or(FrameViewError::Detached)?;
        match target {
            // Document::UpdateStyleAndLayout: the frame's ancestors first,
            // then the frame (the main frame included).
            LifecycleTarget::StyleAndLayout => page
                .UpdateStyleAndLayoutForFrame(frame)
                .map_err(|_| FrameViewError::Lifecycle),
            // Document::UpdateStyleAndLayoutForNode: a node outside the
            // active Document flushes nothing.
            LifecycleTarget::StyleAndLayoutForNode(node) => {
                let connected = {
                    let owner = doc.document.borrow();
                    let document = owner.GetDocument();
                    document.IsActive()
                        && document
                            .FindNodeById(node)
                            .is_some_and(|index| document.IsConnectedToDocument(index))
                };
                if !connected {
                    return Ok(());
                }
                page.UpdateStyleAndLayoutForFrame(frame)
                    .map_err(|_| FrameViewError::Lifecycle)
            }
            LifecycleTarget::PrePaintClean => PreparePrePaintClean(&local),
            LifecycleTarget::StyleAndLayoutTreeForNode(node) => {
                UpdateStyleAndLayoutTreeForNode(&local, &doc, node);
                Ok(())
            }
        }
    }

    fn Apply(&self, frame: InteractionFrameId, mutation: FrameMutation<'_>) {
        AssertNoFrameViewOpen("FrameHost::Apply");
        if let Some(page) = self.tree.upgrade().and_then(|tree| tree.Page()) {
            let mutation = interaction::output::InteractionOutput::FrameMutation(mutation);
            if let Some(engine) = page.InteractionEngine() {
                if let Some(sink) = engine.Output() {
                    sink.Apply(interaction::output::OutputMutation::Frame { frame, mutation });
                }
            } else {
                // Document-only pages can still receive host scroll requests.
                page.ApplyInteractionOutput(frame, mutation);
            }
        }
    }

    fn QueryScroll(&self, frame: InteractionFrameId, query: ScrollQuery<'_>) {
        AssertNoFrameViewOpen("FrameHost::QueryScroll");
        let Ok((_, _, doc)) = self.Owners(frame) else { return };
        let _lease = super::LeaseLayoutDocument(&doc.document);
        let _heap = Self::EnterLayoutHeap();
        let _scope = FrameViewScope::Enter();
        let update = match query {
            ScrollQuery::Autoscroll(object, read) => ScrollUpdate::ReadAuto(object, read),
            ScrollQuery::User(area, read) => ScrollUpdate::ReadUser(area, read),
            ScrollQuery::Offset { node, result } => {
                let mut element = None;
                doc.Layout().borrow_mut().UpdateScroll(ScrollUpdate::ReadElement(node, &mut element));
                *result = element.map(|element| {
                    let offset = doc.Layout().borrow().Query().ScrollOffset(node).unwrap_or_default();
                    (element, gfx::Vector2dF::new(offset.x as f32, offset.y as f32))
                });
                return;
            }
            ScrollQuery::Origin { node, element, result } => ScrollUpdate::ReadOrigin(node, element, result),
        };
        doc.Layout().borrow_mut().UpdateScroll(update);
    }

    fn ScrollAnimationTimeline(&self, element: foundation::CompositorElementId) -> Option<i32> {
        let page = self.tree.upgrade()?.Page()?;
        page.widget.ScrollAnimationTimeline(element)
    }


    fn ComputeEditingStyle(
        &self,
        frame: InteractionFrameId,
        query: EditingStyleQuery<'_>,
    ) -> Result<EditingStyleAnswer, cssom::editing_style::EditingStyleError> {
        use cssom::editing_style::EditingStyleError;
        AssertNoFrameViewOpen("FrameHost::ComputeEditingStyle");
        style::editing_style::RequireEnabled()?;
        let (_, local, doc) = self.Owners(frame).map_err(|_| EditingStyleError::MissingStyle)?;
        let page = local.Page().ok_or(EditingStyleError::MissingStyle)?;
        // Document::UpdateStyleAndLayout before EditingStyle reads computed
        // values (editing_style.cc).
        page.UpdateStyleAndLayoutForFrameOrFail(frame);
        let owner = doc.document.borrow();
        let document = owner.GetDocument();
        match query {
            EditingStyleQuery::Apply(operation) => {
                style::editing_style::QueryApplyEditingStyle(document, operation)
                    .map(EditingStyleAnswer::Apply)
            }
            EditingStyleQuery::Application {
                declaration,
                originals,
            } => style::editing_style::QueryEditingStyleApplication(document, declaration, originals)
                .map(EditingStyleAnswer::Application),
            EditingStyleQuery::Replacement(operation) => {
                let mut result = None;
                doc.Style().borrow_mut().UpdateTree(style::mutation::StyleTreeUpdate::Replacement {
                    document, operation, result: &mut result,
                });
                result.expect("style engine must answer an editing request")
                    .map(EditingStyleAnswer::Replacement)
            }
            EditingStyleQuery::Style(operation) => {
                style::editing_style::QueryEditingStyle(document, operation)
                    .map(EditingStyleAnswer::Style)
            }
            // StyledMarkupSerializer's inline styles (styled_markup_serializer.cc).
            EditingStyleQuery::Serialization(operation) => {
                let mut result = None;
                doc.Style().borrow_mut().UpdateTree(style::mutation::StyleTreeUpdate::Serialization {
                    document, operation, result: &mut result,
                });
                result.expect("style engine must answer an editing request")
                    .map(EditingStyleAnswer::Serialization)
            }
        }
    }

    fn PaintDragImage(
        &self,
        frame: InteractionFrameId,
        request: DragImageRequest,
    ) -> io::Result<DragImageResult> {
        let (_, local, doc) = self
            .Owners(frame)
            .map_err(|error| io::Error::other(format!("drag image frame: {error:?}")))?;
        // LocalFrameView::PaintOutsideOfLifecycle through the frame's
        // drag-image painters.
        local.PaintDragImage(&doc, request)
    }
}

#[allow(non_snake_case)]
impl LocalFrame {
    /// LocalFrameView applies each client request before the next event.
    /// Release the layout and document leases before scheduling work or
    /// handing a scroll result back to a programmatic animator.
    pub(super) fn ApplyFrameMutation(
        &self, doc: &DocumentEngines, mutation: FrameMutation<'_>,
    ) {
        use FrameMutation as M;
        if !self.IsCurrentRuntime(doc) || doc.layout.is_none() {
            return;
        }
        let Some(page) = self.Page() else { return };
        let mut result = None;
        let mut did_scroll = None;
        let update = match mutation {
            M::Layout(mutation) => {
                let invalidation = {
                    let _lease = super::LeaseLayoutDocument(&doc.document);
                    let _heap = FrameViewHost::EnterLayoutHeap();
                    doc.UpdateFrame(mutation)
                };
                self.ApplyInvalidation(invalidation);
                return;
            }
            M::PageFocusChanged { focused_and_active, page_active } => {
                let invalidation = doc.Style().borrow_mut().UpdateFrame(
                    style::mutation::StyleFrameUpdate::PageFocusChanged { focused_and_active, page_active },
                );
                if invalidation.needs_lifecycle() {
                    self.ScheduleVisualUpdate();
                }
                return;
            }
            M::SetAutoscrollController(controller) => ScrollUpdate::SetAutoscrollController(controller),
            M::ScrollOffset(mutation) => return self.ApplyInteractionScrollOffset(doc, mutation),
            M::ScrollAnimation(mutation) => return page.widget.ApplyScrollAnimation(mutation),
            M::ScrollbarPaint(update) => return self.ApplyScrollbarPaint(doc, update),
            M::CaretVisibility { visible, applied } => {
                *applied = page.SetCaretVisibleIfActive(visible);
                return;
            }
            M::PaintArtifactCompositorUpdate => {
                let invalidation = page.ApplyPaintMutation(
                    paint::PaintMutation::SetPaintArtifactCompositorNeedsUpdate,
                );
                self.ApplyInvalidation(invalidation);
                return;
            }
            M::InvalidateSelection => {
                let mut invalidation = Default::default();
                doc.WithInteractionLayout(|layout| {
                    layout.UpdateFrame(FrameUpdate::InvalidateSelection(&mut invalidation));
                });
                doc.document.Apply(document::DocumentInput::InvalidateSelectionPseudo(
                    invalidation.selection_pseudo_elements,
                ));
                return;
            }
            M::SelectionFocus { owner, contains, changed } => {
                doc.WithInteractionLayout(|layout| {
                    layout.UpdateFrame(FrameUpdate::SelectionFocus { owner, contains, changed });
                });
                return;
            }
            M::SuppressScrollAnchoring { document, node, scope } => {
                // Only the original scroller's suppression counter survives
                // the call. A later navigation cannot redirect its release.
                *scope = doc.WithBoundDocument(document, |_| {
                    let _lease = super::LeaseLayoutDocument(&doc.document)?;
                    let _heap = FrameViewHost::EnterLayoutHeap();
                    let mut result = None;
                    doc.Layout().try_borrow_mut().ok()?.UpdateScroll(
                        ScrollUpdate::SuppressAnchor(node, &mut result),
                    );
                    result
                }).flatten();
                return;
            }
            M::Scrollbar(update) => {
                doc.WithInteractionLayout(|layout| {
                    layout.UpdateFrame(FrameUpdate::Scrollbar(update));
                });
                return;
            }
            M::FocusSnapAreas(nodes) => ScrollUpdate::FocusSnapAreas(nodes),
            M::TakeScrollbarActivities(activities) => {
                ScrollUpdate::TakeActivities(activities.insert(Vec::new()))
            }
            M::UserScroll { area, granularity, delta, source, animation, plan } => {
                ScrollUpdate::User { area, granularity, delta, source, animation, plan }
            }
            M::Snap { area, kind, direction, line_step, animation, plan } => {
                ScrollUpdate::Snap { area, kind, direction, line_step, animation, plan }
            }
            M::ScrollFinished { area, enqueue_scrollend, plan } => {
                ScrollUpdate::Finished(area, enqueue_scrollend, plan)
            }
            M::ScrollOption { container, option } => ScrollUpdate::OptionIntoView(container, option, &mut result),
            M::Autoscroll { object, point, moved } => {
                did_scroll = Some(moved);
                ScrollUpdate::Auto(object, point, &mut result)
            }
            M::ScrollIntoView { node, request } => ScrollUpdate::IntoView(node, request, &mut result),
        };
        {
            let _lease = super::LeaseLayoutDocument(&doc.document);
            let _heap = FrameViewHost::EnterLayoutHeap();
            doc.Layout().borrow_mut().UpdateScroll(update);
        }
        if let Some(moved) = did_scroll {
            *moved = result.as_ref().is_some_and(|scroll| scroll.did_scroll);
        }
        if let Some(result) = result {
            self.ApplyNativeScrollResult(doc, result);
        }
    }

    /// PaintLayerScrollableArea::UpdateScrollOffset, including the owning
    /// document's scroll event and the local root's retained-scroll queue.
    fn ApplyInteractionScrollOffset(&self, doc: &DocumentEngines, mutation: ScrollOffsetMutation) {
        let mut trace = browser_tracing::span("input", "Page.SetScrollOffset");
        trace.set("node", mutation.node_id as f64);
        let programmatic = mutation.scroll_type
            == layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic;
        trace.set("programmatic", programmatic as u8 as f64);
        trace.set("requested_y", f64::from(mutation.offset.y()));
        let mutation = ::document::ScrollMutation {
            target_node_id: mutation.node_id,
            offset: layout::values::Offset {
                x: f64::from(mutation.offset.x()),
                y: f64::from(mutation.offset.y()),
            },
            scroll_type: mutation.scroll_type,
        };
        // A ProgrammaticScrollAnimator tick may outlive its node: the source
        // animator dies with its ScrollableArea, so an offset for a removed
        // node has no area to apply to.
        if doc
            .document
            .borrow()
            .GetDocument()
            .FindNodeById(mutation.target_node_id)
            .is_none()
        {
            return;
        }
        let target = mutation.target_node_id;
        if self.IsLocalRoot() {
            self.EndAnimationPaintBatch();
        }
        let invalidation = self.ApplyScrollOffset(doc, mutation);
        if self.IsLocalRoot() {
            // The local root's lifecycle drains its retained-scroll update
            // queue; the offset change reaches its frame's owners.
            self.ApplyInvalidation(invalidation);
            return;
        }
        // The child frame repaints through its own document-wide paint
        // invalidation below; only the main frame's lifecycle drains the
        // retained-scroll update queue (PageState::ApplyPendingScrollUpdates),
        // so the child's entry ends here.
        doc.document.DropPendingScrollUpdate(target);
        if invalidation != LifecycleInvalidation::NONE {
            doc.document.borrow_mut().InvalidatePaint();
            self.ScheduleVisualUpdate();
        }
    }

    /// ScrollableArea::SetScrollbarNeedsPaintInvalidation. A composited
    /// scrollbar can update immediately, otherwise invalidate its paint.
    fn ApplyScrollbarPaint(&self, doc: &DocumentEngines, update: ScrollbarPaintInvalidation) {
        let Some(page) = self.Page() else { return };
        let composited = page.widget.LayerTree().is_some_and(|tree| tree.ApplyScrollbarPaint(
            compositor_values::input_types::ElementId::new(
                update.compositor_element_id.GetInternalValue(),
            ),
            update.painted_opacity,
            update.painted_thumb_width,
            update.needs_repaint,
        ));
        if !composited {
            InvalidateCompositedScrollbarPaint(self, update.compositor_element_id);
        }
        // ScrollableArea::SetScrollbarNeedsPaintInvalidation also marks the
        // scrollbar for PrePaint (ScrollControlWasSetNeedsPaintInvalidation ->
        // SetShouldCheckForPaintInvalidation), whose
        // InvalidatePaintOfScrollControlsIfNeeded invalidates the Scrollbar's
        // DisplayItemClient: the next Paint re-records its ScrollbarDisplayItem
        // with the new thumb values even when the composited layer already
        // took them (scrollable_area.cc, paint_layer_scrollable_area.cc).
        // Scrollbar visibility lives in the scroll property tree rather than
        // the painted layer snapshot and is admitted the same way.
        if ((composited && update.needs_repaint) || update.hidden_changed)
            && doc
                .document
                .borrow_mut()
                .InvalidatePaintForNode(update.target_node_id)
        {
            self.ScheduleVisualUpdate();
        }
        page.ScheduleFrame();
    }
}

#[allow(non_snake_case)]
impl DocumentEngines {
    fn WithInteractionLayout<T>(
        &self,
        apply: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T,
    ) -> T {
        let _lease = super::LeaseLayoutDocument(&self.document);
        let _heap = FrameViewHost::EnterLayoutHeap();
        apply(&mut *self.Layout().borrow_mut())
    }
}
