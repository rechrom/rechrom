//! ◆ HitTestingUnit (`crates/interaction/README.md`, "Units"): the cursor
//! the widget last set and EventHandler's cursor selection.
//!
//! - C2a: EventHandler::SelectCursor results, the middle-click panning
//!   cursors and forced re-hit-tests all set the cursor here; the embedder
//!   hears only changes (WebFrameWidgetImpl::SetCursor keeps the last cursor
//!   and drops repeats).
//! - C2b: cursor selection (EventHandler::SelectCursor / SelectAutoCursor,
//!   event_handler.cc:525-854) runs here over interaction_hit_testing's
//!   concrete DOM node handles. Page only routes: it picks the frame whose
//!   document holds the hit node and lends the frame's input owners and the
//!   resident Layout/Paint owners for one query.
//!
//! HitTestCache stays with its LayoutView (layout_view.h; per frame in
//! Rechrom's `LayoutViewHitTestState`), as in Blink.

use std::{cell::RefCell, rc::Rc};

/// EventHandler::SelectCursor / SelectAutoCursor over the resident owners.
pub mod cursor;
/// Call-scoped PointerEventManager geometry leaves.
pub mod pointer_hit_test;
/// LayoutView::HitTest's prepared query built from one borrowed FrameView.
pub mod frame_hit_test;

use crate::frame::Interaction;
use cursor::{
    CursorScreenInfo, PreparedResidentCursorHit, PreparedResidentCursorQuery,
    ResidentCursorError, ResidentCursorHitResult, ResidentCursorImageFailure,
    ResidentCursorScrollOwner,
};
use crate::cursor::Cursor;

/// The embedder side of WebFrameWidgetImpl::SetCursor.
pub type CursorSink = Rc<dyn Fn(Cursor)>;

