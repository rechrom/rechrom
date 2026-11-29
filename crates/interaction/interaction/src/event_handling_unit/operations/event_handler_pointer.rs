//! EventHandler's PointerEventManager member over the frame's input owners.
//! Source: core/input/event_handler.cc:269-302,327-330,932-952,1008-1017,
//! 1208-1233,1291-1296,1563-1652,2629-2631; pointer_event_manager.cc:95-114,
//! 238-263,307-349,693-874,992-1068,1103-1325,1431-1509,1545-1557.
//!
//! Constructed once per frame with its EventHandler members (Blink's
//! pointer_event_manager_, which owns touch_event_manager_). Each call binds
//! the input's turn and lends fresh DOM/Layout ports through
//! WithPointerManager, keeping ResidentCursorOwners' pointer, touch, mouse and
//! frame identities unchanged. No call-scoped geometry is retained.
use super::gesture_input::event_handler_managers::{FrameCallServices, InputErrors};
use super::{EventDispatcher, PointerInputError};
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    event_handling_unit::event_handler_frame::{PageEventHandlerFrameRegistry, PageEventHandlerNodes},
    hit_testing_unit::pointer_hit_test::PagePointerGeometry,
    event_handling_unit::source_input_managers::ResidentCursorOwners,
    core::input::{
        event_handler::{EventHandlerFrame, NodeRef},
        pointer_event_manager::PointerEventManager,
    },
};
use interaction_event_dispatch::{
    core::dom::events::event::EventTargetRef,
    public::platform::web_input_event_result::WebInputEventResult,
};
use interaction_input::public::common::input::{
    pointer_id::PointerId, web_input_event::Type, web_mouse_event::WebMouseEvent,
    web_pointer_event::WebPointerEvent,
};
use std::rc::Rc;

/// Blink's PointerEventManager member of EventHandler (pointer_event_manager_).
/// A failed input stays failed until the turn drains it through Finish.
pub struct PagePointerEventManagerOperations {
    identity: Rc<()>,
    owners: ResidentCursorOwners,
    errors: InputErrors,
}
impl PagePointerEventManagerOperations {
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
    fn Call<'a, 'scope>(&'a self, turn: &'a dyn PageEventHandlerFrameRegistry<'scope>) -> PointerCall<'a, 'scope> {
        let services = FrameCallServices::Bind(turn, &self.identity);
        PointerCall {
            dispatcher: services.dispatcher,
            owners: &self.owners,
            nodes: services.nodes,
            geometry: services.geometry,
            controls: services.controls,
            errors: &self.errors,
        }
    }
}

