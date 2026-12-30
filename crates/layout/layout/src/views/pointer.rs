//! Pointer view: mouse-coordinate sources, pointer scrollbar/resizer queries
//! and narrow resident-tree facts.
//!
//! Pointer input borrows the resident objects for one query sequence.
//! Commands (overlay fade timer, resize mode) are `LayoutMutation::Pointer`.

use foundation::PhysicalOffset;
pub use layout_base::engine::pointer::mouse_coordinates::{
    NativeDragNodeImageGeometry, NativeMouseCoordinateLayout, NativeRegisteredScrollableArea,
};
pub use layout_base::engine::pointer::pointer_scroll_controls::{
    NativeMacScrollbarAnimationUpdate, NativeOverlayVisibilityUpdate, NativePointerResizeArea,
    NativeResizePlan, NativeScrollbarInteraction,
};
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_builder::LayoutObjectTree;
use layout_base::internal::layout_pass_scope::SVGResourceQueryScope;
use layout_base::internal::layout_view::LayoutView;
use layout_base::internal::scrollbar::Scrollbar;

use crate::LayoutEngine;

/// Opaque lifetime guard for Layout's `SVGResourceQueryScope`: while it is
/// alive, Paint/PrePaint resolve native SVG resource owners from the resident
/// tree. Consumers only hold and drop it; the scope type stays private.
#[must_use = "the SVG resource scope ends when the guard is dropped"]
pub struct SVGResourceQueryGuard<'a> {
    _scope: SVGResourceQueryScope<'a>,
}

/// Borrowed pointer and mouse-coordinate queries over the resident layout.
// Kept: embedders implement this query surface for their own resident state.
pub trait PointerQueries {
    /// Whether a LayoutView (resident LayoutObject tree) exists.
    fn HasLayoutView(&self) -> bool;

    /// EventHandler::ScheduleCursorUpdate requests from this frame's
    /// LayoutObject::StyleWillChange so far (layout_object.cc:3417-3424);
    /// the local root's cursor update re-selects only after one.
    fn CursorStyleGeneration(&self) -> u64;

    /// Whether `node_id` currently has an attached LayoutObject.
    fn HasLayoutObjectForNode(&self, node_id: u64) -> bool;

    /// The resident LayoutView root object.
    fn LayoutViewRoot(&self) -> Option<&LayoutObject>;

    /// The resident root downcast to its LayoutView, for hit-test queries
    /// that enter the LayoutView directly (`LayoutView::HitTest*`). `None`
    /// when no tree exists or the root is not a LayoutView.
    fn ResidentLayoutView(&self) -> Option<&LayoutView>;

    /// `LayoutBox::ScrolledContentOffset()` of the resident LayoutView.
    /// `None` when no tree exists or the root is not a LayoutBox.
    fn LayoutViewScrolledContentOffset(&self) -> Option<PhysicalOffset>;

    /// Scope that resolves native SVG resource owners while Paint/PrePaint
    /// walk this resident tree. `None` when no tree exists. Hold the guard
    /// for the whole Paint/PrePaint call; dropping it leaves the scope.
    fn SVGResourceQueryScope(&self) -> Option<SVGResourceQueryGuard<'_>>;

    /// The whole resident LayoutObject tree. Test fixtures and diagnostics
    /// only; production consumers use the narrow facts above.
    fn ResidentLayoutTree(&self) -> Option<&LayoutObjectTree>;
    fn MouseCoordinateLayout(&self, id: u64) -> Option<NativeMouseCoordinateLayout>;

    fn MouseLayoutViewportScrollOffset(&self) -> Option<(f32, f32)>;

    fn MouseLayoutViewportScrollOffsetInt(&self) -> Option<(i32, i32)>;

    fn RegisteredScrollableAreas(&self) -> Vec<NativeRegisteredScrollableArea>;

