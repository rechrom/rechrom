//! LayoutView::HitTest over one borrowed FrameView. The caller admits
//! the lifecycle update before opening the view. Pointer, selection and
//! page queries share the same paint, DOM and child-frame owners.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/layout/layout_view.cc:160-231, core/input/event_handler.cc:444-447.

use crate::core::page::touch_adjustment::{
    TouchAdjustmentCandidateType, TouchAdjustmentContext, TouchAdjustmentQuery,
};
use crate::{
    core::dom::node::ResidentCursorCapability,
    frame::{FrameView, FrameViewError},
    resident::{child_frame_query::PreparedLocalChildFrameQueries, dom_nodes::ResidentDOMNodes},
};
use crate::{
    core::layout::{
        hit_test_location::HitTestLocation,
        hit_test_request::RequestType,
        hit_test_result::{HitTestNode, HitTestResult, HitTestResultRequest},
    },
    resident::{
        query_services::{ResidentQueryError, ResidentQueryServices, ResidentQueryViewport},
        traversal::HitTestEngines,
        ResidentLayer,
    },
};
use foundation::{LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize, TouchAction};
use layout::result::LayoutOutput;
use layout::result::PaintFragmentCursor;

pub type PointerHitResult = HitTestResult<'static, ()>;
pub struct PointerHit {
    pub location: HitTestLocation,
    pub result: PointerHitResult,
}
#[derive(Clone, Copy, Debug)]
pub enum PointerGeometryError {
    Detached,
    NoLayout,
    Resident(ResidentQueryError),
    MissingTextSettings,
}
impl From<FrameViewError> for PointerGeometryError {
    fn from(error: FrameViewError) -> Self {
        match error {
            FrameViewError::Detached => Self::Detached,
            FrameViewError::Busy | FrameViewError::NoLayout | FrameViewError::Lifecycle => Self::NoLayout,
        }
    }
}

/// LayoutView::HitTest over `view`'s resident owners (the caller ran the
/// `LifecycleTarget::PrePaintClean` barrier first, outside the view).
pub fn WithPreparedHitTest<T>(
    view: &FrameView<'_>,
    traversal: Option<&HitTestEngines>,
    read: impl FnOnce(&PreparedHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    view.WithHitTestGeometry(|output, fragments, child_frames| {
        let query = PreparedHitTest {
            traversal,
            view,
            layout: output,
            fragments,
            child_frames,
        };
        read(&query)
    })
    .ok_or(PointerGeometryError::NoLayout)
}

pub struct PreparedHitTest<'a> {
    traversal: Option<&'a HitTestEngines>,
    view: &'a FrameView<'a>,
    layout: LayoutOutput<'a>,
    fragments: PaintFragmentCursor<'a>,
    child_frames: &'a dyn PreparedLocalChildFrameQueries,
}
impl<'a> PreparedHitTest<'a> {
    /// spin_button_element.cc:229-241, over the same prepared frame.
    pub fn LayoutBoxLocalPointAndStitchedSize(
        &self, node: u64, absolute: gfx::PointF,
    ) -> Option<(gfx::Point, PhysicalSize)> {
        self.layout.Node(node)?.LayoutBoxLocalPointAndStitchedSize(absolute)
    }

