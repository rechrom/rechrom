//! Optional consumers of one document's resident layout. Keep core geometry,
//! anchoring and paint resource access available in non-interactive layouts.
use super::{LayoutEngine, LayoutOutput, NativeIntersectionRoot};
use crate::engine::pointer::mouse_coordinates::{
    NativeDragNodeImageGeometry, NativeMouseCoordinateLayout, NativeRegisteredScrollableArea,
};
use crate::engine::pointer::pointer_scroll_controls::{
    NativeMacScrollbarAnimationUpdate, NativeOverlayVisibilityUpdate, NativePointerResizeArea,
    NativeResizePlan, NativeScrollbarInteraction,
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
use crate::internal::{layout_object_builder::LayoutObjectTree, scrollbar::Scrollbar};
use crate::layout_selection::SelectionStyleAndPaintInvalidation;
use foundation::CompositorElementId;
use foundation::PhysicalOffset;
use std::{rc::Rc, sync::Arc};

/// A call-scoped view. The resident tree can also be read before publication.
#[derive(Clone, Copy)]
pub struct LayoutRead<'a>(&'a LayoutEngine);

impl<'a> LayoutRead<'a> {
    pub fn Geometry(self) -> Option<LayoutOutput<'a>> {
        self.0.Output()
    }
    pub fn Tree(self) -> Option<&'a LayoutObjectTree> {
        self.0.GetLayoutTree()
    }
}

/// A scroll source may retain this exclusive borrow until its last use.
pub struct LayoutWrite<'a>(&'a mut LayoutEngine);

impl LayoutWrite<'_> {
    pub fn Read(&self) -> LayoutRead<'_> {
        LayoutRead(self.0)
    }
    pub fn TreeMut(&mut self) -> Option<&mut LayoutObjectTree> {
        self.0.tree_.as_mut()
    }
}

