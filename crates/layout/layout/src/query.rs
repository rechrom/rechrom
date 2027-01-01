//! `LayoutEngine::Query()`: the borrowed read door over the live engine.
//!
//! Blink's readers call the resident LayoutObjects and LayoutView directly
//! (LayoutView::GetPhysicalFragment, LayoutBox geometry, the
//! PaintLayerScrollableArea owners, IntersectionGeometry); Layout's facade
//! lends the same live engine for one read instead. [`LayoutQuery`] borrows the supplied
//! query implementations. Borrowed results keep
//! the original lifetime, so `engine.Query().Output()?` lives as long as the engine borrow.
//!
//! Blink runs these reads on the document's sequence, where
//! LayoutObject::GetNode reaches the live node. The reader therefore holds a
//! `layout::lifecycle::DocumentLease` (or `HeldDocumentLease`) over the
//! Document it borrows for as long as it reads through the view or the
//! values it returns; without one `LayoutObject::GetNode` answers None.

use std::rc::Rc;

use foundation::CompositorElementId;
use layout_base::engine::scroll::autoscroll_source::NativeLogicalScrollArea;
use layout_base::engine::scroll::page_scale_geometry::NativePageScaleGeometry;
use layout_base::engine::scroll::scroll_source::NativeCompositorScrollArea;
use layout_base::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal;
use layout_base::internal::layout_input::{PaintImage, Size, ViewportGeometry};
use layout_base::layout_engine::{
    ContainerQuerySizeSnapshot, LayoutFocusNavigationFacts, LayoutNode, LayoutOutput,
    NativeIntersectionRoot,
};
use paint_input_types::paint_resources::CanvasPaintResource;

use crate::LayoutEngine;

/// Borrowed read view over the live Layout engine (`LayoutEngine::Query`).
#[derive(Clone, Copy)]
pub struct LayoutQuery<'a> {
    facts: &'a dyn LayoutQueries,
    pub(crate) native: Option<&'a LayoutEngine>,
    pub events: &'a dyn crate::views::event_registry::EventRegistryQueries,
}

impl<'a> std::ops::Deref for LayoutQuery<'a> {
    type Target = dyn LayoutQueries + 'a;

    fn deref(&self) -> &Self::Target {
        self.facts
    }
}

// Keep the lifetime of the engine borrow, even when the view is temporary.
impl<'a> LayoutQuery<'a> {
    pub fn new(facts: &'a dyn LayoutQueries, events: &'a dyn crate::views::event_registry::EventRegistryQueries) -> Self {
        Self { facts, events, native: None }
    }

    pub fn Output(self) -> Option<LayoutOutput<'a>> { self.facts.Output() }
    pub fn CurrentLayoutNode(self, id: u64) -> Option<LayoutNode<'a>> { self.facts.CurrentLayoutNode(id) }
    pub fn Canvases(self) -> &'a [CanvasPaintResource] { self.facts.Canvases() }
    pub fn Images(self) -> &'a [PaintImage] { self.facts.Images() }
    pub fn SVGResourceQueryScope(self) -> Option<crate::views::pointer::SVGResourceQueryGuard<'a>> {
        self.facts.SVGResourceQueryScope()
    }
    pub fn ResidentLayoutView(self) -> Option<&'a layout_base::internal::layout_view::LayoutView> {
        self.facts.ResidentLayoutView()
    }

}

/// Node queries work before publication. A fragment read requires the
/// publication that issued its ID. Batch readers use FragmentTree::Query.
pub enum LayoutQueryRequest<'a> {
    Fragment {
        id: crate::result::FragmentId<'a>,
        read: &'a mut dyn FnMut(crate::result::FragmentFacts<'_>),
    },
    Focus {
        node: u64,
        result: &'a mut Option<LayoutFocusNavigationFacts>,
    },
    ReadingFlowNodes {
        node: u64,
        result: &'a mut Vec<u64>,
    },
}

