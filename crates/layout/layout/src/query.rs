//! `LayoutEngine::Query()`: the borrowed read door over the live engine.
//!
//! Blink's readers call the resident LayoutObjects and LayoutView directly
//! (LayoutView::GetPhysicalFragment, LayoutBox geometry, the
//! PaintLayerScrollableArea owners, IntersectionGeometry); Layout's facade
//! lends the same live engine for one read instead. [`LayoutQuery`] is a
//! `Copy` borrow: it owns no state, copies nothing, and every method is a
//! forward to the core engine whose results borrow the engine itself (not the
//! view), so `engine.Query().Output()?` lives as long as the engine borrow.
//!
//! Blink runs these reads on the document's sequence, where
//! LayoutObject::GetNode reaches the live node. The reader therefore holds a
//! `layout::lifecycle::DocumentLease` (or `HeldDocumentLease`) over the
//! Document it borrows for as long as it reads through the view or the
//! values it returns; without one `LayoutObject::GetNode` answers None.

use std::rc::Rc;

use foundation::{ CompositorElementId};
use layout_base::engine::scroll::autoscroll_source::NativeLogicalScrollArea;
use layout_base::engine::scroll::page_scale_geometry::NativePageScaleGeometry;
use layout_base::engine::scroll::scroll_source::NativeCompositorScrollArea;
use layout_base::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal;
use layout_base::internal::layout_input::{PaintImage, Size, ViewportGeometry};
use paint_input_types::paint_resources::CanvasPaintResource;
use layout_base::layout_engine::{
    ContainerQuerySizeSnapshot, LayoutEngine as CoreLayoutEngine, LayoutNode, LayoutOutput,
    NativeIntersectionRoot,
};

use crate::LayoutEngine;

/// Borrowed read view over the live Layout engine (`LayoutEngine::Query`).
#[derive(Clone, Copy)]
pub struct LayoutQuery<'a> {
    engine: &'a CoreLayoutEngine,
}

impl LayoutEngine {
    /// The read door: synchronous geometry, scroll, selection, client-rect,
    /// intersection and hit-test readiness queries over the resident
    /// LayoutObjects and fragments. No lifecycle runs here; callers that need
    /// clean geometry run `Update` first (Document::UpdateStyleAndLayout).
    #[inline]
    pub fn Query(&self) -> LayoutQuery<'_> {
        LayoutQuery {
            engine: &self.engine,
        }
    }
}

