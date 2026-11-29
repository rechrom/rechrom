//! EventHandler gesture targeting leaves over the canonical per-frame owners.
//! Source: event_handler.cc:1706-1749,1826-1868,1875-2026,2146-2182.
//! EventHandler retains routing/order; resident touch adjustment borrows Layout
//! only inside its existing native query, never in the handler's stored members.
use super::*;
use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameRegistry;
use crate::core::input::{
    event_handler::gesture::UnboundedGestureTarget,
    touch_adjustment::{NodeRef as AdjustmentNode, TouchAdjustmentCandidateType},
};
use foundation::gfx;

/// EventHandler's gesture-targeting leaves for one frame, constructed once
/// with its EventHandler members; each call binds the input's turn.
pub struct PageGestureTargetingOperations {
    identity: Rc<()>,
    owners: ResidentCursorOwners,
    errors: InputErrors,
}
struct TargetingCall<'a, 'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    owners: &'a ResidentCursorOwners,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    errors: &'a InputErrors,
}
impl PageGestureTargetingOperations {
    pub(crate) fn new(identity: Rc<()>, owners: &ResidentCursorOwners) -> Self {
        Self {
            identity,
            owners: owners.clone(),
            errors: InputErrors::default(),
        }
    }
    pub(crate) fn Finish(&self) -> Result<(), PointerInputError> {
        self.errors.Finish()
    }
    fn Call<'a, 'scope>(&'a self, turn: &'a dyn PageEventHandlerFrameRegistry<'scope>) -> TargetingCall<'a, 'scope> {
        let services = FrameCallServices::Bind(turn, &self.identity);
        TargetingCall {
            dispatcher: services.dispatcher,
            owners: &self.owners,
            geometry: services.geometry,
            controls: services.controls,
            errors: &self.errors,
        }
    }
}
impl PageGestureTargetingOperations {
    pub fn SubframeForActiveUnboundedElement<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        _: gfx::PointF,
    ) -> Option<UnboundedGestureTarget<'scope>> {
        let c = self.Call(turn);
        // This source branch has no owner when the source runtime feature is
        // disabled. If enabled, expose the missing live overlay connection.
        if foundation::RuntimeEnabledFeatures::UnboundedElementEnabled() {
            c.errors.Fault(PointerInputError::SourceLeaf(
                "EventHandler::GetTargetSubframeForActiveUnboundedElement",
            ));
        }
        None
    }
    pub fn FindBestTouchAdjustmentCandidate<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        candidate: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &Hit,
    ) -> Option<(AdjustmentNode, gfx::Point)> {
        let c = self.Call(turn);
        if c.errors.Failed() {
            return None;
        }
        let query = c.dispatcher.WithPointerManager(
            c.owners,
            c.geometry.clone(),
            c.controls.clone(),
            |_, pointer| {
                let value = c
                    .geometry
                    .BestTouchAdjustment(
                        candidate,
                        &crate::hit_testing_unit::pointer_hit_test::PointerHit {
                            location: location.clone(),
                            result: result.clone(),
                        },
                        pointer,
                    )
                    .map_err(PointerInputError::Geometry)?;
                let Some((id, point)) = value else {
                    return Ok(None);
                };
                let node = result
                    .ListBasedTestResult()
                    .iter()
                    .find(|node| node.DOMNodeId() == Some(id))
                    .cloned()
                    .map(Ok)
                    .unwrap_or_else(|| {
                        c.geometry
                            .EventHandlerHitTestNode(id)
                            .map_err(PointerInputError::Geometry)
                            .and_then(|node| node.ok_or(PointerInputError::DetachedTarget))
                    })?;
                Ok(Some((node, point)))
            },
        );
        match query {
            Ok((value, _)) => value,
            Err(error) => {
                c.errors.Fault(error);
                None
            }
        }
    }
}