// Kept: embedders can replace or omit pointer operations on resident layout.
pub trait ILayoutPointerEngine: Send + Sync {
    fn Apply(
        &self,
        pass: LayoutRead<'_>,
        mutation: crate::engine::pointer::pointer_scroll_controls::PointerMutation<'_>,
    ) -> bool;
    fn MouseCoordinateLayout(
        &self,
        pass: LayoutRead<'_>,
        id: u64,
    ) -> Option<NativeMouseCoordinateLayout>;
    fn MouseLayoutViewportScrollOffset(&self, pass: LayoutRead<'_>) -> Option<(f32, f32)>;
    fn MouseLayoutViewportScrollOffsetInt(&self, pass: LayoutRead<'_>) -> Option<(i32, i32)>;
    fn RegisteredScrollableAreas(
        &self,
        pass: LayoutRead<'_>,
    ) -> Vec<NativeRegisteredScrollableArea>;
    fn SimulatedClickRootFrameCenter(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<(PhysicalOffset, f32)>;
    fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect;
    fn DragNodeImageGeometry(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<NativeDragNodeImageGeometry>;
    fn PointerScrollbarInteraction(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        interaction: NativeScrollbarInteraction,
        is_popup: bool,
    ) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)>;
    #[allow(clippy::too_many_arguments)]
    fn PublishPointerMacScrollbarAnimation(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) -> Option<NativeMacScrollbarAnimationUpdate>;
    fn PointerScrollbarTargetThumbGeometry(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        target: gfx::Vector2dF,
    ) -> (i32, i32);
    fn PointerScrollbarPointFromRootFrame(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        point_in_containing_frame: gfx::Point,
    ) -> gfx::Point;
    fn PointerResizeAreaForNode(
        &self,
        pass: LayoutRead<'_>,
        node: u64,
    ) -> Option<NativePointerResizeArea>;
    fn PointerResizeAreaInResizeMode(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
    ) -> bool;
    fn PointerResizeAreaHasLayerAndLayoutBox(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
    ) -> bool;
    fn PointerResizeAreaContainsPoint(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        hit_test_type: crate::internal::layout_scrollable_area::ResizerHitTestType,
    ) -> bool;
    fn InitializePointerResizeTransform(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform;
    fn PlanPointerResize(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point_in_containing_frame: gfx::Point,
        transform: &gfx::Transform,
    ) -> Option<NativeResizePlan>;
}

pub struct LayoutPointerEngine;
impl ILayoutPointerEngine for LayoutPointerEngine {
    fn Apply(
        &self,
        pass: LayoutRead<'_>,
        mutation: crate::engine::pointer::pointer_scroll_controls::PointerMutation<'_>,
    ) -> bool {
        pass.0.ApplyPointerMutation(mutation)
    }
    fn MouseCoordinateLayout(
        &self,
        pass: LayoutRead<'_>,
        id: u64,
    ) -> Option<NativeMouseCoordinateLayout> {
        pass.0.MouseCoordinateLayout(id)
    }
    fn MouseLayoutViewportScrollOffset(&self, pass: LayoutRead<'_>) -> Option<(f32, f32)> {
        pass.0.MouseLayoutViewportScrollOffset()
    }
    fn MouseLayoutViewportScrollOffsetInt(&self, pass: LayoutRead<'_>) -> Option<(i32, i32)> {
        pass.0.MouseLayoutViewportScrollOffsetInt()
    }
    fn RegisteredScrollableAreas(
        &self,
        pass: LayoutRead<'_>,
    ) -> Vec<NativeRegisteredScrollableArea> {
        pass.0.RegisteredScrollableAreas()
    }
    fn SimulatedClickRootFrameCenter(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<(PhysicalOffset, f32)> {
        object.SimulatedClickRootFrameCenter(pass.0)
    }
    fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect {
        object.AbsoluteBoundingBoxIncludingDescendants(pass.0)
    }
    fn DragNodeImageGeometry(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<NativeDragNodeImageGeometry> {
        object.DragNodeImageGeometry(pass.0)
    }
    fn PointerScrollbarInteraction(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        interaction: NativeScrollbarInteraction,
        is_popup: bool,
    ) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)> {
        pass.0
            .PointerScrollbarInteraction(scrollbar, interaction, is_popup)
    }
    #[allow(clippy::too_many_arguments)]
    fn PublishPointerMacScrollbarAnimation(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) -> Option<NativeMacScrollbarAnimationUpdate> {
        pass.0.PublishPointerMacScrollbarAnimation(
            scrollbar,
            thumb,
            track,
            width,
            thumb_dirty,
            track_dirty,
            hidden,
        )
    }
    fn PointerScrollbarTargetThumbGeometry(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        target: gfx::Vector2dF,
    ) -> (i32, i32) {
        pass.0
            .PointerScrollbarTargetThumbGeometry(scrollbar, target)
    }
    fn PointerScrollbarPointFromRootFrame(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        point_in_containing_frame: gfx::Point,
    ) -> gfx::Point {
        pass.0
            .PointerScrollbarPointFromRootFrame(scrollbar, point_in_containing_frame)
    }
    fn PointerResizeAreaForNode(
        &self,
        pass: LayoutRead<'_>,
        node: u64,
    ) -> Option<NativePointerResizeArea> {
        pass.0.PointerResizeAreaForNode(node)
    }
    fn PointerResizeAreaInResizeMode(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
    ) -> bool {
        pass.0.PointerResizeAreaInResizeMode(area)
    }
    fn PointerResizeAreaHasLayerAndLayoutBox(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
    ) -> bool {
        pass.0.PointerResizeAreaHasLayerAndLayoutBox(area)
    }
    fn PointerResizeAreaContainsPoint(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        hit_test_type: crate::internal::layout_scrollable_area::ResizerHitTestType,
    ) -> bool {
        pass.0
            .PointerResizeAreaContainsPoint(area, point, hit_test_type)
    }
    fn InitializePointerResizeTransform(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform {
        pass.0.InitializePointerResizeTransform(area, point)
    }
    fn PlanPointerResize(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point_in_containing_frame: gfx::Point,
        transform: &gfx::Transform,
    ) -> Option<NativeResizePlan> {
        pass.0
            .PlanPointerResize(area, point_in_containing_frame, transform)
    }
}

// Kept: embedders can replace or omit selection operations on resident layout.
pub trait ILayoutSelectionEngine: Send + Sync {
    fn Apply(
        &self,
        pass: LayoutWrite<'_>,
        mutation: crate::layout_selection::SelectionMutation<'_>,
    ) -> bool;
    fn SelectionTextOverflowOwnerIdentity(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<usize>;
    fn InvalidateStyleAndPaintForSelection(
        &self,
        pass: LayoutWrite<'_>,
    ) -> SelectionStyleAndPaintInvalidation;
    fn SetContainsSelectionFocusByIdentity(
        &self,
        pass: LayoutWrite<'_>,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64>;
    fn AbsoluteLayoutSelectionBounds(&self, pass: LayoutRead<'_>) -> gfx::Rect;
    fn TextControlValueWithHardLineBreaks(
        &self,
        pass: LayoutRead<'_>,
        inner_editor: u64,
    ) -> Option<Rc<[u16]>>;
}

pub struct LayoutSelectionEngine;
impl ILayoutSelectionEngine for LayoutSelectionEngine {
    fn Apply(
        &self,
        pass: LayoutWrite<'_>,
        mutation: crate::layout_selection::SelectionMutation<'_>,
    ) -> bool {
        let engine = pass.0;
        use crate::layout_selection::SelectionMutation;
        match mutation {
            SelectionMutation::CommitLayoutSelection { range, hidden } => {
                engine.CommitLayoutSelection(range, hidden)
            }
            SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint { node_id } => {
                engine.MarkSelectionEndpointPaintingLayerNeedsRepaint(node_id);
                false
            }
            SelectionMutation::InvalidateBlockCaretText { anchors } => {
                engine.InvalidateBlockCaretText(anchors);
                false
            }
            SelectionMutation::InvalidateTextOverflowLayoutForNode { node_id } => {
                engine.InvalidateTextOverflowLayoutForNode(node_id)
            }
            SelectionMutation::InvalidateDocumentMarkerPaint { id } => {
                engine.InvalidateDocumentMarkerPaint(id)
            }
            SelectionMutation::MomentarilyRevealLastTypedCharacterIfSecure {
                node_id,
                offset,
                settings,
                scheduler,
            } => engine
                .MomentarilyRevealLastTypedCharacterIfSecure(node_id, offset, settings, scheduler),
        }
    }
    fn SelectionTextOverflowOwnerIdentity(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<usize> {
        pass.0.SelectionTextOverflowOwnerIdentity(node_id)
    }
    fn InvalidateStyleAndPaintForSelection(
        &self,
        pass: LayoutWrite<'_>,
    ) -> SelectionStyleAndPaintInvalidation {
        pass.0.InvalidateStyleAndPaintForSelection()
    }
    fn SetContainsSelectionFocusByIdentity(
        &self,
        pass: LayoutWrite<'_>,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64> {
        pass.0
            .SetContainsSelectionFocusByIdentity(owner_identity, contains_focus)
    }
    fn AbsoluteLayoutSelectionBounds(&self, pass: LayoutRead<'_>) -> gfx::Rect {
        pass.0.AbsoluteLayoutSelectionBounds()
    }
    fn TextControlValueWithHardLineBreaks(
        &self,
        pass: LayoutRead<'_>,
        inner_editor: u64,
    ) -> Option<Rc<[u16]>> {
        pass.0.TextControlValueWithHardLineBreaks(inner_editor)
    }
}

// Kept: embedders can replace or omit scroll operations on resident layout.
pub trait ILayoutScrollEngine: Send + Sync {
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: super::ScrollMutation) -> bool;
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
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: super::ScrollMutation) -> bool {
        use super::ScrollMutation;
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
        pass.0.NativeScrollSource(id)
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

// Kept: embedders can replace or omit intersection operations on resident layout.
pub trait ILayoutIntersectionEngine: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn ComputeIntersectionGeometryForNode(
        &self,
        pass: LayoutRead<'_>,
        target_id: u64,
        root_node: Option<NativeIntersectionRoot>,
        standardized_browser_zoom: bool,
        frame_occlusion: intersection_observer::OcclusionState,
        params: &intersection_observer::IntersectionObserverParams,
        flags: u32,
        root_geometry: &mut Option<intersection_observer::RootGeometry>,
        cache: &mut intersection_observer::CachedRects,
    ) -> Result<
        intersection_observer::IntersectionGeometry,
        intersection_observer::RequiredIntersectionMechanism,
    >;
}

pub struct LayoutIntersectionEngine;
impl ILayoutIntersectionEngine for LayoutIntersectionEngine {
    #[allow(clippy::too_many_arguments)]
    fn ComputeIntersectionGeometryForNode(
        &self,
        pass: LayoutRead<'_>,
        target_id: u64,
        root_node: Option<NativeIntersectionRoot>,
        standardized_browser_zoom: bool,
        frame_occlusion: intersection_observer::OcclusionState,
        params: &intersection_observer::IntersectionObserverParams,
        flags: u32,
        root_geometry: &mut Option<intersection_observer::RootGeometry>,
        cache: &mut intersection_observer::CachedRects,
    ) -> Result<
        intersection_observer::IntersectionGeometry,
        intersection_observer::RequiredIntersectionMechanism,
    > {
        pass.0.ComputeIntersectionGeometryForNode(
            target_id,
            root_node,
            standardized_browser_zoom,
            frame_occlusion,
            params,
            flags,
            root_geometry,
            cache,
        )
    }
}

impl LayoutEngine {
    pub fn PointerEngine(&self) -> Option<(&dyn ILayoutPointerEngine, LayoutRead<'_>)> {
        Some((self.registry_.pointer.as_deref()?, LayoutRead(self)))
    }
    pub fn SelectionEngine(&self) -> Option<(&dyn ILayoutSelectionEngine, LayoutRead<'_>)> {
        Some((self.registry_.selection.as_deref()?, LayoutRead(self)))
    }
    pub fn SelectionEngineMut(
        &mut self,
    ) -> Option<(Arc<dyn ILayoutSelectionEngine>, LayoutWrite<'_>)> {
        let engine = Arc::clone(self.registry_.selection.as_ref()?);
        Some((engine, LayoutWrite(self)))
    }
    pub fn ScrollEngine(&self) -> Option<(&dyn ILayoutScrollEngine, LayoutRead<'_>)> {
        Some((self.registry_.scroll.as_deref()?, LayoutRead(self)))
    }
    pub fn ScrollEngineMut(&mut self) -> Option<(Arc<dyn ILayoutScrollEngine>, LayoutWrite<'_>)> {
        let engine = Arc::clone(self.registry_.scroll.as_ref()?);
        Some((engine, LayoutWrite(self)))
    }
    pub fn IntersectionEngine(&self) -> Option<(&dyn ILayoutIntersectionEngine, LayoutRead<'_>)> {
        Some((self.registry_.intersection.as_deref()?, LayoutRead(self)))
    }
}