    /// Only a hit that resolves nodes needs retained per-Document services.
    pub fn Nodes(&self) -> ResidentDOMNodes<'a> {
        ResidentDOMNodes::new(
            self.view.document.clone(),
            self.child_frames,
            self.view.editing_positions.clone(),
            self.view.native_paths.clone(),
        )
    }

    /// event_handler.cc:2654-2657. Resolve the retained Node and its
    /// coordinates in one view. A live target without a LayoutObject keeps
    /// the document point. A target from a different Document is not a hit.
    pub fn CapturedHit(
        &self,
        node: dom::Node,
        point: PhysicalOffset,
    ) -> Option<(HitTestNode, PhysicalOffset)> {
        node.Index(self.view.dom.GetDocument())?;
        let hit = HitTestNode::ForNode(self.Nodes().Context(), node);
        let local = self
            .layout
            .Node(node.Id())
            .map_or(point, |layout| layout.AbsoluteToLocalPoint(&point));
        Some((hit, local))
    }
    /// The point is already in root-frame LayoutUnit coordinates, as produced
    /// by TransformWebPointerEvent. Only a main-frame query enters embedded
    /// content. Explicit local-frame requests stay local even at the root.
    pub fn HitTest(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, ResidentQueryError> {
        let bits = if self.view.IsMainFrame() {
            request_bits | RequestType::kAllowChildFrameContent as u32
        } else {
            request_bits
        };
        self.HitTestInLocalFrame(location, bits)
    }
    /// LayoutView point queries stay in their originating frame. EventHandler
    /// pointer routing separately enables kAllowChildFrameContent above.
    pub fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, ResidentQueryError> {
        self.Traverse(location, request_bits, &self.Nodes(), self.view, None)
    }
    /// LayoutView::HitTestNoLifecycleUpdate. Page queries also validate
    /// the root against PrePaint's committed fragment before walking.
    fn Traverse(
        &self,
        location: HitTestLocation,
        request_bits: u32,
        nodes: &ResidentDOMNodes<'_>,
        viewport: &dyn ResidentQueryViewport,
        expected_root: Option<usize>,
    ) -> Result<PointerHit, ResidentQueryError> {
        let request = HitTestResultRequest::<()>::new(request_bits, None);
        let mut result = PointerHitResult::new(&request, &location);
        // Without hit testing, the frame still lends geometry (e.g. for
        // keyboard selection), but pointer requests have no hit target.
        let Some(traversal) = self.traversal else {
            return Ok(PointerHit { location, result });
        };
        // Commit the stacking order and validate the root once. Child
        // LayoutViews validate their own revisions before using their cache.
        let order = self
            .view
            .paint
            .ResidentLayerOrder(
                self.fragments,
                paint::queries::ResidentLayerSelection {
                    negative_z: true,
                    normal_flow: true,
                    positive_z: true,
                },
                true,
            )
            .ok_or(ResidentQueryError::MissingLayerOrder)?;
        drop(order);
        let services = ResidentQueryServices::new(
            traversal,
            self.view.paint,
            self.fragments,
            nodes,
            viewport,
            self.view.paths,
        );
        let layer = ResidentLayer::new(self.view.paint, self.fragments, self.fragments, &services)
            .ok_or(ResidentQueryError::MissingRootPaintLayer)?;
        if expected_root.is_some_and(|id| id != layer.resident.Identity()) {
            return Err(ResidentQueryError::LayerIdentityMismatch);
        }
        let area = PhysicalRect::new(PhysicalOffset::default(), self.view.view.physical_size);
        layer.HitTest(&location, &mut result, &area)?;
        // EventHandler::HitTestResultAtLocation runs
        // LayoutView::HitTestNoLifecycleUpdate (event_handler.cc:444-447,
        // layout_view.cc:160-231), whose scrollbar step names the scrollbar's
        // owner as the inner node: a press on the root scrollbar targets
        // <html>, so DOM pointer and mouse events still dispatch.
        if let Some(scrollbar) = result.GetScrollbar().cloned() {
            crate::core::layout::layout_view::SetScrollbarOwnerAsInnerNode(
                &mut result,
                services.ScrollbarNode(&scrollbar),
            );
        }
        if let Some(error) = services.QueryError() {
            return Err(error);
        }
        Ok(PointerHit { location, result })
    }
    // Source pointer_event_manager.cc:516-522.
    pub fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, ResidentQueryError> {
        let point = PhysicalOffset::new(
            LayoutUnit::FromDoubleRound(point.x() as f64),
            LayoutUnit::FromDoubleRound(point.y() as f64),
        );
        let rect = PhysicalRect::new(
            PhysicalOffset::new(point.left - size.width / 2, point.top - size.height / 2),
            size,
        );
        self.HitTestInLocalFrame(
            HitTestLocation::FromPhysicalRect(rect),
            RequestType::kTouchEvent as u32
                | RequestType::kReadOnly as u32
                | RequestType::kActive as u32
                | RequestType::kListBased as u32,
        )
    }
    /// EventHandler::BestNodeForHitTestResult (event_handler.cc:1826-1867).
    /// The contact geometry and the ordered node set belong to the same hit.
    pub fn BestTouchAdjustment(
        &self,
        context: &dyn TouchAdjustmentContext<Node = dom::Node>,
        kind: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &PointerHitResult,
    ) -> Option<(dom::Node, gfx::Point)> {
        let engines = self.traversal?;
        engines
            .touch
            .FindBestTouchAdjustmentCandidate(&TouchAdjustmentQuery {
                context,
                kind,
                hotspot: self
                    .view
                    .LocalFramePointToRootFrame(location.RoundedPoint()),
                touch: self
                    .view
                    .LocalFrameRectToRootFrame(location.ToEnclosingRect()),
                nodes: &result.ListBasedTestResult(),
            })
    }

    // Source touch_action_util.cc:14-59.
    pub fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction {
        let Some(node) = self.layout.Node(node) else {
            return TouchAction::kAuto;
        };
        let (mut action, _, _) = node.PointerTouchActionFacts();
        if action & TouchAction::kPanX != TouchAction::kNone
            && node.PointerHasHorizontallyScrollableAncestor()
        {
            action |= TouchAction::kInternalPanXScrolls;
        }
        if action & TouchAction::kPan != TouchAction::kNone
            && (!stylus || action & TouchAction::kPan != TouchAction::kPan)
        {
            action |= TouchAction::kInternalNotWritable;
        }
        action
    }
}

