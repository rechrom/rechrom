//! The frame's dispatcher bound to one input, as core/input names it
//! (`LocalFrameEventDispatch`): its DOM dispatch, the frame's pointer
//! interfaces PointerEventManager's member is constructed over, and the
//! operations EventHandler's manager members still run on the frame's facade
//! dispatcher, which reach the frame's operation owners
//! (`PageEventHandlerOperations`) with this input's binding.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::BindingRegistry;
use crate::event_dispatch_unit::dispatcher::EventDispatcher;
use crate::event_handling_unit::operations::gesture_input::event_handler_managers::PageEventHandlerOperations;
use crate::event_handling_unit::operations::pointer_input::{PagePointerContext, PointerInputError};
use crate::core::input::event_handler::{
    gesture::UnboundedGestureTarget, HitTestResult as Hit,
    LocalFrameDOMDispatch, LocalFrameEventDispatch, MouseEventWithHitTestResults, NodeRef,
};
use crate::core::input::event_handler_managers::*;
use crate::core::input::gesture_manager::GestureEventWithHitTestResults;
use foundation::gfx;
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DragOperation,
    dom::events::event::{EventClock, EventRef, EventTargetRef},
    dom::events::event_dispatch_result::DispatchEventResult,
    dom::events::simulated_click_options::SimulatedClickCreationScope,
    events::keyboard_event::KeyboardEventRef,
    events::simulated_event_util::RequiredSimulatedEventInput,
    events::ui_event::InputDeviceCapabilitiesRef,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::{
    web_keyboard_event::WebKeyboardEvent, web_mouse_event::WebMouseEvent,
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
    fn NodeRelations(&self) -> &dyn crate::core::input::mouse_event_manager::MouseRemovalNodeRelations {
        &self.dispatcher
    }
}
impl<'scope> EventHandlerManagerDispatch<'scope> for BoundFrameDispatch<'scope> {}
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
}

impl<'scope> SelectionControllerDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn InitializeSelectionState(&self) {
        self.operations.selection_controller.InitializeSelectionState(&*self.registry)
    }
    fn NotifySelectionChanged(&self) {
        self.operations.selection_controller.NotifySelectionChanged(&*self.registry)
    }
    fn HasExtendedSelection(&self) -> bool {
        self.operations.selection_controller.HasExtendedSelection(&*self.registry)
    }
    fn PassMousePressEventToSubframe(&self, event: &MouseEventWithHitTestResults) {
        self.operations.selection_controller.PassMousePressEventToSubframe(&*self.registry, event)
    }
}

impl<'scope> MouseEventManagerDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn DragSourceEndedAt(&self, event: &WebMouseEvent, operation: DragOperation) {
        self.operations.mouse_event_manager.DragSourceEndedAt(&*self.registry, event, operation)
    }
    fn Clear(&self) {
        self.operations.mouse_event_manager.Clear(&*self.registry)
    }
    fn UpdateSelectionForMouseDrag(&self) {
        self.operations.mouse_event_manager.UpdateSelectionForMouseDrag(&*self.registry)
    }
    fn HandleMouseFocus(&self, result: &Hit, capabilities: &InputDeviceCapabilitiesRef) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMouseFocus(&*self.registry, result, capabilities)
    }
    fn HandleMousePressEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMousePressEvent(&*self.registry, event)
    }
    fn HandleSvgPanIfNeeded(&self, release: bool) {
        self.operations.mouse_event_manager.HandleSvgPanIfNeeded(&*self.registry, release)
    }
    fn HandleMouseDraggedEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMouseDraggedEvent(&*self.registry, event)
    }
    fn HandleMouseReleaseEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMouseReleaseEvent(&*self.registry, event)
    }
    fn RecomputeMouseHoverStateIfNeeded(&self) {
        self.operations.mouse_event_manager.RecomputeMouseHoverStateIfNeeded(&*self.registry)
    }
}

impl<'scope> KeyboardEventManagerDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn HandleAccessKey(&self, event: &WebKeyboardEvent) -> bool {
        self.operations.keyboard_event_manager.HandleAccessKey(&*self.registry, event)
    }
    fn KeyEvent(&self, event: &WebKeyboardEvent) -> WebInputEventResult {
        self.operations.keyboard_event_manager.KeyEvent(&*self.registry, event)
    }
    fn DefaultKeyboardEventHandler(&self, event: &KeyboardEventRef, mouse_press_node: Option<NodeRef>) {
        self.operations.keyboard_event_manager.DefaultKeyboardEventHandler(&*self.registry, event, mouse_press_node)
    }
    fn DefaultTabEventHandler(&self, event: &KeyboardEventRef) -> bool {
        self.operations.keyboard_event_manager.DefaultTabEventHandler(&*self.registry, event)
    }
    fn CapsLockStateMayHaveChanged(&self) {
        self.operations.keyboard_event_manager.CapsLockStateMayHaveChanged(&*self.registry)
    }
}

impl<'scope> GestureManagerDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn HandleTouchDragEnd(&self, event: &WebMouseEvent, operation_is_none: bool) {
        self.operations.gesture_manager.HandleTouchDragEnd(&*self.registry, event, operation_is_none)
    }

    fn HandleGestureEventInFrame(&self, event: &GestureEventWithHitTestResults<Hit>) -> WebInputEventResult {
        self.operations.gesture_manager.HandleGestureEventInFrame(&*self.registry, event)
    }
}

impl<'scope> GestureTargetingDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn SubframeForActiveUnboundedElement(&self, point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>> {
        self.operations.gesture_targeting.SubframeForActiveUnboundedElement(&*self.registry, point)
    }

}

