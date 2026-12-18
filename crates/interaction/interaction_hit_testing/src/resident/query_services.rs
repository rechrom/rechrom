//! Borrowed production services for the translated PaintLayer/fragment walk.
//! Algorithms remain with their source owners; an unavailable virtual port
//! invalidates the entire query before its tentative result can be published.
use super::*;
use crate::core::layout::native_hit_test::{NativeHitTestRequiredPort, NativeHitTestResult};
use foundation::layout_hit_test::LayoutHitTestKind as Kind;
use ::layout::values::OverflowControlHit;
use ::layout::result::NativeHitTestCursor;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentQueryError {
    Native(NativeHitTestRequiredPort),
    ClipPath,
    OverflowControl,
    TextCombine,
    Geometry(ResidentCursorGeometryError),
    MissingLayerOrder,
    MissingRootPaintLayer,
    MissingReplacedPaintLayer,
}

/// DOM supplies identities and transition participation from its live owners.
pub use super::dom_nodes::ResidentDOMNodes;
// Kept: embedder service; the Page (browser) owns the viewport geometry.
pub trait ResidentQueryViewport {
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point;
    fn LocalFramePointToRootFrame(&self, point: gfx::Point) -> gfx::Point {
        point
    }
    fn LocalFrameRectToRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        rect
    }
}