/// A resident query requires the translated source owners. A missing owner is
/// reported explicitly and never falls through to compatibility hit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentCursorError {
    PrePaintNotReady,
    MissingSourceLayer,
    MissingSourceCursor,
    LayerIdentityMismatch,
    HitTest(ResidentQueryError),
    MissingScrollOwner,
    MissingFrameGeometry,
    MissingHostCursorMetrics,
    Unsupported(ResidentCursorCapability),
}

/// The root frame of a resident query has no VisualViewport area, matching
/// the PageScrollFrameState its ScrollManager uses.
struct RootFrameViewport;
impl crate::resident::query_services::ResidentQueryViewport for RootFrameViewport {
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

impl PreparedHitTest<'_> {
    // Widget queries use the root viewport. The point has already been
    // converted by WebFrameWidgetImpl::CoreHitTestResultAt.
    fn ReadOnlyAt(
        &self,
        location: HitTestLocation,
        flags: u32,
    ) -> Result<PointerHitResult, ResidentCursorError> {
        if !self.view.IsPrePaintClean() {
            return Err(ResidentCursorError::PrePaintNotReady);
        }
        let root = self
            .view
            .paint
            .ResidentHitTest(self.fragments)
            .ok_or(ResidentCursorError::PrePaintNotReady)?;
        let nodes = self.Nodes();
        let hit = self
            .Traverse(
                location,
                RequestType::kReadOnly as u32 | flags,
                &nodes,
                &RootFrameViewport,
                Some(root.Identity()),
            )
            .map_err(|error| match error {
                ResidentQueryError::MissingRootPaintLayer
                | ResidentQueryError::MissingLayerOrder => ResidentCursorError::PrePaintNotReady,
                ResidentQueryError::LayerIdentityMismatch => {
                    ResidentCursorError::LayerIdentityMismatch
                }
                other => ResidentCursorError::HitTest(other),
            })?;
        nodes
            .CheckQuery()
            .map_err(ResidentCursorError::Unsupported)?;
        Ok(hit.result)
    }

    pub fn CSSLocation(&self, point: layout::values::Offset) -> HitTestLocation {
        HitTestLocation::FromPhysicalOffset(CSSPoint(self.fragments, point))
    }

    pub fn ReadOnlyPoint(
        &self,
        point: layout::values::Offset,
        flags: u32,
    ) -> Result<PointerHitResult, ResidentCursorError> {
        self.ReadOnlyAt(self.CSSLocation(point), flags)
    }

    /// WebFrameWidgetImpl::GetScrollableContainerIdAt, cc:4434-4437.
    /// Both scroll entry points reach the hit Document's scroll chain.
    pub fn ScrollContainer(
        &self,
        location: HitTestLocation,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
        let point = *location.Point();
        let result = self.ReadOnlyAt(location, RequestType::kAllowChildFrameContent as u32)?;
        let Some(node) = result.InnerNode() else {
            return Ok(None);
        };
        let selected = self
            .view
            .ReadNodeOwner(node, |owner, _| {
                owner
                    .LayoutOutput()?
                    .WheelScrollableAreaTraversal(node.Id())
                    .next()
                    .map(|area| area.GetScrollElementId())
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?
            .flatten();
        if std::env::var_os("RECHROM_DIAG_INPUT_HIT_TEST").is_some() {
            eprintln!(
                "interaction-scroll-query point={point:?} target={node:?} selected={selected:?}"
            );
        }
        Ok(selected)
    }

    /// WebFrameWidgetImpl::ComputeBlockBound (web_frame_widget_impl.cc:616-651).
    /// Find the enclosing block in the hit Document, then map its absolute
    /// bounds through the owning LocalFrameView to the local root.
    pub fn BlockBounds(&self, location: HitTestLocation) -> Result<gfx::Rect, ResidentCursorError> {
        let mut result = self.ReadOnlyAt(
            location,
            RequestType::kAllowChildFrameContent as u32 | RequestType::kActive as u32,
        )?;
        result.SetToShadowHostIfInUAShadowRoot();
        let Some(node) = result.InnerNodeOrImageMapImage() else {
            return Ok(gfx::Rect::default());
        };
        drop(result);
        let bounds = self
            .view
            .ReadNodeOwner(&node, |owner, index| {
                let layout = owner.LayoutOutput()?;
                let mut current = owner.dom.GetDocument().LiveNodeAt(index);
                loop {
                    if let Some((false, rect)) = layout.BlockZoomBoundsForNode(current.Id()) {
                        return Some(owner.ConvertToRootFrameIntRect(rect));
                    }
                    current = current.LayoutTreeBuilderParent()?;
                }
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?;
        Ok(bounds.flatten().unwrap_or_default())
    }
}