/// A resident cursor query over one frame's view (LayoutView::
/// HitTestNoLifecycleUpdate's owners: the Document, the LayoutView's output
/// and fragments, the Page's PaintLayers, the path services and the frame
/// tree for child frames); `PrePaintNotReady` when the view has no
/// prepared fragments.
fn WithResidentQuery<T>(
    view: &interaction_hit_testing::frame::FrameView<'_>,
    read: impl FnOnce(PreparedResidentCursorQuery<'_>) -> Result<T, ResidentCursorError>,
) -> Result<T, ResidentCursorError> {
    let output = view.LayoutOutput().ok_or(ResidentCursorError::PrePaintNotReady)?;
    let retained = view.LayoutResult().ok_or(ResidentCursorError::PrePaintNotReady)?;
    let fragments = layout::result::PaintFragmentCursor::TryFromHandle(retained.Handle())
        .ok_or(ResidentCursorError::PrePaintNotReady)?;
    let child_frames = interaction_hit_testing::frame::FrameTreeChildFrames { tree: view.tree };
    // LayoutSVGShape::NodeAtPoint reads the SVG paint servers, clips and
    // filters of the resident tree (SVGResources::GetClient): hold the
    // resource-tree lease for every resident query (elementFromPoint,
    // block bounds), as the pointer hit test and Paint do.
    let _svg_resources = view.layout.Pointer().SVGResourceQueryScope();
    read(PreparedResidentCursorQuery {
        frame_size: view.view.physical_size,
        layout: output,
        fragments,
        paint: view.paint,
        paths: view.paths,
        lifecycle_clean: view.IsPrePaintClean(),
        child_frames: &child_frames,
        native_paths: view.native_paths.clone(),
        editing_positions: view.editing_positions.clone(),
    })
}

/// Node::GetDocument().GetFrame(): the frame of `root`'s tree whose current
/// Document holds `node` (the frame tree walked from the local root).
fn FrameOfNode(
    root: &crate::frame_host::FrameHostBinding,
    node: &dom::Node,
) -> Option<crate::InteractionFrameId> {
    let arena = node.ArenaId();
    let mut pending = vec![root.host.Root()];
    while let Some(frame) = pending.pop() {
        let holds = (*root.host)
            .ReadFrameView(frame, |view| view.dom.GetDocument().ArenaId() == arena)
            .unwrap_or(false);
        if holds {
            return Some(frame);
        }
        pending.extend(root.host.Children(frame));
    }
    None
}

/// The widget's hit test of the local root `root` (WebFrameWidgetImpl::
/// HitTestResultForRootFramePos / ComputeBlockBound -> EventHandler::
/// PerformHitTest -> LayoutView::HitTest): LayoutView::HitTest first brings
/// the frame view to PrePaintClean (UpdateAllLifecyclePhasesExceptPaint
/// (kHitTest), layout_view.cc:139-151), so a hit test never reads stale
/// FragmentData. `false` when the local root has no laid-out LayoutView,
/// where EventHandler::PerformHitTest leaves the result empty
/// (event_handler.cc:384-387).
fn LayoutViewHitTestBarrier(
    root: &crate::frame_host::FrameHostBinding,
) -> Result<bool, ResidentCursorError> {
    use interaction_hit_testing::frame::{FrameViewError, LifecycleTarget};
    match root.UpdateLifecycle(LifecycleTarget::PrePaintClean) {
        Ok(()) => Ok(true),
        Err(FrameViewError::NoLayout) => Ok(false),
        Err(_) => Err(ResidentCursorError::MissingFrameGeometry),
    }
}

#[derive(Default)]
pub(crate) struct HitTestingUnit {
    cursor: RefCell<Cursor>,
    sink: RefCell<Option<CursorSink>>,
}

impl HitTestingUnit {
    pub fn SetCursorSink(&self, sink: CursorSink) {
        *self.sink.borrow_mut() = Some(sink);
    }

    /// The cursor the widget shows now.
    pub fn CurrentCursor(&self) -> Cursor {
        self.cursor.borrow().clone()
    }

    /// Sets the cursor; the embedder hears it only when it changed.
    pub fn SetCursor(&self, cursor: Cursor) {
        if *self.cursor.borrow() == cursor {
            return;
        }
        self.ForceCursor(cursor);
    }

    /// Sets the cursor and always tells the embedder (middle-click panning
    /// re-asserts its cursor on every direction update).
    pub fn ForceCursor(&self, cursor: Cursor) {
        *self.cursor.borrow_mut() = cursor.clone();
        let sink = self.sink.borrow().clone();
        if let Some(sink) = sink {
            sink(cursor);
        }
    }

    /// EventHandler::SelectCursor's read-only hit test at `point` over the
    /// borrowed resident owners (event_handler.cc:525-535). The returned hit
    /// holds only DOM and native identities; every loan ends here.
    pub fn HitTestForCursor(
        &self,
        document: &crate::ownership::InteractionDocument,
        point: layout::values::Offset,
        query: PreparedResidentCursorQuery<'_>,
    ) -> Result<PreparedResidentCursorHit, ResidentCursorError> {
        cursor::PrepareResidentCursor(document, point, query)
    }

    /// EventHandler::SelectCursor then WebFrameWidgetImpl::SetCursor
    /// (event_handler.cc:573-854). `None` keeps the current cursor, matching
    /// Blink's resize, autoscroll and LayoutObject "do not set cursor"
    /// branches.
    pub fn SelectAndSetCursor(
        &self,
        interaction: &Interaction<'_>,
        hit: PreparedResidentCursorHit,
        scroll: &ResidentCursorScrollOwner,
        screen: CursorScreenInfo,
        image_failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> Result<Option<Cursor>, ResidentCursorError> {
        let selected =
            cursor::SelectPreparedResidentCursor(interaction, hit, scroll, screen, image_failures)?;
        if let Some(cursor) = &selected {
            self.SetCursor(cursor.clone());
        }
        Ok(selected)
    }
}

impl crate::engine::components::IHitTestingEngine for crate::engine::components::HitTestingEngine {
    fn EditingPositions(&self, frame: &crate::Interaction<'_>) -> Option<std::rc::Rc<dyn crate::embedder::editing::ResidentEditingPositionQueries>> {
        Some(frame.FrameEditing())
    }
    /// WebFrameWidgetImpl::GetScrollableContainerIdAt (widget_input_handler_
    /// manager.cc FindScrollTargetOnMainThread, the compositor's main-thread
    /// hit test): the read-only hit of the local root `root` at `point` into
    /// child frame content, then the first wheel-scrollable area of the hit
    /// node's chain in the frame whose Document holds it (ScrollManager's
    /// ScrollableAreaTraversal). The hit test takes LayoutView::HitTest's
    /// lifecycle barrier itself (`LayoutViewHitTestBarrier`); each frame is
    /// read through one view.
    fn ScrollableContainerAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
        if !LayoutViewHitTestBarrier(root)? {
            // EventHandler::PerformHitTest without a laid-out LayoutView
            // leaves the result empty: GetScrollableContainerId is
            // kInvalidElementId.
            return Ok(None);
        }
        let node = root
            .ReadView(|view| {
                // WebFrameWidgetImpl::CoreHitTestResultAt (web_frame_widget_impl.cc:3884-3889).
                // Use the same FrameView for the conversion and the hit test.
                let point = view.ViewportToFrame(point_in_viewport)
                    .ok_or(ResidentCursorError::MissingFrameGeometry)?;
                WithResidentQuery(view, |query| {
                    cursor::QueryPreparedResidentHitNode(view.document, point, query)
                })
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)??;
        let Some(node) = node else {
            return Ok(None);
        };
        let Some(frame) = FrameOfNode(root, &node) else {
            return Ok(None);
        };
        let id = node.Id();
        (*root.host)
            .ReadFrameView(frame, |view| {
                view.LayoutOutput().and_then(|output| {
                    output
                        .WheelScrollableAreaTraversal(id)
                        .next()
                        .map(|area| area.GetScrollElementId())
                })
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)
    }

    /// TreeScope::HitTestPoint / ElementsFromPoint's LayoutView::HitTest of
    /// `frame` at `point` (CSS pixels of the frame's viewport; tree_scope.cc:
    /// 246-261, 422-436): LayoutView::HitTest's PrePaintClean barrier
    /// (layout_view.cc:123-150), then the read-only, active hit of the
    /// frame's own content, list-based when `list_based`. The hit node ids
    /// in result order; the TreeScope projection is DOM's.
    fn NodesAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError> {
        frame
            .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::PrePaintClean)
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?;
        frame
            .ReadView(|view| {
                WithResidentQuery(view, |query| {
                    cursor::QueryPreparedResidentPointNodes(view.document, point, query, list_based)
                })
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?
    }

    /// Read-only visual hit after the local root has completed PrePaint.
    /// Do not dispatch input, cross a child frame or force a lifecycle update.
    fn VisualNodeAtPoint(
        &self,
        view: &interaction_hit_testing::frame::FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError> {
        WithResidentQuery(view, |query| cursor::VisualNodeAtPoint(view.document, point, query))
    }

    /// Document::caretRangeFromPoint / caretPositionFromPoint's caret
    /// position of `frame` at `point` (CSS pixels of the frame's viewport):
    /// HitTestInDocument (LayoutView::HitTest after its PrePaintClean
    /// barrier, read-only and active) and HitTestResult::GetPosition
    /// (document.cc caretRangeFromPoint, hit_test_result.cc:203-251). None
    /// when the hit has no position. The position is answered parent
    /// anchored (Position::ParentAnchoredEquivalent): its container node's id
    /// and the offset in it.
    fn CaretPositionAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError> {
        use interaction_hit_testing::core::layout::hit_test_result::HitTestPositionAnchor;
        frame
            .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::PrePaintClean)
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?;
        let result = frame
            .ReadView(|view| {
                WithResidentQuery(view, |query| {
                    cursor::HitTestPreparedResidentForCaret(view.document, point, query)
                })
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)??;
        let Some(position) = result.GetPosition().map(|position| position.Value()) else {
            return Ok(None);
        };
        let Some(node) = position.node_id else {
            return Ok(None);
        };
        Ok(frame
            .ReadView(|view| {
                let document = view.dom.GetDocument();
                let index = document.FindNodeById(node)?;
                match position.anchor {
                    HitTestPositionAnchor::OffsetInAnchor => Some((node, position.offset)),
                    HitTestPositionAnchor::AfterChildren => {
                        Some((node, document.Node(index).Children().len()))
                    }
                    HitTestPositionAnchor::BeforeAnchor | HitTestPositionAnchor::AfterAnchor => {
                        let parent = document.Node(index).Parent()?;
                        let child_index = document
                            .Node(parent)
                            .Children()
                            .iter()
                            .position(|&child| child == index)?;
                        let after =
                            usize::from(position.anchor == HitTestPositionAnchor::AfterAnchor);
                        Some((document.Node(parent).Id(), child_index + after))
                    }
                }
            })
            .ok()
            .flatten())
    }

    /// WebFrameWidgetImpl::ComputeBlockBound (web_frame_widget_impl.cc:616-
    /// 651) at `point` of the local root `root`, read through its view.
    fn BlockBoundsAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError> {
        if !LayoutViewHitTestBarrier(root)? {
            // No hit node: ComputeBlockBound returns gfx::Rect()
            // (web_frame_widget_impl.cc:630-632).
            return Ok(gfx::Rect::default());
        }
        root.ReadView(|view| {
            WithResidentQuery(view, |query| {
                cursor::QueryPreparedResidentBlockBounds(view.document, point, query)
            })
        })
        .map_err(|_| ResidentCursorError::MissingFrameGeometry)?
    }
    fn FrameScrollContainer(&self,binding:&crate::frame_host::FrameHostBinding,point:layout::values::Offset)
      -> Result<Option<foundation::CompositorElementId>,crate::output::InteractionError> {
        use interaction_hit_testing::frame::{FrameTreeChildFrames,LifecycleTarget};
        use crate::output::InteractionError;
        use crate::hit_testing_unit::cursor::{
            PreparedResidentCursorQuery, QueryPreparedResidentScrollContainer,
        };
        binding
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(|_| InteractionError::LifecycleNotReady)?;
        let result = binding
            .ReadView(|view| {
                let output = view.LayoutOutput()?;
                let retained = view.LayoutResult()?;
                let fragments =
                    layout::result::PaintFragmentCursor::TryFromHandle(retained.Handle())?;
                let child_frames = FrameTreeChildFrames { tree: view.tree };
                let query = PreparedResidentCursorQuery {
                    frame_size: view.view.physical_size,
                    layout: output,
                    fragments,
                    paint: view.paint,
                    paths: view.paths,
                    lifecycle_clean: view.IsPrePaintClean(),
                    child_frames: &child_frames,
                    native_paths: view.native_paths.clone(),
                    editing_positions: view.editing_positions.clone(),
                };
                Some(QueryPreparedResidentScrollContainer(view.document, point, query))
            })
            .map_err(|_| InteractionError::DetachedFrame)?;
        match result {
            Some(Ok(container)) => Ok(container),
            Some(Err(error)) => Err(InteractionError::SourceInput(format!(
                "scroll container hit test: {error:?}"
            ))),
            None => Err(InteractionError::LifecycleNotReady),
        }
    }
}

impl HitTestingUnit {
    /// EventHandler::UpdateCursor's selection for the hit EventHandler already
    /// made (MouseEventManager's hover result): the same result, no second hit
    /// test. The frame's own ScrollManager answers the resize/autoscroll
    /// branches.
    pub fn SelectAndSetCursorForHitTestResult(
        &self,
        interaction: &Interaction<'_>,
        location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        result: &ResidentCursorHitResult,
        screen: CursorScreenInfo,
        image_failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> Result<Option<Cursor>, ResidentCursorError> {
        let selected = cursor::SelectEventHandlerCursor(
            interaction,
            location,
            result,
            screen,
            image_failures,
        )?;
        if let Some(cursor) = &selected {
            self.SetCursor(cursor.clone());
        }
        Ok(selected)
    }
}