pub struct ResidentQueryServices<'a> {
    pub paint: PaintQuery<'a>,
    pub root: PaintFragmentCursor<'a>,
    pub nodes: &'a ResidentDOMNodes<'a>,
    pub viewport: &'a dyn ResidentQueryViewport,
    pub geometry: ResidentCursorGeometry<'a>,
    error: Cell<Option<ResidentQueryError>>,
}
impl<'a> ResidentQueryServices<'a> {
    pub fn new(
        paint: PaintQuery<'a>,
        root: PaintFragmentCursor<'a>,
        nodes: &'a ResidentDOMNodes<'a>,
        viewport: &'a dyn ResidentQueryViewport,
        paths: &'a dyn paint_shape::path_hit_test::PaintPathHitTestFactory,
    ) -> Self {
        Self {
            paint,
            root,
            nodes,
            viewport,
            geometry: ResidentCursorGeometry { paths },
            error: Cell::new(None),
        }
    }
    fn Reject(&self, error: ResidentQueryError) {
        if self.error.get().is_none() {
            self.error.set(Some(error));
        }
    }
    fn Result(&self, result: NativeHitTestResult) -> bool {
        result.unwrap_or_else(|error| {
            self.Reject(ResidentQueryError::Native(error));
            false
        })
    }
    fn Object<'b>(&self, cursor: PaintFragmentCursor<'b>) -> &'b LayoutObject {
        let object = match cursor.Cursor() {
            FragmentCursor::Physical { fragment, .. } => fragment.GetSelfOrContainerLayoutObject(),
            FragmentCursor::Inline { item, .. } => item.GetLayoutObject(),
        };
        unsafe { object.as_ref() }.expect("resident fragment retains LayoutObject")
    }
    fn Layer<'b>(&'b self, cursor: PaintFragmentCursor<'b>) -> Option<ResidentLayer<'b>> {
        ResidentLayer::new(self.paint, self.root, cursor, self)
    }
    fn Path(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
    ) -> Box<dyn PathHitTest + '_> {
        self.geometry
            .BorderShapeOuterPath(cursor, rect)
            .unwrap_or_else(|error| {
                self.Reject(ResidentQueryError::Geometry(error));
                Box::new(RejectedPath)
            })
    }
}
// A failed geometry operation is not a no-hit: QueryError prevents publication.
struct RejectedPath;
impl PathHitTest for RejectedPath {
    fn CountVerbs(&self) -> i32 {
        1
    }
    fn Intersects(&self, _: &gfx::QuadF) -> bool {
        false
    }
    fn Contains(&self, _: gfx::PointF) -> bool {
        false
    }
    fn IntersectsWithWindRule(&self, _: &gfx::QuadF, _: foundation::WindRule) -> bool {
        false
    }
    fn ContainsWithWindRule(&self, _: gfx::PointF, _: foundation::WindRule) -> bool {
        false
    }
}
// The resident hit-test ports the fragment and layer projections read.
impl ResidentQueryServices<'_> {
    pub fn RecordNativeHitTestResult(&self, result: NativeHitTestResult) -> bool {
        self.Result(result)
    }
    pub fn NativeClipPathHitTest(
        &self,
        source: NativeHitTestCursor<'_>,
        location: &HitTestLocation,
    ) -> bool {
        let geometry = super::svg_clip::ResidentClipGeometry {
            source,
            root: self.root,
            services: self,
        };
        paint::queries::clip_path_clipper::HitTest(&geometry, location, self.geometry.paths).unwrap_or_else(
            |_| {
                self.Reject(ResidentQueryError::ClipPath);
                false
            },
        )
    }
    pub fn SvgForeignObjectLayerHitTest(
        &self,
        source: NativeHitTestCursor<'_>,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
    ) -> NativeHitTestResult {
        let cursor = self.root.ForPaintObject(source.PaintIdentity()).ok_or(
            NativeHitTestRequiredPort::MissingPaintFragment {
                layout_identity: source.Identity(),
            },
        )?;
        let layer = self
            .Layer(cursor)
            .ok_or(NativeHitTestRequiredPort::SvgForeignObjectLayer {
                layout_identity: source.Identity(),
            })?;
        Ok(crate::core::paint::paint_layer_hit_test::HitTest(
            &layer,
            location,
            result,
            &PhysicalRect::from(foundation::InfiniteIntRect()),
        ))
    }
    pub fn EmbeddedChildFrameView(
        &self,
        owner: dom::Node,
    ) -> Result<
        crate::core::layout::layout_embedded_content_hit_test::ChildFrameView<'_>,
        NativeHitTestRequiredPort,
    > {
        self.nodes.EmbeddedChildFrameView(owner)
    }
    pub fn NewInlineHitTestRegion(
        &self,
    ) -> crate::core::layout::hit_test_result::HitTestRegion {
        crate::core::layout::hit_test_result::HitTestRegion(self.geometry.paths.new_region())
    }
    pub fn MayIntersect(
        &self,
        cursor: PaintFragmentCursor<'_>,
        result: &HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        let object = self.Object(cursor);
        let source = NativeHitTestCursor::ForObject(object);
        let port = match source.Kind() {
            Kind::Block
            | Kind::Replaced
            | Kind::Image
            | Kind::EmbeddedContent
            | Kind::TextControlSingleLine
            | Kind::TextControlMultiLine
            | Kind::Base
            | Kind::Hidden
            | Kind::Inline
            | Kind::SvgRoot
            | Kind::SvgShape
            | Kind::SvgText
            | Kind::SvgContainer
            | Kind::SvgViewportContainer => None,
            kind => Some(NativeHitTestRequiredPort::Special(kind)),
        };
        if let Some(port) = port {
            self.Reject(ResidentQueryError::Native(port));
            return false;
        }
        // PhysicalBoxFragment::MayIntersect only delegates for a LayoutBox.
        !object.IsBox() || native_dispatch::MayIntersect(source, result, location, offset)
    }
    pub fn ShouldPaintReplacedNormalFlowInline(&self, cursor: PaintFragmentCursor<'_>) -> bool {
        let object = self.Object(cursor);
        // BoxFragmentPainter asks this question for every self-painting inline
        // child before deciding whether it should be delegated to PaintLayer.
        // Most of those children are ordinary controls and deliberately have
        // no fragment-local resident layer node. Chromium's decision is made
        // from LayoutObject scalar facts; do not require a PaintLayer merely
        // to discover that the special replaced-inline path is disabled.
        ShouldPaintReplacedNormalFlowInlineLayout(
            ReplacedNormalFlowInlineFacts {
                svg_foreign_object: object.IsSVGForeignObject(),
                replaced_normal_flow_stacking_context: object
                    .IsReplacedNormalFlowStackingContext(object.StyleRef()),
                floating: object.IsFloating(),
                fragmented: object.IsFragmented(),
            },
            LayerHitTestFeatures {
                unbounded_element: foundation::RuntimeEnabledFeatures::UnboundedElementEnabled(),
                border_radius_for_stacking_context: foundation::RuntimeEnabledFeatures::HitTestBorderRadiusForStackingContextEnabled(),
                container_transform_for_preserve_3d: foundation::RuntimeEnabledFeatures::HitTestContainerTransformStateForPreserve3dEnabled(),
                stacking_context_is_not_stacked: foundation::RuntimeEnabledFeatures::StackingContextIsNotStackedEnabled(),
                replaced_normal_flow_stacking_inline_paint: foundation::RuntimeEnabledFeatures::ReplacedNormalFlowStackingInlinePaintEnabled(),
                canvas_draw_element: object.CanvasDrawElementEnabledForLayout(),
            },
        )
    }
    pub fn VisualOverflowRectIncludingFilters(&self, cursor: PaintFragmentCursor<'_>) -> PhysicalRect {
        NativeHitTestCursor::ForObject(self.Object(cursor)).VisualOverflowRectIncludingFilters()
    }
    pub fn ResolveNode(&self, id: u64) -> Option<HitTestNode> {
        let node = self.nodes.ResolveNode(id)?;
        Some(HitTestNode::ForNode(self.nodes.Context(), node, None))
    }
    /// LayoutObject::GetNode() of `object` as a hit node
    /// (layout_object.cc:4590-4600): the node is `object`'s own `node_`, so
    /// `object` is also the LayoutObject the hit came through.
    pub fn ResolveLayoutObject(&self, object: &LayoutObject) -> Option<HitTestNode> {
        let node = self.nodes.ResolveLayoutObject(object)?;
        let owner = foundation::Persistent::from_ptr(
            object as *const LayoutObject as *mut LayoutObject,
        );
        Some(HitTestNode::ForNode(self.nodes.Context(), node, Some(&owner)))
    }
    /// LayoutObject::NodeForHitTest() of `object` as a hit node
    /// (layout_object.cc:4547-4600).
    pub fn ResolveNodeForHitTest(&self, object: &LayoutObject) -> Option<HitTestNode> {
        crate::core::dom::node::NodeForHitTestObject(object)
            .and_then(|owner| self.ResolveLayoutObject(owner))
    }
    /// A live DOM node of this query's Document, with the LayoutObject
    /// attached for it (Node::GetLayoutObject).
    pub fn ResolveDOMNode(&self, node: dom::Node) -> Option<HitTestNode> {
        self.nodes.Context().Read(node, |_, _| ())?;
        Some(HitTestNode::ForNode(self.nodes.Context(), node, None))
    }
    pub fn DocumentElement(&self) -> Option<HitTestNode> {
        let node = self.nodes.DocumentElement()?;
        Some(HitTestNode::ForNode(self.nodes.Context(), node, None))
    }
    /// The node LayoutView::HitTestNoLifecycleUpdate names for a scrollbar
    /// hit (layout_view.cc:160-231): Scrollbar::GetScrollableArea()->
    /// GetLayoutBox()->GetNode(), with a Document node replaced by its
    /// documentElement. None is a real ownerless scrollbar.
    pub fn ScrollbarNode(
        &self,
        scrollbar: &crate::core::layout::hit_test_result::ScrollbarRef,
    ) -> Option<HitTestNode> {
        let owner = scrollbar.Owner();
        let scrollbar = unsafe { owner.Get().as_ref() }?;
        let area = unsafe { scrollbar.ScrollableArea().as_ref() }?;
        let box_ = unsafe { area.GetLayoutBox().as_ref() }?;
        // LayoutView::GetNode() is the Document (layout_view.cc constructs
        // it over the Document), so its scrollbars name the documentElement.
        if box_.IsLayoutView() {
            return self.DocumentElement();
        }
        // Scrollbar::GetLayoutBox()->GetNode(): the real node_.
        let node = box_.DOMNodeHandle()?;
        let is_document = self
            .nodes
            .Context()
            .Read(node, |document, index| document.LiveNodeAt(index).IsDocumentNode())
            .unwrap_or(false);
        if is_document {
            self.DocumentElement()
        } else {
            self.ResolveLayoutObject(box_)
        }
    }
    pub fn ObjectBoundingBox(&self, cursor: PaintFragmentCursor<'_>) -> gfx::RectF {
        self.Reject(ResidentQueryError::Native(
            NativeHitTestRequiredPort::Special(
                NativeHitTestCursor::ForObject(self.Object(cursor)).Kind(),
            ),
        ));
        gfx::RectF::default()
    }
    pub fn ContouredBorder(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
        inner: bool,
        sides: bool,
    ) -> Box<ContouredRectHitTest<'_>> {
        self.geometry.ContouredBorder(cursor, rect, inner, sides)
    }
    pub fn BorderShapeOuterPath(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
    ) -> Box<dyn PathHitTest + '_> {
        self.Path(cursor, rect)
    }
    pub fn ApplyFiltersToRect(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
    ) -> PhysicalRect {
        cursor
            .SelfOrContainerApplyFiltersToRect(&rect)
            .expect("filtered fragment has a box model owner")
    }
    pub fn TextCombineBounds(
        &self,
        cursor: PaintFragmentCursor<'_>,
        _: &ResidentFragmentItem<'_>,
        _: PhysicalOffset,
    ) -> Option<PhysicalRect> {
        if self.Object(cursor).IsLayoutTextCombine() {
            self.Reject(ResidentQueryError::TextCombine);
        }
        None
    }
    pub fn LegacyNodeAtPoint(
        &self,
        cursor: PaintFragmentCursor<'_>,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        self.Result(native_dispatch::LegacyNodeAtPoint(
            cursor, self, result, location, offset, phase,
        ))
    }
    pub fn LegacyHitTestAllPhases(
        &self,
        cursor: PaintFragmentCursor<'_>,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.Result(native_dispatch::LegacyHitTestAllPhases(
            cursor, self, result, location, offset,
        ))
    }
    pub fn HitTestReplacedNormalFlowInline(
        &self,
        cursor: PaintFragmentCursor<'_>,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
    ) -> bool {
        let Some(layer) = self.Layer(cursor) else {
            self.Reject(ResidentQueryError::MissingReplacedPaintLayer);
            return false;
        };
        crate::core::paint::paint_layer_hit_test::HitTestReplacedNormalFlowInline(
            &layer, result, location,
        )
    }
    pub fn HitTestOverflowControl(
        &self,
        cursor: PaintFragmentCursor<'_>,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        if !NativeHitTestCursor::ForObject(self.Object(cursor))
            .VisibleToHitTestRequest(result.GetHitTestRequest().IgnorePointerEventsNone())
        {
            return false;
        }
        let Some(area) = cursor.SelfOrContainerScrollableArea() else {
            return false;
        };
        // Source paint_layer_scrollable_area.cc:2243-2280. Preserve the
        // concrete source control owner instead of discarding its identity.
        match area
            .HitTestOverflowControls(&foundation::ToRoundedPoint(&(*location.Point() - offset)))
        {
            OverflowControlHit::None => return false,
            OverflowControlHit::Resizer => result.SetIsOverResizer(true),
            OverflowControlHit::Corner => result.SetIsOverScrollCorner(true),
            OverflowControlHit::Scrollbar(scrollbar) => {
                result.SetScrollbar(Some(std::rc::Rc::new(crate::core::layout::hit_test_result::Scrollbar::new(
                    foundation::Persistent::from_ptr(scrollbar),
                ))))
            }
        }
        // LayoutBox::HitTestOverflowControl (layout_box.cc): the box itself
        // is the hit (UpdateHitTestResult at the local point), and a list-based
        // request records it with an empty rect, so only a single-point
        // request stops here.
        let local_point = *location.Point() - offset;
        let node = self.ResolveNodeForHitTest(self.Object(cursor));
        if result.InnerNode().is_none() && node.is_some() {
            result.SetNodeAndPosition(node.clone(), local_point);
        }
        result.AddNodeToListBasedTestResult(node, location, &PhysicalRect::default())
            == crate::core::layout::hit_test_request::ListBasedHitTestBehavior::kStopHitTesting
    }
    pub fn HitTestCulledInline(
        &self,
        cursor: PaintFragmentCursor<'_>,
        parent: &LayoutObject,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        inline_cursor: InlineCursor<'_>,
    ) -> bool {
        self.Result(native_dispatch::HitTestCulledInline(
            cursor,
            self,
            parent,
            result,
            location,
            offset,
            inline_cursor,
        ))
    }
}
impl ResidentQueryServices<'_> {
    pub fn QueryError(&self) -> Option<ResidentQueryError> {
        self.error.get()
    }
    pub fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        self.viewport.RootFrameToVisualViewport(point)
    }
    pub fn ClipPathHitTest(&self, cursor: PaintFragmentCursor<'_>, location: &HitTestLocation) -> bool {
        self.NativeClipPathHitTest(
            NativeHitTestCursor::ForObject(self.Object(cursor)),
            location,
        )
    }
    pub fn TransitionFacts(&self, cursor: PaintFragmentCursor<'_>) -> (bool, bool) {
        self.nodes.TransitionFacts(cursor)
    }
    pub fn BorderShapePath(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
    ) -> Option<Box<dyn PathHitTest + '_>> {
        Some(self.Path(cursor, rect))
    }
}
