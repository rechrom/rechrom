//! EventHandler cursor selection (event_handler.cc:525-854) over concrete
//! hit-test results. The hit nodes are interaction_hit_testing's DOM node
//! handles; this file only projects them into EventHandler's cursor policy
//! (core/input/event_handler_cursor.rs, whose own port model goes with the
//! EventHandler rewrite, C8b). HitTestingUnit runs the queries below.
//! Native window cursor creation stays with the host.

pub use interaction_hit_testing::core::dom::node::{
    ResidentCursorCapability, ResidentCursorImageFailure,
};
pub use interaction_hit_testing::resident::child_frame_query::{
    PreparedLocalChildFrameQueries,
};
pub use interaction_hit_testing::resident::dom_nodes::ResidentDOMNodes;

/// A resident query requires the translated source owners. A missing owner is
/// reported explicitly and never falls through to compatibility hit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentCursorError {
    PrePaintNotReady,
    MissingSourceLayer,
    MissingSourceCursor,
    LayerIdentityMismatch,
    HitTest(interaction_hit_testing::resident::query_services::ResidentQueryError),
    MissingScrollOwner,
    MissingFrameGeometry,
    MissingHostCursorMetrics,
    Unsupported(ResidentCursorCapability),
}

pub type ResidentCursorHitResult =
    interaction_hit_testing::core::layout::hit_test_result::HitTestResult<'static, ()>;

struct ResidentCursorLocation(foundation::PhysicalOffset);
impl ResidentCursorLocation {
    // HitTestLocation::Point().
    fn Point(&self) -> crate::core::input::event_handler_cursor::PointF {
        crate::core::input::event_handler_cursor::PointF {
            x: self.0.left.ToFloat(),
            y: self.0.top.ToFloat(),
        }
    }
}

use crate::core::input::event_handler_cursor as source_cursor;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
// The hit result, node and LayoutObject owners SelectCursor reads
// (core/input/event_handler_cursor_owners.rs).
use crate::core::input::event_handler_cursor::CursorHitTestResult;
use interaction_hit_testing::core::dom::node::NodeContext;
use layout::result::LayoutOutput;
use layout::result::PaintFragmentCursor;
use std::rc::Rc;

/// The diagnostics of the query whose nodes a cursor reads.
pub(super) type CursorGap = crate::core::input::event_handler_cursor_owners::CursorGap;

/// ChromeClient::GetScreenInfo/GetScreenInfos values and the preferred color
/// scheme cursor selection reads (event_handler.cc:668-687;
/// render_widget_host_view_base.cc:526-530,948): Page facts every frame's
/// view lends (`PageViewState::cursor_screen_info`), defined in the output
/// leaf.
pub use interaction_output::core::input::cursor_values::{
    CursorScreenInfo, ResidentCursorHostMetrics,
};

/// SelectCursor reads the concrete ScrollManager and its actual
/// resize-area and frame AutoscrollController owners. Borrow that manager
/// directly; no compatibility boolean or replacement scroll state is accepted.
pub type ResidentCursorScrollOwner = interaction_scrolling::core::input::scroll_manager::ScrollManager;

/// Hit traversal borrows canonical resident owners. Lifecycle must be clean
/// before traversal; the returned hit drops every loan before cursor policy.
pub struct PreparedResidentCursorQuery<'a> {
    pub frame_size: foundation::PhysicalSize,
    pub layout: LayoutOutput<'a>,
    pub fragments: PaintFragmentCursor<'a>,
    pub paint: paint::queries::PaintQuery<'a>,
    pub paths: &'a dyn paint_shape::path_hit_test::PaintPathHitTestFactory,
    pub lifecycle_clean: bool,
    pub child_frames: &'a dyn PreparedLocalChildFrameQueries,
    pub native_paths: std::sync::Arc<dyn foundation::native_path::NativePathFactory>,
    pub editing_positions:
        Rc<dyn interaction_editing::core::editing::editing_position_context::resident_editing_positions::ResidentEditingPositionQueries>,
}

/// The root frame of a resident query has no VisualViewport area, matching
/// the PageScrollFrameState its ScrollManager uses.
struct RootFrameViewport;
impl interaction_hit_testing::resident::query_services::ResidentQueryViewport
    for RootFrameViewport
{
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
}

fn CSSPoint(
    fragments: PaintFragmentCursor<'_>,
    point: layout::values::Offset,
) -> foundation::PhysicalOffset {
    let zoom = fragments
        .DocumentResources()
        .map_or(1.0, |resources| resources.layout_zoom_factor)
        .max(f64::MIN_POSITIVE);
    foundation::PhysicalOffset::new(
        foundation::LayoutUnit::FromDoubleRound(point.x * zoom),
        foundation::LayoutUnit::FromDoubleRound(point.y * zoom),
    )
}

