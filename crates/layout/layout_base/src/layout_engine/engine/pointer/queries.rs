use crate::engine::pointer::mouse_coordinates::{
    NativeDragNodeImageGeometry, NativeMouseCoordinateLayout, NativeRegisteredScrollableArea,
};
use crate::engine::pointer::pointer_scroll_controls::{
    NativeMacScrollbarAnimationUpdate, NativeOverlayVisibilityUpdate, NativePointerResizeArea,
    NativeResizePlan, NativeScrollbarInteraction,
};
use crate::internal::scrollbar::Scrollbar;
use crate::layout_engine::LayoutRead;
use foundation::PhysicalOffset;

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
    fn MouseLocalPoint(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
        point: gfx::PointF,
    ) -> gfx::PointF;
    fn MouseLayerOrigin(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
    ) -> (f32, f32);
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
