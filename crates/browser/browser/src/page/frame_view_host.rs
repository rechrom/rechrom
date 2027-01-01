//! The frame tree's `FrameHost` for Interaction
//! (`interaction::embedder::frame`): the FrameTree, the one lifecycle door,
//! the borrowed per-query `FrameView` (LocalFrameView + Document + LayoutView
//! + the Page's PaintLayers + StyleEngine, built under the Document lease),
//! Layout's mutation door, ScrollableArea::SetScrollOffset, scroll-result
//! routing, scrollbar paint invalidation, the editing-style computation and
//! drag-image paint. Assembly only: every computation over a view runs in
//! Interaction; this file resolves the frame's owners, borrows them and
//! routes the doors to the Page lifecycle.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;
use interaction::embedder::frame::{
    AssertNoFrameViewOpen, DragImageRequest, DragImageResult, EditingStyleAnswer,
    EditingStyleQuery, FrameHost, FrameRef, FrameView, FrameViewError, FrameViewProof,
    FrameViewScope, FrameViewState, InteractionFrameId, LifecycleTarget, PageViewState,
    PaintedDragImage, ScrollOffsetMutation, ScrollbarPaintInvalidation, WidgetScreenGeometry,
};

/// The FrameHost of one Page's frame tree, shared by every frame's
/// Interaction (bound as `InteractionBinding::FrameHost` with the frame's
/// identity). Holds the tree weakly: the tree owns the frames whose
/// Interactions hold this host.
pub(crate) struct FrameViewHost {
    tree: Weak<FrameTree>,
}

#[allow(non_snake_case)]
impl FrameViewHost {
    pub(crate) fn For(tree: &Rc<FrameTree>) -> Rc<Self> {
        Rc::new(Self {
            tree: Rc::downgrade(tree),
        })
    }

