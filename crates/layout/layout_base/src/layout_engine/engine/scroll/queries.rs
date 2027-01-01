use super::scroll_source::{
    NativeScrollMarkerScroller, NativeScrollTimelineOffsets, ScrollAlignment, ScrollIntoViewParams,
};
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
use crate::internal::{
    layout_box::LayoutBox, layout_object::LayoutObject, layout_object_builder::LayoutObjectTree,
};
use crate::layout_engine::{LayoutRead, LayoutWrite, ScrollMutation};
use foundation::CompositorElementId;

// Kept: the host can replace timeline sampling independently of input scrolling.
pub trait IScrollTimelineEngine: Send + Sync {
    /// The scroll engine has installed the lending document's layout tables.
    fn Offsets(
        &self,
        tree: &LayoutObjectTree,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        inset: Option<&style_values::TimelineInset>,
    ) -> Option<NativeScrollTimelineOffsets>;
}

// Kept: an embedder selects one marker policy for choice and activation.
pub trait IScrollMarkerEngine: Send + Sync {
    fn IsScrollContainer(&self, object: &LayoutObject) -> bool;
    fn Scroller(&self, scroller: &LayoutBox) -> Option<NativeScrollMarkerScroller>;
    /// Physical X and Y for the originating target, also used on activation.
    fn TargetAlignment(&self, target: &LayoutObject) -> (ScrollAlignment, ScrollAlignment);
    /// How the selected marker should move within its group.
    fn SelectedMarkerParams(
        &self,
        group: &LayoutBox,
        marker: &LayoutObject,
        apply_snap_alignment: bool,
    ) -> ScrollIntoViewParams;
}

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
    fn IsScrollContainer(&self, pass: LayoutRead<'_>, node_id: u64) -> bool;
    fn ScrollMarkerTargetAlignment(
        &self,
        target: &LayoutObject,
    ) -> (ScrollAlignment, ScrollAlignment);
    fn ScrollTimelineOffsets(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        view_inset: Option<&style_values::TimelineInset>,
    ) -> Option<NativeScrollTimelineOffsets>;
    fn ScrollMarkerScroller(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<NativeScrollMarkerScroller>;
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

impl LayoutWrite<'_> {
    pub fn UpdateScrollbarsHiddenIfOverlay(self, id: u64, hidden: bool) -> bool {
        let changed = self
            .0
            .tree_
            .as_mut()
            .is_some_and(|tree| tree.UpdateScrollbarsHiddenIfOverlay(id, hidden));
        if changed {
            self.0.pending_scroll_ids_.insert(id);
        }
        changed
    }
}