// Kept: embedders implement this query surface for their own resident state.
pub trait LayoutQueries:
    crate::views::pointer::PointerQueries
    + crate::views::scroll::ScrollQueries
    + crate::views::selection::SelectionQueries
{
    /// LayoutView::GetPhysicalFragment(0) and the resident LayoutObjects
    /// behind it, when layout is clean.
    fn Output(&self) -> Option<LayoutOutput<'_>>;

    /// LocalFrame::DevicePixelRatio: the device scale the last
    /// `SetFrameEnvironment` installed.
    fn DevicePixelRatio(&self) -> f64;

    /// LocalFrameView::GetLayoutSize and the frame's viewport facts, as the
    /// last `SetLayoutSize` installed them.
    fn LayoutSize(&self) -> (Size, Option<ViewportGeometry>);

    /// The canvas front buffers the last `CanvasesChanged` installed
    /// (each HTMLCanvasElement's current resource provider snapshot).
    fn Canvases(&self) -> &[CanvasPaintResource];

    /// The image catalog the last `ImagesChanged` installed.
    fn Images(&self) -> &[PaintImage];

    /// LocalFrame::LayoutZoomFactor.
    fn LayoutZoomFactor(&self) -> f64;

    /// LayoutView::EverHadLayout: the hit-test readiness check of
    /// EventHandler::HitTestResultAtLocation.
    fn HasCompletedLayoutForHitTest(&self) -> bool;

    /// Node::GetLayoutObject on the live tree, whether or not layout is clean.
    fn CurrentLayoutNode(&self, id: u64) -> Option<LayoutNode<'_>>;

    fn Query(&self, request: LayoutQueryRequest<'_>);

    /// Node::InvalidateIfHasEffectiveAppearance's admission
    /// (node.cc:2605-2614) on the live LayoutObject's style.
    fn HasEffectiveAppearance(&self, id: u64) -> bool;

    /// Container sizes StyleEngine reads for container queries
    /// (ContainerQueryEvaluator::SizeContainerChanged inputs).
    fn ContainerQuerySizes(&self) -> Vec<ContainerQuerySizeSnapshot>;

    /// IntersectionGeometry::IntersectionGeometry over the resident
    /// LayoutObjects (intersection_geometry.cc).
    #[allow(clippy::too_many_arguments)]
    fn ComputeIntersectionGeometryForNode(
        &self,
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

    /// FrameSelection::AbsoluteUnclippedBounds via LayoutSelection.
    fn AbsoluteLayoutSelectionBounds(&self) -> gfx::Rect;

    /// The layout viewport geometry page-scale constraints read.
    fn PageScaleGeometry(&self) -> Option<NativePageScaleGeometry>;

    /// TextControlElement::ValueWithHardLineBreaks over the inner editor's
    /// resident line boxes.
    fn TextControlValueWithHardLineBreaks(&self, inner_editor: u64) -> Option<Rc<[u16]>>;

    /// LocalFrameView::LayoutViewport's ScrollableArea.
    fn LayoutViewportLogicalScrollArea(&self) -> Option<NativeLogicalScrollArea>;

    /// The wheel scroll chain from `target_node_id`
    /// (ScrollManager::RecomputeScrollChain over LayoutBox containers).
    fn WheelScrollableAreaTraversal(
        &self,
        target_node_id: u64,
    ) -> NativeWheelScrollableAreaTraversal;

    /// The ScrollableArea owning a cc scroll element id.
    fn CompositorScrollArea(
        &self,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea>;

    /// The custom scrollbars and scroll corners whose `::-webkit-scrollbar*`
    /// part styles must be resolved again (created, restyled, hovered or
    /// pressed since their last resolution: the points where Blink's
    /// CustomScrollbar calls UpdateScrollbarParts / UpdateScrollbarPart,
    /// custom_scrollbar.cc:86-135, and PaintLayerScrollableArea::
    /// UpdateScrollCornerStyle). The caller resolves each part through
    /// `StyleEngine::StyleForScrollbarPart` and answers with
    /// `LayoutMutation::CustomScrollbarStyles`.
    fn PendingCustomScrollbarStyleRequests(
        &self,
    ) -> Vec<layout_base::engine::scroll::custom_scrollbar_style::CustomScrollbarStyleRequest>;

    /// The node owning a cc scrollbar element id.
    fn CompositorScrollbarOwner(&self, expected: CompositorElementId) -> Option<u64>;
}

impl LayoutEngine {
    /// The read door: synchronous geometry, scroll, selection, client-rect,
    /// intersection and hit-test readiness queries over the resident
    /// LayoutObjects and fragments. No lifecycle runs here; callers that need
    /// clean geometry run `Layout()` first (Document::UpdateStyleAndLayout).
    #[inline]
    pub fn Query(&self) -> LayoutQuery<'_> {
        LayoutQuery { facts: self, events: self, native: Some(self) }
    }
}

impl LayoutQueries for LayoutEngine {
    /// FocusController reads the prepared layout (focus_controller.cc:369-928).
    fn Query(&self, request: LayoutQueryRequest<'_>) {
        match request {
            LayoutQueryRequest::Fragment { id, read } => {
                if let Some(tree) = self.Fragments() {
                    if let Some(facts) = tree.Query(id) {
                        read(facts);
                    }
                }
            }
            LayoutQueryRequest::Focus { node, result } => {
                *result = self.Output().and_then(|output| output.Node(node))
                    .map(|node| node.FocusNavigationFacts());
            }
            LayoutQueryRequest::ReadingFlowNodes { node, result } => {
                *result = self.Output().and_then(|output| output.Node(node))
                    .map_or_else(Vec::new, |node| node.ReadingFlowNodes());
            }
        }
    }

    #[inline]
    fn Output(&self) -> Option<LayoutOutput<'_>> {
        self.engine.Output()
    }
    #[inline]
    fn DevicePixelRatio(&self) -> f64 {
        self.engine.FrameState().device_pixel_ratio
    }
    #[inline]
    fn LayoutSize(&self) -> (Size, Option<ViewportGeometry>) {
        let state = self.engine.FrameState();
        (state.available_size, state.viewport)
    }
    #[inline]
    fn Canvases(&self) -> &[CanvasPaintResource] {
        &self.engine.FrameState().canvases
    }
    #[inline]
    fn Images(&self) -> &[PaintImage] {
        &self.engine.FrameState().images
    }
    #[inline]
    fn LayoutZoomFactor(&self) -> f64 {
        self.engine.LayoutZoomFactor()
    }
    #[inline]
    fn HasCompletedLayoutForHitTest(&self) -> bool {
        self.engine.HasCompletedLayoutForHitTest()
    }
    #[inline]
    fn CurrentLayoutNode(&self, id: u64) -> Option<LayoutNode<'_>> {
        self.engine.CurrentLayoutNode(id)
    }
    #[inline]
    fn HasEffectiveAppearance(&self, id: u64) -> bool {
        self.engine.HasEffectiveAppearance(id)
    }
    #[inline]
    fn ContainerQuerySizes(&self) -> Vec<ContainerQuerySizeSnapshot> {
        self.engine.ContainerQuerySizes()
    }
    #[inline]
    fn ComputeIntersectionGeometryForNode(
        &self,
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
    #[inline]
    fn AbsoluteLayoutSelectionBounds(&self) -> gfx::Rect {
        self.engine
            .SelectionEngine()
            .map_or_else(Default::default, |(engine, pass)| {
                engine.AbsoluteLayoutSelectionBounds(pass)
            })
    }
    #[inline]
    fn PageScaleGeometry(&self) -> Option<NativePageScaleGeometry> {
        layout_base::layout_engine::LayoutGeometry::PageScaleGeometry(&self.engine)
    }
    #[inline]
    fn TextControlValueWithHardLineBreaks(&self, inner_editor: u64) -> Option<Rc<[u16]>> {
        layout_base::layout_engine::LayoutGeometry::TextControlValueWithHardLineBreaks(
            &self.engine,
            inner_editor,
        )
    }
    #[inline]
    fn LayoutViewportLogicalScrollArea(&self) -> Option<NativeLogicalScrollArea> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.LayoutViewportLogicalScrollArea(pass)
    }
    #[inline]
    fn WheelScrollableAreaTraversal(
        &self,
        target_node_id: u64,
    ) -> NativeWheelScrollableAreaTraversal {
        layout_base::layout_engine::LayoutGeometry::WheelScrollableAreaTraversal(
            &self.engine,
            target_node_id,
        )
    }
    #[inline]
    fn CompositorScrollArea(
        &self,
        expected: CompositorElementId,
    ) -> Option<NativeCompositorScrollArea> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.CompositorScrollArea(pass, expected)
    }
    #[inline]
    fn PendingCustomScrollbarStyleRequests(
        &self,
    ) -> Vec<layout_base::engine::scroll::custom_scrollbar_style::CustomScrollbarStyleRequest> {
        self.engine.PendingCustomScrollbarStyleRequests()
    }
    #[inline]
    fn CompositorScrollbarOwner(&self, expected: CompositorElementId) -> Option<u64> {
        let (engine, pass) = self.engine.ScrollEngine()?;
        engine.CompositorScrollbarOwner(pass, expected)
    }
}