/// One call of the member bound to the input's turn.
struct PointerCall<'a, 'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    owners: &'a ResidentCursorOwners,
    nodes: Rc<PageEventHandlerNodes>,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    errors: &'a InputErrors,
}
impl PointerCall<'_, '_> {
    fn Failed(&self) -> bool {
        self.errors.Failed()
    }
    fn Fault(&self, error: PointerInputError) {
        self.errors.Fault(error);
    }
    fn Target(&self, node: &NodeRef) -> Option<EventTargetRef> {
        let target = self.nodes.EventTarget(node);
        if target.is_none() {
            self.Fault(PointerInputError::DetachedTarget);
        }
        target
    }
    fn Node(&self, target: Option<EventTargetRef>) -> Option<NodeRef> {
        let target = target?;
        let node = self.nodes.NodeForTarget(&target);
        if node.is_none() {
            self.Fault(PointerInputError::DetachedTarget);
        }
        node
    }
    /// Rejected values are only return placeholders after a recorded
    /// failure. Finish carries the failure out of the synchronous input.
    fn Run<T>(&self, rejected: T, run: impl FnOnce(&PointerEventManager<'_>) -> T) -> T {
        if self.Failed() {
            return rejected;
        }
        match self.dispatcher.WithPointerManager(
            self.owners,
            self.geometry.clone(),
            self.controls.clone(),
            |manager, _| Ok(run(manager)),
        ) {
            Ok((value, _)) => value,
            Err(error) => {
                self.Fault(error);
                rejected
            }
        }
    }
}
impl PagePointerEventManagerOperations {
    pub fn Clear<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.Call(turn);
        c.Run((), |manager| manager.Clear());
        if !c.Failed() {
            c.controls.Clear();
        }
    }
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, container: &NodeRef) {
        let c = self.Call(turn);
        if let Some(target) = c.Target(container) {
            c.Run((), |manager| manager.NodeChildrenWillBeRemoved(&target));
        }
    }
    pub fn NodeWillBeRemoved<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, node: &NodeRef) {
        let c = self.Call(turn);
        if let Some(target) = c.Target(node) {
            c.Run((), |manager| manager.NodeWillBeRemoved(&target));
        }
    }
    pub fn HandlePseudoElementRemoval<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, pseudo: &NodeRef) {
        let c = self.Call(turn);
        if let Some(target) = c.Target(pseudo) {
            c.Run((), |manager| manager.HandlePseudoElementRemoval(&target));
        }
    }
    pub fn CurrentTouchDownElement<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> Option<NodeRef> {
        let c = self.Call(turn);
        c.Node(c.Run(None, |manager| manager.CurrentTouchDownElement()))
    }
    pub fn FlushEvents<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> WebInputEventResult {
        let c = self.Call(turn);
        c.Run(WebInputEventResult::kNotHandled, |manager| {
            manager.FlushEvents()
        })
    }
    pub fn HandlePointerEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        event: &WebPointerEvent,
        coalesced: &[WebPointerEvent],
        predicted: &[WebPointerEvent],
    ) -> WebInputEventResult {
        let c = self.Call(turn);
        c.Run(WebInputEventResult::kNotHandled, |manager| {
            manager.HandlePointerEvent(event, coalesced, predicted)
        })
    }
    pub fn GetMouseCaptureTarget<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> Option<NodeRef> {
        let c = self.Call(turn);
        c.Node(c.Run(None, |manager| manager.GetMouseCaptureTarget()))
    }
    pub fn IsAnyTouchActive<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> bool {
        let c = self.Call(turn);
        c.Run(false, |manager| manager.IsAnyTouchActive())
    }
    pub fn SendMouseAndPointerBoundaryEvents<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        let c = self.Call(turn);
        let target = target.as_ref().and_then(|node| c.Target(node));
        c.Run((), |manager| {
            manager.SendMouseAndPointerBoundaryEvents(target, event)
        });
    }
    pub fn SendEffectivePanActionAtPointer<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &WebMouseEvent, node: Option<NodeRef>) {
        let c = self.Call(turn);
        let target = node.as_ref().and_then(|node| c.Target(node));
        // EventHandler.cc:1230 flattens the mouse event before constructing the
        // pointer move; preserve its coordinates and original sample time.
        let event = WebPointerEvent::FromMouse(Type::kPointerMove, &event.FlattenTransform());
        c.Run((), |manager| {
            manager.SendEffectivePanActionAtPointer(&event, target)
        });
    }
    pub fn RemoveLastMousePosition<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.Call(turn);
        c.Run((), |manager| manager.RemoveLastMousePosition());
    }
    pub fn IsPointerIdActiveOnFrame<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        id: PointerId,
        frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
    ) -> bool {
        let c = self.Call(turn);
        c.Run(false, |manager| {
            manager.IsPointerIdActiveOnFrame(id, &frame.Identity())
        })
    }
    pub fn AppendTouchIdForCanceledPointerDown<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, id: u32) {
        let c = self.Call(turn);
        c.Run((), |manager| {
            manager.AppendTouchIdForCanceledPointerDown(id)
        });
    }
    pub fn IsActive<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, id: PointerId) -> bool {
        let c = self.Call(turn);
        c.Run(false, |manager| manager.IsActive(id))
    }
    pub fn SetPointerCapture<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, id: PointerId, target: &NodeRef) -> bool {
        let c = self.Call(turn);
        let Some(target) = c.Target(target) else {
            return false;
        };
        c.Run(false, |manager| manager.SetPointerCapture(id, target))
    }
    pub fn ReleasePointerCapture<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, id: PointerId, target: &NodeRef) -> bool {
        let c = self.Call(turn);
        let Some(target) = c.Target(target) else {
            return false;
        };
        c.Run(false, |manager| manager.ReleasePointerCapture(id, &target))
    }
    pub fn HasPointerCapture<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, id: PointerId, target: &NodeRef) -> bool {
        let c = self.Call(turn);
        let Some(target) = c.Target(target) else {
            return false;
        };
        c.Run(false, |manager| manager.HasPointerCapture(id, &target))
    }
    pub fn ElementRemoved<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, target: &NodeRef) {
        let c = self.Call(turn);
        if let Some(target) = c.Target(target) {
            c.Run((), |manager| manager.ElementRemoved(&target));
        }
    }
    pub fn SendMousePointerEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        target: Option<NodeRef>,
        event_type: Type,
        event: &WebMouseEvent,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
        skip_click: bool,
    ) -> WebInputEventResult {
        let c = self.Call(turn);
        let target = target.as_ref().and_then(|node| c.Target(node));
        c.Run(WebInputEventResult::kNotHandled, |manager| {
            manager
                .SendMousePointerEvent(target, event_type, event, coalesced, predicted, skip_click)
        })
    }
    pub fn DirectDispatchMousePointerEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        target: NodeRef,
        event: &WebMouseEvent,
        event_type: &str,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
    ) -> WebInputEventResult {
        let c = self.Call(turn);
        let Some(target) = c.Target(&target) else {
            return WebInputEventResult::kNotHandled;
        };
        c.Run(WebInputEventResult::kNotHandled, |manager| {
            manager.DirectDispatchMousePointerEvent(target, event, event_type, coalesced, predicted)
        })
    }
    pub fn ReleaseMousePointerCapture<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.Call(turn);
        c.Run((), |manager| manager.ReleaseMousePointerCapture());
    }
}