    /// `NativeMouseCoordinateLayout::SimulatedClickRootFrameCenter`.
    fn SimulatedClickRootFrameCenter(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<(PhysicalOffset, f32)>;

    /// `NativeMouseCoordinateLayout::AbsoluteBoundingBoxIncludingDescendants`.
    fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect;

    /// `NativeMouseCoordinateLayout::DragNodeImageGeometry`.
    fn DragNodeImageGeometry(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<NativeDragNodeImageGeometry>;
    fn PointerScrollbarInteraction(
        &self,
        scrollbar: &Scrollbar,
        interaction: NativeScrollbarInteraction,
        is_popup: bool,
    ) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)>;

    #[allow(clippy::too_many_arguments)]
    fn PublishPointerMacScrollbarAnimation(
        &self,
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
        scrollbar: &Scrollbar,
        target: gfx::Vector2dF,
    ) -> (i32, i32);

    fn PointerScrollbarPointFromRootFrame(
        &self,
        scrollbar: &Scrollbar,
        point_in_containing_frame: gfx::Point,
    ) -> gfx::Point;

    fn PointerResizeAreaForNode(&self, node: u64) -> Option<NativePointerResizeArea>;

    fn PointerResizeAreaInResizeMode(&self, area: &NativePointerResizeArea) -> bool;

    fn PointerResizeAreaHasLayerAndLayoutBox(&self, area: &NativePointerResizeArea) -> bool;

    fn PointerResizeAreaContainsPoint(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        hit_test_type: layout_base::internal::layout_scrollable_area::ResizerHitTestType,
    ) -> bool;

    fn InitializePointerResizeTransform(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform;

    fn PlanPointerResize(
        &self,
        area: &NativePointerResizeArea,
        point_in_containing_frame: gfx::Point,
        transform: &gfx::Transform,
    ) -> Option<NativeResizePlan>;
}

impl LayoutEngine {
    #[inline]
    pub fn Pointer(&self) -> &dyn PointerQueries {
        self
    }
}

impl PointerQueries for LayoutEngine {
    #[inline]
    fn HasLayoutView(&self) -> bool {
        self.engine.GetLayoutTree().is_some()
    }
    #[inline]
    fn CursorStyleGeneration(&self) -> u64 {
        self.engine.CursorStyleGeneration()
    }
    #[inline]
    fn HasLayoutObjectForNode(&self, node_id: u64) -> bool {
        self.engine
            .GetLayoutTree()
            .and_then(|tree| tree.GetLayoutObjectForNode(node_id))
            .is_some()
    }
    #[inline]
    fn LayoutViewRoot(&self) -> Option<&LayoutObject> {
        self.engine.GetLayoutTree().map(LayoutObjectTree::Root)
    }
    #[inline]
    fn ResidentLayoutView(&self) -> Option<&LayoutView> {
        let root = self.LayoutViewRoot()?;
        // SAFETY: the downcast target is the root object, borrowed from self.
        unsafe { foundation::DynamicTo::<LayoutView>(root).as_ref() }
    }
    #[inline]
    fn LayoutViewScrolledContentOffset(&self) -> Option<PhysicalOffset> {
        let root = self.LayoutViewRoot()?;
        // SAFETY: the downcast target is the root object, borrowed from self.
        let box_ = unsafe { foundation::DynamicTo::<LayoutBox>(root).as_ref() }?;
        Some(box_.ScrolledContentOffset())
    }
    #[inline]
    fn SVGResourceQueryScope(&self) -> Option<SVGResourceQueryGuard<'_>> {
        self.engine
            .GetLayoutTree()
            .map(|tree| SVGResourceQueryGuard {
                _scope: SVGResourceQueryScope::new(tree),
            })
    }
    #[inline]
    fn ResidentLayoutTree(&self) -> Option<&LayoutObjectTree> {
        self.engine.GetLayoutTree()
    }
    #[inline]
    fn MouseCoordinateLayout(&self, id: u64) -> Option<NativeMouseCoordinateLayout> {
        self.engine.MouseCoordinateLayout(id)
    }
    #[inline]
    fn MouseLayoutViewportScrollOffset(&self) -> Option<(f32, f32)> {
        self.engine.MouseLayoutViewportScrollOffset()
    }
    #[inline]
    fn MouseLayoutViewportScrollOffsetInt(&self) -> Option<(i32, i32)> {
        self.engine.MouseLayoutViewportScrollOffsetInt()
    }
    #[inline]
    fn RegisteredScrollableAreas(&self) -> Vec<NativeRegisteredScrollableArea> {
        self.engine.RegisteredScrollableAreas()
    }
    #[inline]
    fn SimulatedClickRootFrameCenter(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<(PhysicalOffset, f32)> {
        object.SimulatedClickRootFrameCenter(&self.engine)
    }
    #[inline]
    fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect {
        object.AbsoluteBoundingBoxIncludingDescendants(&self.engine)
    }
    #[inline]
    fn DragNodeImageGeometry(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> Option<NativeDragNodeImageGeometry> {
        object.DragNodeImageGeometry(&self.engine)
    }
    #[inline]
    fn PointerScrollbarInteraction(
        &self,
        scrollbar: &Scrollbar,
        interaction: NativeScrollbarInteraction,
        is_popup: bool,
    ) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)> {
        self.engine
            .PointerScrollbarInteraction(scrollbar, interaction, is_popup)
    }
    #[inline]
    fn PublishPointerMacScrollbarAnimation(
        &self,
        scrollbar: &Scrollbar,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) -> Option<NativeMacScrollbarAnimationUpdate> {
        self.engine.PublishPointerMacScrollbarAnimation(
            scrollbar,
            thumb,
            track,
            width,
            thumb_dirty,
            track_dirty,
            hidden,
        )
    }
    #[inline]
    fn PointerScrollbarTargetThumbGeometry(
        &self,
        scrollbar: &Scrollbar,
        target: gfx::Vector2dF,
    ) -> (i32, i32) {
        self.engine
            .PointerScrollbarTargetThumbGeometry(scrollbar, target)
    }
    #[inline]
    fn PointerScrollbarPointFromRootFrame(
        &self,
        scrollbar: &Scrollbar,
        point_in_containing_frame: gfx::Point,
    ) -> gfx::Point {
        self.engine
            .PointerScrollbarPointFromRootFrame(scrollbar, point_in_containing_frame)
    }
    #[inline]
    fn PointerResizeAreaForNode(&self, node: u64) -> Option<NativePointerResizeArea> {
        self.engine.PointerResizeAreaForNode(node)
    }
    #[inline]
    fn PointerResizeAreaInResizeMode(&self, area: &NativePointerResizeArea) -> bool {
        self.engine.PointerResizeAreaInResizeMode(area)
    }
    #[inline]
    fn PointerResizeAreaHasLayerAndLayoutBox(&self, area: &NativePointerResizeArea) -> bool {
        self.engine.PointerResizeAreaHasLayerAndLayoutBox(area)
    }
    #[inline]
    fn PointerResizeAreaContainsPoint(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        hit_test_type: layout_base::internal::layout_scrollable_area::ResizerHitTestType,
    ) -> bool {
        self.engine
            .PointerResizeAreaContainsPoint(area, point, hit_test_type)
    }
    #[inline]
    fn InitializePointerResizeTransform(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform {
        self.engine.InitializePointerResizeTransform(area, point)
    }
    #[inline]
    fn PlanPointerResize(
        &self,
        area: &NativePointerResizeArea,
        point_in_containing_frame: gfx::Point,
        transform: &gfx::Transform,
    ) -> Option<NativeResizePlan> {
        self.engine
            .PlanPointerResize(area, point_in_containing_frame, transform)
    }
}