impl<'a> LayoutQuery<'a> {
    /// LayoutView::GetPhysicalFragment(0) and the resident LayoutObjects
    /// behind it, when layout is clean.
    #[inline]
    pub fn Output(self) -> Option<LayoutOutput<'a>> {
        self.engine.Output()
    }

    /// LocalFrame::DevicePixelRatio: the device scale the last
    /// `SetFrameEnvironment` installed.
    #[inline]
    pub fn DevicePixelRatio(self) -> f64 {
        self.engine.FrameState().device_pixel_ratio
    }

    /// LocalFrameView::GetLayoutSize and the frame's viewport facts, as the
    /// last `SetLayoutSize` installed them.
    #[inline]
    pub fn LayoutSize(self) -> (Size, Option<ViewportGeometry>) {
        let state = self.engine.FrameState();
        (state.available_size, state.viewport)
    }

    /// The canvas front buffers the last `CanvasesChanged` installed
    /// (each HTMLCanvasElement's current resource provider snapshot).
    #[inline]
    pub fn Canvases(self) -> &'a [CanvasPaintResource] {
        &self.engine.FrameState().canvases
    }

    /// Layout's own frame state, as the typed doors installed it, for test
    /// fixtures that build layout objects directly (`layout::testing`).
    #[doc(hidden)]
    #[inline]
    pub fn FrameStateForTesting(self) -> &'a crate::testing::FrameLayoutState {
        self.engine.FrameState()
    }

    /// The image catalog the last `ImagesChanged` installed.
    #[inline]
    pub fn Images(self) -> &'a [PaintImage] {
        &self.engine.FrameState().images
    }

    /// LocalFrame::LayoutZoomFactor.
    #[inline]
    pub fn LayoutZoomFactor(self) -> f64 {
        self.engine.LayoutZoomFactor()
    }

    /// LayoutView::EverHadLayout: the hit-test readiness check of
    /// EventHandler::HitTestResultAtLocation.
    #[inline]
    pub fn HasCompletedLayoutForHitTest(self) -> bool {
        self.engine.HasCompletedLayoutForHitTest()
    }

    /// Node::GetLayoutObject on the live tree, whether or not layout is clean.
    #[inline]
    pub fn CurrentLayoutNode(self, id: u64) -> Option<LayoutNode<'a>> {
        self.engine.CurrentLayoutNode(id)
    }

    /// Node::InvalidateIfHasEffectiveAppearance's admission
    /// (node.cc:2605-2614) on the live LayoutObject's style.
    #[inline]
    pub fn HasEffectiveAppearance(self, id: u64) -> bool {
        self.engine.HasEffectiveAppearance(id)
    }

    /// Container sizes StyleEngine reads for container queries
    /// (ContainerQueryEvaluator::SizeContainerChanged inputs).
    #[inline]
    pub fn ContainerQuerySizes(self) -> Vec<ContainerQuerySizeSnapshot> {
        self.engine.ContainerQuerySizes()
    }

    /// IntersectionGeometry::IntersectionGeometry over the resident
    /// LayoutObjects (intersection_geometry.cc).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn ComputeIntersectionGeometryForNode(
        self,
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
        self.engine.ComputeIntersectionGeometryForNode(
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

    /// FrameSelection::AbsoluteUnclippedBounds via LayoutSelection.
    #[inline]
    pub fn AbsoluteLayoutSelectionBounds(self) -> gfx::Rect {
        self.engine.AbsoluteLayoutSelectionBounds()
    }

    /// The layout viewport geometry page-scale constraints read.
    #[inline]
    pub fn PageScaleGeometry(self) -> Option<NativePageScaleGeometry> {
        self.engine.PageScaleGeometry()
    }

    /// TextControlElement::ValueWithHardLineBreaks over the inner editor's
    /// resident line boxes.
    #[inline]
    pub fn TextControlValueWithHardLineBreaks(self, inner_editor: u64) -> Option<Rc<[u16]>> {
        self.engine.TextControlValueWithHardLineBreaks(inner_editor)
    }

    /// LocalFrameView::LayoutViewport's ScrollableArea.
    #[inline]
    pub fn LayoutViewportLogicalScrollArea(self) -> Option<NativeLogicalScrollArea> {
        self.engine.LayoutViewportLogicalScrollArea()
    }

    /// The wheel scroll chain from `target_node_id`
    /// (ScrollManager::RecomputeScrollChain over LayoutBox containers).
    #[inline]
    pub fn WheelScrollableAreaTraversal(
        self,
        target_node_id: u64,
    ) -> NativeWheelScrollableAreaTraversal {
        self.engine.WheelScrollableAreaTraversal(target_node_id)
    }

    /// The ScrollableArea owning a cc scroll element id.
    #[inline]
    pub fn CompositorScrollArea(
        self,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea> {
        self.engine.CompositorScrollArea(expected)
    }

    /// The custom scrollbars and scroll corners whose `::-webkit-scrollbar*`
    /// part styles must be resolved again (created, restyled, hovered or
    /// pressed since their last resolution: the points where Blink's
    /// CustomScrollbar calls UpdateScrollbarParts / UpdateScrollbarPart,
    /// custom_scrollbar.cc:86-135, and PaintLayerScrollableArea::
    /// UpdateScrollCornerStyle). The caller resolves each part through
    /// `StyleEngine::StyleForScrollbarPart` and answers with
    /// `LayoutMutation::CustomScrollbarStyles`.
    #[inline]
    pub fn PendingCustomScrollbarStyleRequests(
        self,
    ) -> Vec<layout_base::engine::scroll::custom_scrollbar_style::CustomScrollbarStyleRequest>
    {
        self.engine.PendingCustomScrollbarStyleRequests()
    }

    /// The node owning a cc scrollbar element id.
    #[inline]
    pub fn CompositorScrollbarOwner(self, expected: CompositorElementId) -> Option<u64> {
        self.engine.CompositorScrollbarOwner(expected)
    }
}
