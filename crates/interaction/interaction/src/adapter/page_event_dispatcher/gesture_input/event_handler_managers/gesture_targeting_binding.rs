//! EventHandler gesture targeting leaves over the canonical per-frame owners.
//! Source: event_handler.cc:1706-1749,1826-1868,1875-2026,2146-2182.
//! EventHandler retains routing/order; resident touch adjustment borrows Layout
//! only inside its existing native query, never in the handler's stored members.
use super::*;
use crate::adapter::page_event_handler_frame::{
    PageEventHandlerFrameDomain, PageEventHandlerFrameRegistry, PageEventHandlerSubframe,
};
use crate::core::input::{
    event_handler::{gesture::UnboundedGestureTarget, EventHandlerFrame},
    touch_adjustment::{NodeRef as AdjustmentNode, TouchAdjustmentCandidateType},
};
use foundation::{gfx, PhysicalOffset};
use interaction_input::base::time::time::TimeTicks;

type Frame<'scope> = Rc<dyn EventHandlerFrame<'scope> + 'scope>;
/// EventHandler's gesture-targeting leaves for one frame, constructed once
/// with its EventHandler members; each call binds the input's turn.
pub struct FrameGestureTargeting {
    identity: Rc<()>,
    owners: ResidentCursorOwners,
    errors: InputErrors,
}
struct TargetingCall<'a, 'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    owners: &'a ResidentCursorOwners,
    nodes: Rc<PageEventHandlerNodes>,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    registry: &'a dyn PageEventHandlerFrameRegistry<'scope>,
    domain: Rc<dyn PageEventHandlerFrameDomain>,
    errors: &'a InputErrors,
}
impl FrameGestureTargeting {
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
    fn Call<'a, 'scope>(&'a self, turn: &'a dyn EventHandlerTurn<'scope>) -> TargetingCall<'a, 'scope> {
        let services = FrameCallServices::Bind(turn, &self.identity);
        let registry = turn.Binding();
        TargetingCall {
            dispatcher: services.dispatcher,
            owners: &self.owners,
            nodes: services.nodes,
            geometry: services.geometry,
            controls: services.controls,
            registry,
            domain: registry.FrameDomain(&self.identity),
            errors: &self.errors,
        }
    }
}
impl<'scope> TargetingCall<'_, 'scope> {
    fn Frame(&self, identity: &Rc<()>) -> Option<Frame<'scope>> {
        let frame = self.registry.FrameForIdentity(identity);
        if frame.is_none() {
            self.errors.Fault(PointerInputError::LocalFrameRouting);
        }
        frame
    }
    fn Target(&self, node: &NodeRef) -> Option<EventTargetRef> {
        let target = self.registry.EventTarget(node);
        if target.is_none() {
            self.errors.Fault(PointerInputError::DetachedTarget);
        }
        target
    }
}
impl FrameGestureTargeting {
    pub fn Now<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> TimeTicks {
        let c = self.Call(turn);
        c.dispatcher.units.event_dispatch.clock.Now()
    }
    pub fn InnerNodeFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> Option<Frame<'scope>> {
        self.NodeFrame(turn, result.InnerNode()?)
    }
    pub fn NodeFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Frame<'scope>> {
        let c = self.Call(turn);
        let target = c.Target(node)?;
        c.domain
            .NodeFrameIdentity(&target)
            .and_then(|identity| c.Frame(&identity))
    }
    pub fn ParentLocalFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<Frame<'scope>> {
        let c = self.Call(turn);
        c.domain
            .ParentLocalFrameIdentity()
            .and_then(|identity| c.Frame(&identity))
    }
    pub fn OwnerElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        let c = self.Call(turn);
        let target = c.domain.OwnerElement()?;
        let node = c.registry.NodeForTarget(&target);
        if node.is_none() {
            c.errors.Fault(PointerInputError::DetachedTarget);
        }
        node
    }
    pub fn HoverElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        let c = self.Call(turn);
        let id = c.dispatcher.units.state.borrow().hovered_node_id?;
        let node = c.nodes.NodeForId(id);
        if node.is_none() {
            c.errors.Fault(PointerInputError::DetachedTarget);
        }
        node
    }
    pub fn ContentFrameForOwner<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Frame<'scope>> {
        let c = self.Call(turn);
        let target = c.Target(node)?;
        match c.domain.SubframeForTarget(&target) {
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
            PageEventHandlerSubframe::Local(identity) => c.Frame(&identity),
        }
    }
    pub fn SubframeForActiveUnboundedElement<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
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
    pub fn AdjustmentScales<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> (f32, f32, f32) {
        let c = self.Call(turn);
        c.domain.AdjustmentScales()
    }
    pub fn IsOverResizer<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> bool {
        result.IsOverResizer()
    }
    pub fn FindBestTouchAdjustmentCandidate<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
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
                        &crate::adapter::page_pointer_hit_test::PointerHit {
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
    pub fn ResolveRectBasedTest<'scope>(
        &self,
        _turn: &dyn EventHandlerTurn<'scope>,
        result: &mut Hit,
        node: &AdjustmentNode,
        point: PhysicalOffset,
    ) -> HitTestLocation {
        result.ResolveRectBasedTest(node, point)
    }
}
