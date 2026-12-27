//! LayoutView::HitTest's prepared resident query built from one borrowed
//! [`FrameView`]: the generalisation of the embedder's former per-frame
//! `QueryFrame` assembly. The view lends the Document, the LayoutView's
//! resident output and fragments, the Page's PaintLayers, the platform path
//! services and the frame tree (for LayoutEmbeddedContent's child frames);
//! the query lives only inside the caller's closure.
use super::pointer_hit_test::{
    FramePointerFrame, InteractionTextSettings, PointerGeometryError, PointerHit,
    PreparedPointerHitTest,
};
use crate::frame_host::FrameHostBinding;
use foundation::{LayoutUnit, PhysicalSize, TouchAction};
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_hit_testing::core::layout::hit_test_result::HitTestNode;
use interaction_hit_testing::core::page::touch_adjustment::{self, TouchAdjustmentCandidateType};
use interaction_hit_testing::frame::{
    FrameTreeChildFrames, FrameView, FrameViewError, LifecycleTarget,
};
use layout::result::PaintFragmentCursor;
use std::rc::Rc;

/// LayoutView::HitTest over `view`'s resident owners (the caller ran the
/// `LifecycleTarget::PrePaintClean` barrier first, outside the view).
/// `text_settings` are the Page's Settings::GetEditingBehaviorType and UI
/// locale (touch adjustment's context-menu candidates read them).
pub fn WithPreparedHitTest<T>(
    view: &FrameView<'_>,
    text_settings: Option<&InteractionTextSettings>,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    let output = view.LayoutOutput().ok_or(PointerGeometryError::NoLayout)?;
    let retained = view.LayoutResult().ok_or(PointerGeometryError::NoLayout)?;
    // LayoutSVGShape::NodeAtPoint reads the SVG paint servers and filter
    // resources of the resident tree (SVGResources::GetClient); hold the
    // resource-tree lease for the whole query, as Paint does.
    let _svg_resources = view.layout.Pointer().SVGResourceQueryScope();
    let fragments = PaintFragmentCursor::TryFromHandle(retained.Handle())
        .ok_or(PointerGeometryError::NoLayout)?;
    let child_frames = FrameTreeChildFrames { tree: view.tree };
    let query = PreparedPointerHitTest {
        document: view.document,
        frame_size: view.view.physical_size,
        layout: output,
        fragments,
        paint: view.paint,
        paths: view.paths,
        child_frames: &child_frames,
        viewport: view,
        text_settings,
        native_paths: view.native_paths.clone(),
        editing_positions: view.editing_positions.clone(),
    };
    Ok(read(&query))
}

/// A FrameHost failure as the pointer geometry reports it.
fn GeometryError(error: FrameViewError) -> PointerGeometryError {
    match error {
        FrameViewError::Detached => PointerGeometryError::Detached,
        FrameViewError::Busy | FrameViewError::NoLayout | FrameViewError::Lifecycle => {
            PointerGeometryError::NoLayout
        }
    }
}

/// LocalFrameView's hit-test entry points as EventHandler's managers and the
/// selection reach them (event_handler.cc HitTestResultAtLocation,
/// pointer_event_manager.cc touch adjustment, touch_action_util.cc): each
/// query runs the PrePaintClean barrier through the frame's FrameHost when
/// LayoutView::HitTest would, then reads one `FrameView` and releases it
/// before dispatch can reenter script or layout.
#[derive(Clone)]
pub struct FramePointerGeometry {
    /// The frame and its tree's FrameHost.
    pub host: FrameHostBinding,
    /// Settings::GetEditingBehaviorType and the UI locale (ChromeClient),
    /// read by touch adjustment's context-menu candidates.
    pub text_settings: Option<InteractionTextSettings>,
}