    /// `InteractionBinding::FrameHost` for `frame`.
    pub(crate) fn Binding(frame: &Rc<LocalFrame>) -> Option<interaction::mutation::FrameHostBinding> {
        let tree = frame.Tree()?;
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
    ) -> Result<(Rc<FrameTree>, Rc<LocalFrame>, Rc<FrameDocument>), FrameViewError> {
        let tree = self.tree.upgrade().ok_or(FrameViewError::Detached)?;
        let local = tree.FrameOrMain(frame).ok_or(FrameViewError::Detached)?;
        let doc = local.CurrentDocument().ok_or(FrameViewError::Detached)?;
        if !local.IsCurrentRuntime(&doc) || local.Page().is_none() {
            return Err(FrameViewError::Detached);
        }
        if doc.engines.layout.is_none() { return Err(FrameViewError::NoLayout); }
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
    let frames = page.FrameTree();
    // The child frames' scrollbars first, then the local root's own.
    let local_root = frames.main_frame.CurrentDocument();
    let requested_main_frame = frames.InvalidateCompositorScrollbarElement(element)
        || local_root.is_some_and(|main| {
        let target = {
            let _document_lease = super::LeaseLayoutDocument(&main.engines.document);
            let target = main.Layout().borrow().Query().CompositorScrollbarOwner(element);
            target
        };
        let invalidated =
            target.is_some_and(|target| main.engines.document.borrow_mut().InvalidatePaintForNode(target));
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
        visual_viewport_origin_y: page.widget.ViewportInsets().get().top as f32,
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
        .FrameTree()
        .main_frame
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
    let _ = state.UpdateStyleAndLayoutForFrame(state.FrameTree().root);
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
pub(super) fn UpdateStyleAndLayoutTreeForNode(frame: &LocalFrame, doc: &FrameDocument, node: u64) {
    // A child frame's lifecycle runs inside its local root's
    // (LocalFrameView::UpdateLifecyclePhases walks every local frame).
    if !frame.IsLocalRoot() {
        let document = doc.engines.document.borrow();
        assert!(
            document.GetDocument().Lifecycle().GetState()
                >= dom::document_lifecycle::LifecycleState::PrePaintClean,
            "child cursor admitted only after its own lifecycle preparation"
        );
        return;
    }
    let state = frame.Page().expect("live selection document");
    let scope = {
        let mut owner = doc.engines.document.borrow_mut();
        let document = owner.GetDocumentMut();
        let Some(index) = document
            .FindNodeById(node)
            .filter(|&index| document.IsActive() && document.IsConnectedToDocument(index))
        else {
            return;
        };
        document.BeginNodeDisplayLockForcedScope(
            Some(index),
            dom::persistent_document::DisplayLockForcedPhase::StyleAndLayoutTree,
            false,
            false,
            true,
            false,
        )
    };
    // Document::UpdateStyleAndLayoutTree for the selection's frame.
    state.UpdateStyleAndLayoutTree(frame.state.Identity());
    dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.engines.document.Handle());
    doc.engines.document
        .borrow_mut()
        .GetDocumentMut()
        .EndDisplayLockForcedUpdate(scope);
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
    // --- The Page's FrameTree. ---
    fn Root(&self) -> InteractionFrameId {
        self.tree.upgrade().map_or(0, |tree| tree.root)
    }
    fn Parent(&self, frame: InteractionFrameId) -> Option<InteractionFrameId> {
        let tree = self.tree.upgrade()?;
        let parent = tree.FrameOrMain(frame)?.Parent()?;
        Some(parent.state.Identity())
    }
    fn Children(&self, frame: InteractionFrameId) -> Vec<InteractionFrameId> {
        self.tree.upgrade().map_or_else(Vec::new, |tree| {
            tree.Children(frame)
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
            let dom = doc.engines.document.Cell().try_borrow().ok()?;
            node.Index(dom.GetDocument())?;
            Some(frame.state.Identity())
        };
        owner(&tree.main_frame).or_else(|| tree.frames.borrow().values().find_map(owner))
    }
    fn OwnerElement(&self, frame: InteractionFrameId) -> Option<dom::Node> {
        self.tree.upgrade()?.Frame(frame)?.state.Owner()
    }
    fn ContentFrame(&self, parent: InteractionFrameId, owner: &dom::Node) -> FrameRef {
        let Some(tree) = self.tree.upgrade() else {
            return FrameRef::None;
        };
        tree.Children(parent)
            .iter()
            .find(|child| child.state.Owner() == Some(*owner))
            .map_or(FrameRef::None, |child| FrameRef::Local(child.state.Identity()))
    }
    fn Generation(&self, frame: InteractionFrameId) -> Option<u64> {
        let tree = self.tree.upgrade()?;
        let frame = tree.FrameOrMain(frame)?;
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
            doc.view.size.get()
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
        let lease = super::LeaseLayoutDocument(&doc.engines.document).ok_or(FrameViewError::Busy)?;
        let _heap = Self::EnterLayoutHeap();
        let dom_ref = doc.engines.document.Cell().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let layout = doc.Layout().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let paint = page.PaintEngine().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let style = doc.Style().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let document = doc.engines.document.Handle();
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
            .FrameTree()
            .FramesInTreeOrder()
            .into_iter()
            .filter_map(|frame| frame.CurrentDocument())
            .map(|frame_doc| {
                frame_doc
                    .Layout()
                    .try_borrow()
                    .map_or(0, |layout| layout.Pointer().CursorStyleGeneration())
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
            did_first_layout: doc.view.DidFirstLayout(),
            lifecycle_updates_active: doc.view.LifecycleUpdatesActive(),
            should_throttle_rendering: doc.view.should_throttle.get(),
            size: doc.view.size.get(),
            generation: local.generation.get(),
            local_root: tree.root,
            prepared_revision: doc.view.revision.get(),
            device_pixel_ratio,
            layout_zoom_factor,
            physical_size,
            needs_occlusion_tracking: doc.view.needs_occlusion_tracking.get(),
            rect_in_parent_stable_since: doc.view.rect_in_parent_stable_since.get(),
            rect_in_parent_stable_since_for_iov2: doc
                .view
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
            layout: &*layout,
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

    /// The frame Document's LayoutEngine under the Document's lease, without
    /// the Page and paint state WithFrame assembles (Element::GetLayoutObject
    /// reads of sequential focus navigation, once per candidate element).
    fn WithLayout(
        &self,
        frame: InteractionFrameId,
        read: &mut dyn FnMut(&std::rc::Rc<std::cell::RefCell<dom::DOM>>, &dyn layout::lifecycle::ILayoutEngine),
    ) -> Result<(), FrameViewError> {
        let (_, _, doc) = self.Owners(frame)?;
        // LayoutObject::GetNode reads the live node for the call.
        let _lease = super::LeaseLayoutDocument(&doc.engines.document).ok_or(FrameViewError::Busy)?;
        let _heap = Self::EnterLayoutHeap();
        let layout = doc.Layout().try_borrow().map_err(|_| FrameViewError::Busy)?;
        let document = doc.engines.document.Handle();
        // A read only: no owner door may be entered inside it.
        let _scope = FrameViewScope::Enter();
        read(&document, &*layout);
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
                    let owner = doc.engines.document.borrow();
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

    fn ApplyLayout(
        &self,
        frame: InteractionFrameId,
        mutation: layout::mutation::LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        AssertNoFrameViewOpen("FrameHost::ApplyLayout");
        let Ok((_, local, doc)) = self.Owners(frame) else {
            return foundation::LifecycleInvalidation::NONE;
        };
        let invalidation = {
            let owner = doc.engines.document.borrow();
            let invalidation = doc.Layout().borrow_mut().Apply(owner.GetDocument(), mutation);
            invalidation
        };
        // The owner already marked its dirty state; the frame only schedules
        // (LocalFrameView::ScheduleAnimation for the frame's view, through
        // its local root for a child view).
        local.ApplyInvalidation(invalidation);
        invalidation
    }

    /// The frame's LayoutEngine lent mutably under its Document's lease
    /// (R7b-2: selection scroll and commit, focus snap areas and scroll into
    /// view, select option scroll, scroll-anchor scope).
    fn WithLayoutMut(
        &self,
        frame: InteractionFrameId,
        write: &mut dyn FnMut(&mut dyn layout::lifecycle::ILayoutEngine),
    ) -> bool {
        AssertNoFrameViewOpen("FrameHost::WithLayoutMut");
        let Ok((_, _, doc)) = self.Owners(frame) else {
            return false;
        };
        // LayoutObject::GetNode reads the live node for the call, when the
        // Document is not borrowed mutably up the stack.
        let _document_lease = super::LeaseLayoutDocument(&doc.engines.document);
        let _heap = Self::EnterLayoutHeap();
        let mut layout = doc.Layout().borrow_mut();
        write(&mut *layout);
        true
    }

    /// StyleEngine::Apply for the frame's Document (R7b-2: the page focus
    /// state FrameSelection publishes); the frame schedules its update.
    fn ApplyStyle(
        &self,
        frame: InteractionFrameId,
        mutation: style::mutation::StyleMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        AssertNoFrameViewOpen("FrameHost::ApplyStyle");
        let Ok((_, local, doc)) = self.Owners(frame) else {
            return foundation::LifecycleInvalidation::NONE;
        };
        let invalidation = doc
            .Style()
            .borrow_mut()
            .Apply(&mut doc.engines.document.borrow_mut(), mutation);
        if invalidation.needs_lifecycle() {
            local.ScheduleVisualUpdate();
        }
        invalidation
    }

    /// ScrollableArea::SetScrollOffset with PaintLayerScrollableArea::
    /// UpdateScrollOffset's scroll event (the event is enqueued on the
    /// frame's own Document, as UpdateScrollOffset calls
    /// Document::EnqueueScrollEventForNode on its LayoutBox's Document): the
    /// local root's offset goes through the Page's retained-scroll queue, a
    /// child frame repaints and schedules its own view.
    fn SetScrollOffset(&self, frame: InteractionFrameId, mutation: ScrollOffsetMutation) {
        AssertNoFrameViewOpen("FrameHost::SetScrollOffset");
        let Ok((_, local, doc)) = self.Owners(frame) else {
            return;
        };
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
        if doc.engines
            .document
            .borrow()
            .GetDocument()
            .FindNodeById(mutation.target_node_id)
            .is_none()
        {
            return;
        }
        let target = mutation.target_node_id;
        if local.IsLocalRoot() {
            local.EndAnimationPaintBatch();
        }
        let invalidation = doc.SetScrollOffset(mutation);
        if local.IsLocalRoot() {
            // The local root's lifecycle drains its retained-scroll update
            // queue; the offset change reaches its frame's owners.
            local.ApplyInvalidation(invalidation);
            return;
        }
        // The child frame repaints through its own document-wide paint
        // invalidation below; only the main frame's lifecycle drains the
        // retained-scroll update queue (PageState::ApplyPendingScrollUpdates),
        // so the child's entry ends here.
        doc.engines.document.DropPendingScrollUpdate(target);
        if invalidation != LifecycleInvalidation::NONE {
            doc.engines.document.borrow_mut().InvalidatePaint();
            local.ScheduleVisualUpdate();
        }
    }

    fn ScrollAnimationTimeline(&self, element: foundation::CompositorElementId) -> Option<i32> {
        let page = self.tree.upgrade()?.Page()?;
        page.widget.ScrollAnimationTimeline(element)
    }

    fn ApplyScrollAnimation(
        &self,
        mutation: scroll_animation::compositor_mutation::ScrollAnimationMutation,
    ) {
        // The widget owns the animation even when its originating subframe
        // is being detached and no longer has a layout view.
        if let Some(page) = self.tree.upgrade().and_then(|tree| tree.Page()) {
            page.widget.ApplyScrollAnimation(mutation);
        }
    }

    /// Layout's ScrollRectToVisible / autoscroll result routed to the
    /// frame's owners (LocalFrame::ApplyNativeScrollResult): each moved
    /// scroller's scroll event is enqueued on the frame's own Document, its
    /// smooth requests go to the frame view's ProgrammaticScrollAnimators
    /// and a scroll repaints the frame.
    fn DidScroll(&self, frame: InteractionFrameId, result: layout::values::NativeScrollResult) {
        AssertNoFrameViewOpen("FrameHost::DidScroll");
        let Ok((_, local, doc)) = self.Owners(frame) else {
            return;
        };
        local.ApplyNativeScrollResult(&doc, result);
    }

    /// FrameCaret::SetVisibleIfActive (frame_caret.cc:254-279) for `frame`'s
    /// caret: the composited caret opacity is updated directly; `false` when
    /// the caller must repaint the caret instead.
    fn SetCaretVisibleIfActive(&self, frame: InteractionFrameId, visible: bool) -> bool {
        let Ok((_, local, _)) = self.Owners(frame) else {
            return false;
        };
        let Some(page) = local.Page() else {
            return false;
        };
        page.SetCaretVisibleIfActive(visible)
    }

    /// LocalFrameView::SetPaintArtifactCompositorNeedsUpdate
    /// (local_frame_view.cc:4839-4843): the local root's Paint engine
    /// versions its next artifact for a full PaintArtifactCompositor update.
    fn SetPaintArtifactCompositorNeedsUpdate(&self, frame: InteractionFrameId) {
        let Ok((_, local, _)) = self.Owners(frame) else {
            return;
        };
        let Some(page) = local.Page() else {
            return;
        };
        let invalidation =
            page.ApplyPaintMutation(paint::PaintMutation::SetPaintArtifactCompositorNeedsUpdate);
        local.ApplyInvalidation(invalidation);
    }

    /// ScrollableArea::SetScrollbarNeedsPaintInvalidation for a scrollbar of
    /// `frame` (scrollable_area.cc): the composited scrollbar layer takes
    /// the values in this task; without one, Blink's targeted scrollbar
    /// paint invalidation runs in the owning frame.
    fn SetScrollbarNeedsPaintInvalidation(
        &self,
        frame: InteractionFrameId,
        update: ScrollbarPaintInvalidation,
    ) {
        let Ok((_, local, doc)) = self.Owners(frame) else {
            return;
        };
        let Some(page) = local.Page() else {
            return;
        };
        let composited = page.widget.LayerTree().is_some_and(|tree| tree.ApplyScrollbarPaint(
            compositor_values::input_types::ElementId::new(
                update.compositor_element_id.GetInternalValue(),
            ),
            update.painted_opacity,
            update.painted_thumb_width,
            update.needs_repaint,
        ));
        if !composited {
            InvalidateCompositedScrollbarPaint(&local, update.compositor_element_id);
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
            && doc.engines
                .document
                .borrow_mut()
                .InvalidatePaintForNode(update.target_node_id)
        {
            local.ScheduleVisualUpdate();
        }
        page.ScheduleFrame();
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
        let owner = doc.engines.document.borrow();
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
                let mut style = doc.Style().borrow_mut();
                let result = style.ReplacementStyle(document, operation)
                .map(EditingStyleAnswer::Replacement);
                result
            }
            EditingStyleQuery::Style(operation) => {
                style::editing_style::QueryEditingStyle(document, operation)
                    .map(EditingStyleAnswer::Style)
            }
            // StyledMarkupSerializer's inline styles (styled_markup_serializer.cc).
            EditingStyleQuery::Serialization(operation) => {
                let mut style = doc.Style().borrow_mut();
                let result = style.SerializationStyle(document, operation)
                .map(EditingStyleAnswer::Serialization);
                result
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
