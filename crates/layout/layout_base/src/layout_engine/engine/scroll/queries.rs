use crate::engine::scroll::autoscroll_source::{
    NativeAutoscrollLayout, NativeAutoscrollSource, NativeLogicalScrollArea,
};
use crate::engine::scroll::page_scale_geometry::NativePageScaleGeometry;
use crate::engine::scroll::scroll_source::NativeCompositorScrollArea;
use crate::engine::scroll::scroll_source::{
    NativeCompositorScrollUpdate, NativeScrollFrameGeometry, NativeScrollSource,
};
use crate::engine::scroll::user_scroll_source::NativeUserScrollSource;
use crate::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal;
use crate::internal::layout_input::Offset;
use crate::internal::layout_scrollable_area::NativeScrollbarActivity;
use crate::layout_engine::{LayoutRead, LayoutWrite, ScrollMutation};
use foundation::CompositorElementId;

// Kept: embedders can replace or omit scroll operations on resident layout.
pub trait ILayoutScrollEngine: Send + Sync {
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: ScrollMutation) -> bool;
    fn AutoscrollLayoutFor(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeAutoscrollLayout>;
    fn LogicalScrollLayoutFor(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeAutoscrollLayout>;
    fn LogicalScrollLayoutView(&self, pass: LayoutRead<'_>) -> Option<NativeAutoscrollLayout>;
    fn ScrollTimelineOffsets(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        view_inset: Option<&style_values::TimelineInset>,
    ) -> Option<crate::engine::scroll::scroll_source::NativeScrollTimelineOffsets>;
    fn ScrollMarkerScroller(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<crate::engine::scroll::scroll_source::NativeScrollMarkerScroller>;
    fn ScrollMarkerTargetOffset(
        &self,
        pass: LayoutRead<'_>,
        scroller_id: u64,
        target_id: u64,
    ) -> Option<Offset>;
    fn NativeScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        id: u64,
    ) -> Option<NativeScrollSource<'b>>;
    fn NativeUserScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        native: &'b NativeLogicalScrollArea,
    ) -> Option<NativeUserScrollSource<'b>>;
    fn NativeAutoscrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        object: &'b NativeAutoscrollLayout,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeAutoscrollSource<'b>>;
    fn DidCompositorScroll(
        &self,
        pass: LayoutWrite<'_>,
        expected: CompositorElementId,
        position: Offset,
        source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate>;
    fn ScrollSelectedScrollMarkerIntoView(
        &self,
        pass: LayoutWrite<'_>,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<crate::engine::scroll::scroll_source::NativeScrollResult>;
    fn TakeNativeScrollbarActivities(&self, pass: LayoutWrite<'_>) -> Vec<NativeScrollbarActivity>;
    fn PageScaleGeometry(&self, pass: LayoutRead<'_>) -> Option<NativePageScaleGeometry>;
    fn LayoutViewportLogicalScrollArea(
        &self,
        pass: LayoutRead<'_>,
    ) -> Option<NativeLogicalScrollArea>;
    fn WheelScrollableAreaTraversal(
        &self,
        pass: LayoutRead<'_>,
        target_node_id: u64,
    ) -> NativeWheelScrollableAreaTraversal;
    fn CompositorScrollArea(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea>;
    fn CompositorScrollbarOwner(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<u64>;
    fn BlockZoomBoundsForNode(&self, pass: LayoutRead<'_>, node: u64) -> Option<(bool, gfx::Rect)>;
}

pub struct LayoutScrollEngine;
impl ILayoutScrollEngine for LayoutScrollEngine {
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: ScrollMutation) -> bool {
        let engine = pass.0;
        match mutation {
            ScrollMutation::UpdateScrollbarsHiddenIfOverlay { node_id, hidden } => {
                engine.UpdateScrollbarsHiddenIfOverlay(node_id, hidden)
            }
            ScrollMutation::SetAutoscrollController(controller) => {
                if let Some(tree) = &mut engine.tree_ {
                    tree.SetAutoscrollController(&controller);
                }
                engine.autoscroll_controller_ = Some(controller);
                false
            }
        }
    }
    fn AutoscrollLayoutFor(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeAutoscrollLayout> {
        pass.0.AutoscrollLayoutFor(node_id)
    }
    fn LogicalScrollLayoutFor(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeAutoscrollLayout> {
        pass.0.LogicalScrollLayoutFor(node_id)
    }
    fn LogicalScrollLayoutView(&self, pass: LayoutRead<'_>) -> Option<NativeAutoscrollLayout> {
        pass.0.LogicalScrollLayoutView()
    }
    fn ScrollTimelineOffsets(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        view_inset: Option<&style_values::TimelineInset>,
    ) -> Option<crate::engine::scroll::scroll_source::NativeScrollTimelineOffsets> {
        pass.0.ScrollTimelineOffsets(node_id, scroller, axis, view_inset)
    }
    fn ScrollMarkerScroller(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<crate::engine::scroll::scroll_source::NativeScrollMarkerScroller> {
        pass.0.ScrollMarkerScroller(node_id)
    }
    fn ScrollMarkerTargetOffset(
        &self,
        pass: LayoutRead<'_>,
        scroller_id: u64,
        target_id: u64,
    ) -> Option<Offset> {
        pass.0.ScrollMarkerTargetOffset(scroller_id, target_id)
    }
    fn NativeScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        id: u64,
    ) -> Option<NativeScrollSource<'b>> {
        pass.0
            .NativeScrollSourceInFrame(id, NativeScrollFrameGeometry::default())
    }
    fn NativeUserScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        native: &'b NativeLogicalScrollArea,
    ) -> Option<NativeUserScrollSource<'b>> {
        pass.0.NativeUserScrollSource(native)
    }
    fn NativeAutoscrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        object: &'b NativeAutoscrollLayout,
        frame: NativeScrollFrameGeometry,
    ) -> Option<NativeAutoscrollSource<'b>> {
        pass.0.NativeAutoscrollSource(object, frame)
    }
    fn DidCompositorScroll(
        &self,
        pass: LayoutWrite<'_>,
        expected: CompositorElementId,
        position: Offset,
        source_type: scroll_snap::scroll_source_type::ScrollSourceType,
    ) -> Option<NativeCompositorScrollUpdate> {
        pass.0.DidCompositorScroll(expected, position, source_type)
    }
    fn ScrollSelectedScrollMarkerIntoView(
        &self,
        pass: LayoutWrite<'_>,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> Option<crate::engine::scroll::scroll_source::NativeScrollResult> {
        pass.0
            .ScrollSelectedScrollMarkerIntoView(group_id, marker_id, apply_snap_alignment)
    }
    fn TakeNativeScrollbarActivities(&self, pass: LayoutWrite<'_>) -> Vec<NativeScrollbarActivity> {
        pass.0.TakeNativeScrollbarActivities()
    }
    fn PageScaleGeometry(&self, pass: LayoutRead<'_>) -> Option<NativePageScaleGeometry> {
        pass.0.PageScaleGeometry()
    }
    fn LayoutViewportLogicalScrollArea(
        &self,
        pass: LayoutRead<'_>,
    ) -> Option<NativeLogicalScrollArea> {
        pass.0.LayoutViewportLogicalScrollArea()
    }
    fn WheelScrollableAreaTraversal(
        &self,
        pass: LayoutRead<'_>,
        target_node_id: u64,
    ) -> NativeWheelScrollableAreaTraversal {
        pass.0.WheelScrollableAreaTraversal(target_node_id)
    }
    fn CompositorScrollArea(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea> {
        pass.0.CompositorScrollArea(expected)
    }
    fn CompositorScrollbarOwner(
        &self,
        pass: LayoutRead<'_>,
        expected: CompositorElementId,
    ) -> Option<u64> {
        pass.0.CompositorScrollbarOwner(expected)
    }
    fn BlockZoomBoundsForNode(&self, pass: LayoutRead<'_>, node: u64) -> Option<(bool, gfx::Rect)> {
        crate::engine::scroll::page_scale_geometry::BlockZoomBoundsForNode(pass.0, node)
    }
}
