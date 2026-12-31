//! FrameHost lifecycle and input policy for pointer queries.
//! The resident hit-test traversal is shared with FrameSelection.

use super::pointer_hit_test::{
    InteractionTextSettings, PointerGeometryError, PointerHit, PointerHitResult,
};
use crate::frame_host::FrameHostBinding;
use foundation::{LayoutUnit, PhysicalOffset, PhysicalSize, TouchAction};
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_hit_testing::core::layout::hit_test_result::HitTestNode;
use interaction_hit_testing::core::page::touch_adjustment::TouchAdjustmentCandidateType;
use interaction_hit_testing::frame::LifecycleTarget;
use interaction_hit_testing::prepared::{PreparedHitTest, WithPreparedHitTest};
use interaction_hit_testing::HitTestEngines;
use std::rc::Rc;

/// LocalFrameView's hit-test entry points as EventHandler's managers and the
/// selection reach them (event_handler.cc HitTestResultAtLocation,
/// pointer_event_manager.cc touch adjustment, touch_action_util.cc): each
/// query runs the PrePaintClean barrier through the frame's FrameHost when
/// LayoutView::HitTest would, then reads one `FrameView` and releases it
/// before dispatch can reenter script or layout.
#[derive(Clone)]
pub struct FramePointerGeometry {
    traversal: Option<Rc<HitTestEngines>>,
    /// The frame and its tree's FrameHost.
    pub host: FrameHostBinding,
    /// Settings::GetEditingBehaviorType and the UI locale (ChromeClient),
    /// read by touch adjustment's context-menu candidates.
    pub text_settings: Option<InteractionTextSettings>,
}

#[allow(non_snake_case)]
impl FramePointerGeometry {
    pub fn new(
        host: FrameHostBinding,
        text_settings: Option<InteractionTextSettings>,
        traversal: Option<Rc<HitTestEngines>>,
    ) -> Self {
        Self {
            traversal,
            host,
            text_settings,
        }
    }
    /// EventHandler retains a LocalFrame while its host and traversal
    /// still belong to the same binding.
    pub(crate) fn SameBinding(&self, other: &Self) -> bool {
        self.host.frame == other.host.frame
            && Rc::ptr_eq(&self.host.host, &other.host.host)
            && match (&self.traversal, &other.traversal) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
    /// LayoutView::HitTestNoLifecycleUpdate's prepared query over the
    /// frame's view.
    fn Query<T>(
        &self,
        read: impl FnOnce(&PreparedHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        self.host
            .ReadView(|view| WithPreparedHitTest(view, self.traversal.as_deref(), read))
            .map_err(PointerGeometryError::from)?
    }
    /// LayoutView::HitTest: the PrePaintClean barrier, then the query.
    fn PreparedQuery<T>(
        &self,
        read: impl FnOnce(&PreparedHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        self.PrepareLifecycleExceptPaint()?;
        self.Query(read)
    }
    /// LocalFrameView::UpdateLifecycleToPrePaintClean of the local root.
    pub fn PrepareLifecycleExceptPaint(&self) -> Result<(), PointerGeometryError> {
        self.host
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(PointerGeometryError::from)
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
    pub fn CapturedHit(
        &self,
        node: dom::Node,
        point: PhysicalOffset,
    ) -> Result<Option<(HitTestNode, PhysicalOffset)>, PointerGeometryError> {
        self.Query(|query| query.CapturedHit(node, point))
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
    /// EventHandler's hit test: the local root's hit-tests into child frame
    /// content and forwards to the hit child frame (event_handler.cc); a
    /// child frame's own queries stay in that frame.
    pub fn HitTest(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.PreparedQuery(|query| query.HitTest(location, request_bits))?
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
        location: &HitTestLocation,
        result: &PointerHitResult,
        facts: &dyn interaction_hit_testing::ITouchAdjustmentClient,
    ) -> Result<Option<(dom::Node, gfx::Point)>, PointerGeometryError> {
        let Some(engines) = self.traversal.as_deref() else {
            return Ok(None);
        };
        self.PrepareLifecycleExceptPaint()?;
        self.host
            .ReadView(|view| {
                interaction_hit_testing::BestTouchAdjustment(
                    view,
                    engines,
                    self.text_settings.as_ref(),
                    kind,
                    location,
                    result,
                    facts,
                )
            })
            .map_err(PointerGeometryError::from)?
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
        let Some(engines) = &self.traversal else {
            return PhysicalSize::default();
        };
        let (device, page) = self
            .host
            .ReadView(|view| (view.DeviceScaleFactor(), view.PageScaleFactor()))
            .unwrap_or((1.0, 1.0));
        engines.touch.GetHitTestRectForAdjustment(
            PhysicalSize::new(LayoutUnit::from_f32(width), LayoutUnit::from_f32(height)),
            device,
            1.0,
            page,
        )
    }
}

impl crate::frame::FrameUnits {
    pub(crate) fn HitTestTraversal(&self) -> Option<Rc<HitTestEngines>> {
        self.components
            .hit_testing
            .as_ref()
            .map(|engine| engine.Traversal().clone())
    }

    /// EventHandler and widget queries do not read editing preferences.
    pub(crate) fn EventHandlerGeometry(&self, host: FrameHostBinding) -> FramePointerGeometry {
        FramePointerGeometry::new(host, None, self.HitTestTraversal())
    }

    /// The frame's hit-test entry points over its bound FrameHost, with the
    /// Page's Settings::GetEditingBehaviorType and UI locale its view lends
    /// (`PageViewState::text_settings`); None until the FrameHost is bound.
    pub(crate) fn PointerGeometry(&self) -> Option<FramePointerGeometry> {
        let host = self.frame_host.borrow().clone()?;
        let text_settings = host
            .ReadView(|view| view.page.text_settings.clone())
            .ok()
            .flatten();
        Some(FramePointerGeometry::new(
            host,
            text_settings,
            self.HitTestTraversal(),
        ))
    }
}
