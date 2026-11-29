//! The frame's dispatcher bound to one input, as core/input names it
//! (`LocalFrameEventDispatch`): its DOM dispatch and the frame interfaces
//! EventHandler's manager members are constructed over for one call
//! (pointer, keyboard, selection, mouse and gesture), over the frame's
//! facade owners (`PageEventHandlerOperations`) and this input's binding.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::BindingRegistry;
use crate::event_dispatch_unit::dispatcher::EventDispatcher;
use crate::event_handling_unit::frame_interfaces::gesture_input::event_handler_managers::PageEventHandlerOperations;
use crate::event_handling_unit::frame_interfaces::pointer_input::{PagePointerContext, PointerInputError};
use crate::core::input::event_handler::{
    LocalFrameDOMDispatch, LocalFrameEventDispatch, NodeRef,
};
use crate::core::input::event_handler_managers::*;
use interaction_event_dispatch::core::{
    dom::events::event::{EventClock, EventRef, EventTargetRef},
    dom::events::event_dispatch_result::DispatchEventResult,
    dom::events::simulated_click_options::SimulatedClickCreationScope,
    events::simulated_event_util::RequiredSimulatedEventInput,
};

/// One frame's dispatcher lent to one input's turn
/// (`EventHandlerTurn::Dispatcher`); dropped when the call returns.
pub(crate) struct BoundFrameDispatch<'scope> {
    pub(crate) dispatcher: EventDispatcher<'scope, 'scope>,
    pub(crate) registry: Rc<BindingRegistry<'scope>>,
    pub(crate) operations: Rc<PageEventHandlerOperations>,
}

impl LocalFrameDOMDispatch for BoundFrameDispatch<'_> {
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult {
        LocalFrameDOMDispatch::DispatchEvent(&self.dispatcher, target, event)
    }
    fn DispatchScopedEvent(&self, target: &EventTargetRef, event: EventRef) {
        LocalFrameDOMDispatch::DispatchScopedEvent(&self.dispatcher, target, event)
    }
    fn DispatchSimulatedClick(
        &self,
        target: &EventTargetRef,
        underlying: Option<&EventRef>,
        scope: SimulatedClickCreationScope,
    ) -> Result<(), RequiredSimulatedEventInput> {
        LocalFrameDOMDispatch::DispatchSimulatedClick(&self.dispatcher, target, underlying, scope)
    }
    fn Clock(&self) -> &dyn EventClock {
        LocalFrameDOMDispatch::Clock(&self.dispatcher)
    }
    fn GetDocument(
        &self,
    ) -> Rc<interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets> {
        LocalFrameDOMDispatch::GetDocument(&self.dispatcher)
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        LocalFrameDOMDispatch::Selection(&self.dispatcher)
    }
    fn GetDocumentFocus(&self) -> Rc<interaction_focus::core::dom::document_focus::DocumentFocus> {
        LocalFrameDOMDispatch::GetDocumentFocus(&self.dispatcher)
    }
    fn EventTargetForNode(&self, node: &NodeRef) -> Option<EventTargetRef> {
        LocalFrameDOMDispatch::EventTargetForNode(&self.dispatcher, node)
    }
    fn NodeForEventTarget(&self, target: &EventTargetRef) -> Option<NodeRef> {
        LocalFrameDOMDispatch::NodeForEventTarget(&self.dispatcher, target)
    }
    fn HoverElement(&self) -> Option<NodeRef> {
        LocalFrameDOMDispatch::HoverElement(&self.dispatcher)
    }
    fn HasActiveElement(&self) -> bool {
        LocalFrameDOMDispatch::HasActiveElement(&self.dispatcher)
    }
    fn HasFrame(&self) -> bool {
        LocalFrameDOMDispatch::HasFrame(&self.dispatcher)
    }
    fn UpdateDocumentHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        node: Option<&NodeRef>,
    ) {
        LocalFrameDOMDispatch::UpdateDocumentHoverActiveState(
            &self.dispatcher,
            active,
            update_active_chain,
            node,
        )
    }
}
impl<'scope> LocalFrameEventDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn PointerFrame(&self) -> Option<Rc<dyn PointerEventManagerFrame + '_>> {
        let errors = &self.operations.pointer_errors;
        let event_handling = &self.dispatcher.units.event_handling;
        let Some(frame) = event_handling.mouse_frame_geometry.borrow().clone() else {
            errors.Fault(PointerInputError::MissingGeometry);
            return None;
        };
        let binding = event_handling
            .pointer_binding
            .borrow()
            .clone()
            .expect("the input's turn binds the frame's resident geometry");
        Some(Rc::new(PagePointerContext {
            dispatcher: &self.dispatcher,
            owners: &event_handling.source_input,
            geometry: binding.geometry,
            controls: binding.controls,
            frame,
            result: Cell::new(None),
            error: RefCell::new(None),
            sink: Some(errors),
        }))
    }
    fn KeyboardFrame(&self) -> Rc<dyn KeyboardEventManagerFrame<'scope> + '_> {
        Rc::new(self.operations.keyboard_event_manager.Call(&*self.registry))
    }
    fn SelectionFrame(&self) -> Rc<dyn SelectionControllerFrame + '_> {
        Rc::new(self.operations.frame.Call(&*self.registry))
    }
    fn MouseFrame(&self) -> Rc<dyn MouseEventManagerFrame + '_> {
        Rc::new(self.operations.frame.Call(&*self.registry))
    }
    fn GestureFrame(&self) -> Rc<dyn GestureManagerFrame + '_> {
        Rc::new(self.operations.frame.Call(&*self.registry))
    }
    fn MissingSourceLeaf(&self, leaf: &'static str) {
        self.operations.gesture_targeting.Fault(leaf);
    }
    fn AnchorTrackerOnMouseMove(
        &self,
        event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    ) {
        self.dispatcher
            .PopupLifecycle()
            .AnchorElementInteractionTrackerOnMouseMoveEvent(event);
    }
    fn RecheckMenuSafeTriangle(&self) {
        if let Err(error) = self.dispatcher.PopupLifecycle().RecheckMenuTriangle() {
            std::panic::panic_any(error);
        }
    }
}