/// LayoutView::HitTest from the root PaintLayer of a prepared resident
/// query (paint_layer.cc:1039-1094), with EventHandler's read-only request
/// (event_handler.cc:525-535).
fn HitTestPreparedResident(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: &PreparedResidentCursorQuery<'_>,
    extra_flags: u32,
) -> Result<(ResidentCursorHitResult, CursorGap), ResidentCursorError> {
    use interaction_hit_testing::core::layout::hit_test_request::RequestType;
    HitTestPreparedResidentWithRequest(
        document,
        point,
        query,
        RequestType::kReadOnly as u32 | RequestType::kAllowChildFrameContent as u32 | extra_flags,
    )
}

/// LayoutView::HitTest (layout_view.cc:123-174) from the root PaintLayer
/// of a prepared resident query with the caller's whole HitTestRequest:
/// `request_bits` are its RequestType flags.
fn HitTestPreparedResidentWithRequest(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: &PreparedResidentCursorQuery<'_>,
    request_bits: u32,
) -> Result<(ResidentCursorHitResult, CursorGap), ResidentCursorError> {
    let location = HitTestLocation::FromPhysicalOffset(CSSPoint(query.fragments, point));
    HitTestPreparedResidentAtLocation(document, location, query, request_bits)
}

fn HitTestPreparedResidentAtLocation(
    document: &crate::ownership::InteractionDocument,
    location: HitTestLocation,
    query: &PreparedResidentCursorQuery<'_>,
    request_bits: u32,
) -> Result<(ResidentCursorHitResult, CursorGap), ResidentCursorError> {
    use foundation::{PhysicalOffset, PhysicalRect};
    use interaction_hit_testing::core::{
        layout::hit_test_result::{HitTestResult, HitTestResultRequest},
        paint::paint_layer_hit_test,
    };
    if !query.lifecycle_clean {
        return Err(ResidentCursorError::PrePaintNotReady);
    }
    let nodes = ResidentDOMNodes::new(
        document.clone(),
        query.child_frames,
        query.editing_positions.clone(),
        query.native_paths.clone(),
    );
    // Borrow and prepare the canonical source stacking owner once. All layer
    // descendants must come from this same retained Paint domain.
    let order = query
        .paint
        .ResidentLayerOrder(
            query.fragments,
            paint::queries::ResidentLayerSelection {
                negative_z: true,
                normal_flow: true,
                positive_z: true,
            },
            true,
        )
        .ok_or(ResidentCursorError::PrePaintNotReady)?;
    drop(order);
    let paint_root = query
        .paint
        .ResidentHitTest(query.fragments)
        .ok_or(ResidentCursorError::PrePaintNotReady)?;
    let services = interaction_hit_testing::resident::query_services::ResidentQueryServices::new(
        query.paint,
        query.fragments,
        &nodes,
        &RootFrameViewport,
        query.paths,
    );
    let layer = interaction_hit_testing::resident::ResidentLayer::new(
        query.paint,
        query.fragments,
        query.fragments,
        &services,
    )
    .ok_or(ResidentCursorError::PrePaintNotReady)?;
    if layer.resident.Identity() != paint_root.Identity() {
        return Err(ResidentCursorError::LayerIdentityMismatch);
    }
    // Source: event_handler.cc:525-535 (read-only cursor query),
    // paint_layer.cc:1039-1094, event_handler.cc:573-854 (selection).
    let request = HitTestResultRequest::<()>::new(request_bits, None);
    let mut result = HitTestResult::new(&request, &location);
    let area = PhysicalRect::new(PhysicalOffset::default(), query.frame_size);
    paint_layer_hit_test::HitTest(&layer, &location, &mut result, &area);
    // LayoutView::HitTestNoLifecycleUpdate's scrollbar step (layout_view.cc:
    // 160-231): a hit on a scrollbar names its owner box's node, the same
    // step the pointer path applies (layout_view::SetScrollbarOwnerAsInnerNode).
    if let Some(scrollbar) = result.GetScrollbar().cloned() {
        interaction_hit_testing::core::layout::layout_view::SetScrollbarOwnerAsInnerNode(
            &mut result,
            services.ScrollbarNode(&scrollbar),
        );
    }
    if let Some(error) = services.QueryError() {
        return Err(ResidentCursorError::HitTest(error));
    }
    nodes.CheckQuery().map_err(ResidentCursorError::Unsupported)?;
    Ok((result, nodes.Diagnostics().clone()))
}