#[allow(non_snake_case)]
impl FramePointerGeometry {
    pub fn new(host: FrameHostBinding, text_settings: Option<InteractionTextSettings>) -> Self {
        Self {
            host,
            text_settings,
        }
    }
    /// LayoutView::HitTestNoLifecycleUpdate's prepared query over the
    /// frame's view.
    fn Query<T>(
        &self,
        read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        self.host
            .ReadView(|view| WithPreparedHitTest(view, self.text_settings.as_ref(), read))
            .map_err(GeometryError)?
    }
    /// LayoutView::HitTest: the PrePaintClean barrier, then the query.
    fn PreparedQuery<T>(
        &self,
        read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        self.PrepareLifecycleExceptPaint()?;
        self.Query(read)
    }
    /// LocalFrameView::UpdateLifecycleToPrePaintClean of the local root.
    pub fn PrepareLifecycleExceptPaint(&self) -> Result<(), PointerGeometryError> {
        self.host
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(GeometryError)
    }
    /// LayoutView::HitTestNoLifecycleUpdate over the already prepared
    /// resident owners. This call must not run the lifecycle.
    pub fn EventHandlerHitTestNoLifecycleUpdate(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.Query(|query| query.HitTestInLocalFrame(location, request_bits))?
            .map_err(PointerGeometryError::Resident)
    }
    pub fn EventHandlerHitTestNode(&self, node: u64) -> Result<Option<HitTestNode>, PointerGeometryError> {
        self.Query(|query| query.EventHandlerHitTestNode(node))
    }
    pub fn EventHandlerAbsoluteToLocalPoint(
        &self,
        node: u64,
        location: &HitTestLocation,
    ) -> Result<HitTestLocation, PointerGeometryError> {
        self.Query(|query| query.EventHandlerAbsoluteToLocalPoint(node, location))
    }
    /// Element::GetLayoutBox() of `node` with the box reads SpinButtonElement::
    /// CalculateUpDownStateByMouseLocation makes (spin_button_element.cc:
    /// 229-241): the rounded local point of `absolute` and the box's
    /// StitchedSize, over the resident layout without a lifecycle update.
    /// None when `node` has no LayoutBox.
    pub fn LayoutBoxLocalPointAndStitchedSize(
        &self,
        node: u64,
        absolute: gfx::PointF,
    ) -> Result<Option<(gfx::Point, PhysicalSize)>, PointerGeometryError> {
        self.Query(|query| {
            query
                .layout
                .Node(node)
                .and_then(|node| node.LayoutBoxLocalPointAndStitchedSize(absolute))
        })
    }
    pub fn InteractionTextSettings(&self) -> Option<InteractionTextSettings> {
        self.text_settings.clone()
    }
    /// Element::ChildrenOrSiblingsAffectedByActive / ByHover.
    pub fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool {
        self.host
            .ReadView(|view| view.ChildrenOrSiblingsAffectedByActiveOrHover(node))
            .unwrap_or(false)
    }
    /// EventHandler's hit test: the local root's hit-tests into child frame
    /// content and forwards to the hit child frame (event_handler.cc); a
    /// child frame's own queries stay in that frame.
    pub fn HitTest(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.PrepareLifecycleExceptPaint()?;
        self.host
            .ReadView(|view| {
                let main = view.IsMainFrame();
                WithPreparedHitTest(view, self.text_settings.as_ref(), |query| {
                    if main {
                        query.HitTest(location, request_bits)
                    } else {
                        query.HitTestInLocalFrame(location, request_bits)
                    }
                })
            })
            .map_err(GeometryError)??
            .map_err(PointerGeometryError::Resident)
    }
    pub fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.PreparedQuery(|query| query.HitTestInLocalFrame(location, request_bits))?
            .map_err(PointerGeometryError::Resident)
    }
    pub fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.PreparedQuery(|query| query.HitTestAdjustmentRect(point, size))?
            .map_err(PointerGeometryError::Resident)
    }
    pub fn BestTouchAdjustment(
        &self,
        kind: TouchAdjustmentCandidateType,
        hit: &PointerHit,
        facts: &FramePointerFrame<'_, '_>,
    ) -> Result<Option<(u64, gfx::Point)>, PointerGeometryError> {
        self.PreparedQuery(|query| query.BestTouchAdjustment(kind, hit, facts))?
    }
    /// touch_action_util.cc ComputeEffectiveTouchAction.
    pub fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction {
        self.PreparedQuery(|query| query.EffectiveTouchAction(node, stylus))
            .unwrap_or(TouchAction::kAuto)
    }
    /// LocalFrame::DevicePixelRatio (Layout's FrameEnvironment).
    pub fn DeviceScaleFactor(&self) -> f32 {
        self.host
            .ReadView(|view| view.DeviceScaleFactor())
            .unwrap_or(1.0)
    }
    /// VisualViewport::Scale.
    pub fn PageScaleFactor(&self) -> f32 {
        self.host
            .ReadView(|view| view.PageScaleFactor())
            .unwrap_or(1.0)
    }
    /// touch_adjustment.cc GetHitTestRectForAdjustment.
    pub fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> PhysicalSize {
        touch_adjustment::GetHitTestRectForAdjustment(
            PhysicalSize::new(
                LayoutUnit::from_f64(width as f64),
                LayoutUnit::from_f64(height as f64),
            ),
            self.DeviceScaleFactor(),
            1.0,
            self.PageScaleFactor(),
        )
    }
}

impl crate::frame::FrameUnits {
    /// The frame's hit-test entry points over its bound FrameHost, with the
    /// Page's Settings::GetEditingBehaviorType and UI locale its view lends
    /// (`PageViewState::text_settings`); None until the FrameHost is bound.
    pub(crate) fn PointerGeometry(&self) -> Option<Rc<FramePointerGeometry>> {
        let host = self.frame_host.borrow().clone()?;
        let text_settings = host
            .ReadView(|view| view.page.text_settings.clone())
            .ok()
            .flatten();
        Some(Rc::new(FramePointerGeometry::new(host, text_settings)))
    }
}