/// Owned hit facts retain only canonical DOM/native identities and source local
/// hit coordinates. No LayoutOutput, Paint borrow or fragment directory survives.
pub struct PreparedResidentCursorHit {
    result: CursorHitTestResult,
    location: ResidentCursorLocation,
    gap: CursorGap,
    editing: Rc<dyn interaction_editing::core::editing::editing_position_context::resident_editing_positions::ResidentEditingPositionQueries>,
}
/// EventHandler::SelectCursor's hit test for a cursor update at `point`.
pub fn PrepareResidentCursor(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<PreparedResidentCursorHit, ResidentCursorError> {
    let (result, _) = HitTestPreparedResident(document, point, &query, 0)?;
    let (result, gap) = CursorHitTestResult::ForResult(&result, None);
    Ok(PreparedResidentCursorHit {
        result,
        location: ResidentCursorLocation(CSSPoint(query.fragments, point)),
        gap,
        editing: query.editing_positions.clone(),
    })
}
/// Source event_handler.cc:573-854 runs after the hit-test loans are released.
/// The frame's editing owner borrows resident frame geometry per query.
pub fn SelectPreparedResidentCursor(
    interaction: &crate::frame::Interaction<'_>,
    hit: PreparedResidentCursorHit,
    scroll: &ResidentCursorScrollOwner,
    screen: CursorScreenInfo,
    image_failures: &mut Vec<ResidentCursorImageFailure>,
) -> Result<Option<crate::cursor::Cursor>, ResidentCursorError> {
    let frame = source_cursor::CursorPolicyFrame {
        queries: hit.editing.as_ref(),
        device_scale_factor: screen.host_metrics.device_scale_factor,
        system_cursor_size_dip: screen.host_metrics.system_cursor_size_dip,
        preferred_color_scheme: screen.preferred_color_scheme,
    };
    let owners = interaction.SourceInputOwners();
    let selected = owners
        .CursorPolicy(&frame, scroll, owners.event_handler.as_ref())
        .SelectCursor(hit.location.Point(), &hit.result);
    image_failures.extend(hit.gap.TakeImageFailures());
    hit.gap
        .Check()
        .map(|()| selected)
        .map_err(ResidentCursorError::Unsupported)
}

/// EventHandler already owns the canonical hit. Project that same result into
/// its existing cursor policy without hit testing again or borrowing Layout.
/// The frame's own ScrollManager answers the resize/autoscroll branches.
pub fn SelectEventHandlerCursor(
    interaction: &crate::frame::Interaction<'_>,
    location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
    result: &ResidentCursorHitResult,
    screen: CursorScreenInfo,
    image_failures: &mut Vec<ResidentCursorImageFailure>,
) -> Result<Option<crate::cursor::Cursor>, ResidentCursorError> {
    let hit = PrepareEventHandlerCursor(location, result)?;
    let scroll = interaction
        .units
        .scrolling
        .native_scroll
        .borrow()
        .clone()
        .ok_or(ResidentCursorError::MissingScrollOwner)?;
    SelectPreparedResidentCursor(
        interaction,
        hit,
        &scroll.ScrollManager(),
        screen,
        image_failures,
    )
}
fn PrepareEventHandlerCursor(
    location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
    result: &ResidentCursorHitResult,
) -> Result<PreparedResidentCursorHit, ResidentCursorError> {
    let inner = result
        .InnerPossiblyPseudoHit()
        .ok_or(ResidentCursorError::Unsupported(
            ResidentCursorCapability::DetachedNode,
        ))?;
    let editing = inner
        .Context()
        .editing
        .clone()
        .ok_or(ResidentCursorError::Unsupported(
            ResidentCursorCapability::EditingPositionOwner,
        ))?;
    // A fresh diagnostics scope: this cursor query reports only its own gaps.
    let context = NodeContext::new(
        inner.Context().document.clone(),
        Some(editing.clone()),
        inner.Context().native_paths.clone(),
    );
    let (result, gap) = CursorHitTestResult::ForResult(result, Some(&context));
    Ok(PreparedResidentCursorHit {
        result,
        location: ResidentCursorLocation(*location.Point()),
        gap,
        editing,
    })
}

/// WebFrameWidgetImpl::GetScrollableContainerIdAt uses the same read-only
/// PaintLayer hit result as other widget point queries, then the source live
/// ScrollableAreaTraversal. No alternate fragment walk or scroll tree exists.
pub fn QueryPreparedResidentScrollContainer(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
    let (result, _) = HitTestPreparedResident(document, point, &query, 0)?;
    let target = result.InnerNode().map(|node| node.Id());
    let selected = target.and_then(|id| {
        query
            .layout
            .WheelScrollableAreaTraversal(id)
            .next()
            .map(|area| area.GetScrollElementId())
    });
    if std::env::var_os("RECHROM_DIAG_INPUT_HIT_TEST").is_some() {
        eprintln!(
            "interaction-scroll-query point=({}, {}) target={target:?} selected={selected:?}",
            point.x, point.y,
        );
    }
    Ok(selected)
}

/// WebFrameWidgetImpl::GetScrollableContainerIdAt's read-only hit
/// (web_frame_widget_impl.cc, HitTestResultAtLocation into child frame
/// content): the hit node under `point`, whichever local frame's Document
/// holds it.
pub(super) fn QueryPreparedResidentHitNode(
    document: &crate::ownership::InteractionDocument,
    point_in_frame: gfx::PointF,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<Option<dom::Node>, ResidentCursorError> {
    use interaction_hit_testing::core::layout::hit_test_request::RequestType;
    let (result, _) = HitTestPreparedResidentAtLocation(
        document,
        HitTestLocation::FromPointF(point_in_frame),
        &query,
        RequestType::kReadOnly as u32 | RequestType::kAllowChildFrameContent as u32,
    )?;
    Ok(result.InnerNode().cloned())
}

/// LayoutView::HitTestNoLifecycleUpdate for a visual query. Stay in the
/// local document and include painted content with pointer-events:none.
pub(super) fn VisualNodeAtPoint(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<Option<u64>, ResidentCursorError> {
    use interaction_hit_testing::core::layout::hit_test_request::RequestType;
    let flags = RequestType::kReadOnly as u32 | RequestType::kIgnorePointerEventsNone as u32;
    let (result, _) = HitTestPreparedResidentWithRequest(document, point, &query, flags)?;
    Ok(result.InnerNode().map(|node| node.Id()))
}

/// TreeScope's LayoutView::HitTest (tree_scope.cc:246-261, 268-271,
/// 422-436): the frame's own content only (no kAllowChildFrameContent),
/// with HitTestRequest::kReadOnly | kActive, plus kListBased |
/// kPenetratingList for ElementsFromPoint. The hit nodes' ids: the
/// InnerNode, or the list-based result in its order.
pub fn QueryPreparedResidentPointNodes(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: PreparedResidentCursorQuery<'_>,
    list_based: bool,
) -> Result<Vec<u64>, ResidentCursorError> {
    use interaction_hit_testing::core::layout::hit_test_request::RequestType;
    let mut request = RequestType::kReadOnly as u32 | RequestType::kActive as u32;
    if list_based {
        request |= RequestType::kListBased as u32 | RequestType::kPenetratingList as u32;
    }
    let (result, _) = HitTestPreparedResidentWithRequest(document, point, &query, request)?;
    let ids: Vec<u64> = if list_based {
        let list = result.ListBasedTestResult();
        let ids: Vec<u64> = list.iter().map(|node| node.Id()).collect();
        ids
    } else {
        result.InnerNode().map(|node| node.Id()).into_iter().collect()
    };
    Ok(ids)
}

/// Document::caretRangeFromPoint's HitTestInDocument (document.cc,
/// tree_scope.cc:220-261): the read-only, active hit of the frame at
/// `point`, whose HitTestResult::GetPosition is the caret position.
pub fn HitTestPreparedResidentForCaret(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<ResidentCursorHitResult, ResidentCursorError> {
    use interaction_hit_testing::core::layout::hit_test_request::RequestType;
    let request = RequestType::kReadOnly as u32 | RequestType::kActive as u32;
    let (result, _) = HitTestPreparedResidentWithRequest(document, point, &query, request)?;
    Ok(result)
}

/// WebFrameWidgetImpl::ComputeBlockBound, cc:616-651. Uses the same source
/// read-only layer query; DOM supplies its live LayoutTreeBuilder parent and
/// Layout supplies the original object's inline classification and bounds.
pub fn QueryPreparedResidentBlockBounds(
    document: &crate::ownership::InteractionDocument,
    point: layout::values::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<gfx::Rect, ResidentCursorError> {
    let (mut result, _) = HitTestPreparedResident(
        document,
        point,
        &query,
        interaction_hit_testing::core::layout::hit_test_request::RequestType::kActive as u32,
    )?;
    result.SetToShadowHostIfInUAShadowRoot();
    let mut node = result
        .InnerNodeOrImageMapImage()
        .map(|node| node.Id());
    drop(result);
    let owner = document.borrow();
    let tree = owner.GetDocument();
    while let Some(id) = node {
        if let Some((is_inline, bounds)) = query.layout.BlockZoomBoundsForNode(id) {
            if !is_inline {
                return Ok(bounds);
            }
        }
        node = tree
            .FindNodeById(id)
            .and_then(|index| tree.LayoutTreeBuilderParent(index))
            .map(|index| tree.Node(index).Id());
    }
    Ok(gfx::Rect::default())
}

