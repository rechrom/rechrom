//! The frame's dispatcher bound to one input, as core/input names it
//! (`LocalFrameEventDispatch`): its DOM dispatch, and the operations
//! EventHandler's manager members still run on the frame's facade
//! dispatcher, which reach the frame's operation owners
//! (`PageEventHandlerOperations`) with this input's binding.
use std::rc::Rc;

use super::BindingRegistry;
use crate::adapter::page_event_dispatcher::EventDispatcher;
use crate::event_handling_unit::operations::gesture_input::event_handler_managers::PageEventHandlerOperations;
use crate::core::input::event_handler::{
    gesture::UnboundedGestureTarget, EventHandlerFrame, HitTestResult as Hit,
    LocalFrameDOMDispatch, LocalFrameEventDispatch, MouseEventWithHitTestResults, NodeRef,
};
use crate::core::input::event_handler_managers::*;
use crate::core::input::gesture_manager::GestureEventWithHitTestResults;
use crate::core::input::touch_adjustment::{
    NodeRef as AdjustmentNode, TouchAdjustmentCandidateType,
};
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
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::{
    pointer_id::PointerId, web_gesture_event::WebGestureEvent, web_input_event::Type,
    web_keyboard_event::WebKeyboardEvent, web_mouse_event::WebMouseEvent,
    web_pointer_event::WebPointerEvent,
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
}
impl<'scope> EventHandlerManagerDispatch<'scope> for BoundFrameDispatch<'scope> {}
impl<'scope> LocalFrameEventDispatch<'scope> for BoundFrameDispatch<'scope> {}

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
    fn SetElementUnderMouse(&self, target: Option<NodeRef>, event: &WebMouseEvent) {
        self.operations.mouse_event_manager.SetElementUnderMouse(&*self.registry, target, event)
    }
    fn NodeChildrenWillBeRemoved(&self, container: &NodeRef) {
        self.operations.mouse_event_manager.NodeChildrenWillBeRemoved(&*self.registry, container)
    }
    fn NodeWillBeRemoved(&self, node: &NodeRef) {
        self.operations.mouse_event_manager.NodeWillBeRemoved(&*self.registry, node)
    }
    fn HandlePseudoElementRemoval(&self, pseudo: &NodeRef) {
        self.operations.mouse_event_manager.HandlePseudoElementRemoval(&*self.registry, pseudo)
    }
    fn UpdateSelectionForMouseDrag(&self) {
        self.operations.mouse_event_manager.UpdateSelectionForMouseDrag(&*self.registry)
    }
    fn HandleMousePressEventUpdateStates(&self, event: &WebMouseEvent) {
        self.operations.mouse_event_manager.HandleMousePressEventUpdateStates(&*self.registry, event)
    }
    fn SetMousePressNode(&self, node: NodeRef) {
        self.operations.mouse_event_manager.SetMousePressNode(&*self.registry, node)
    }
    fn MousePressNode(&self) -> Option<NodeRef> {
        self.operations.mouse_event_manager.MousePressNode(&*self.registry)
    }
    fn SetClickCount(&self, count: i32) {
        self.operations.mouse_event_manager.SetClickCount(&*self.registry, count)
    }
    fn SetMouseDownElement(&self, node: Option<NodeRef>) {
        self.operations.mouse_event_manager.SetMouseDownElement(&*self.registry, node)
    }
    fn InvalidateClick(&self) {
        self.operations.mouse_event_manager.InvalidateClick(&*self.registry)
    }
    fn HandleMouseFocus(&self, result: &Hit, capabilities: &InputDeviceCapabilitiesRef) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMouseFocus(&*self.registry, result, capabilities)
    }
    fn HandleMousePressEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMousePressEvent(&*self.registry, event)
    }
    fn SetLastKnownMousePosition(&self, event: &WebMouseEvent) {
        self.operations.mouse_event_manager.SetLastKnownMousePosition(&*self.registry, event)
    }
    fn HandleSvgPanIfNeeded(&self, release: bool) {
        self.operations.mouse_event_manager.HandleSvgPanIfNeeded(&*self.registry, release)
    }
    fn ClearDragHeuristicState(&self) {
        self.operations.mouse_event_manager.ClearDragHeuristicState(&*self.registry)
    }
    fn HandleMouseDraggedEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMouseDraggedEvent(&*self.registry, event)
    }
    fn ReleaseMousePress(&self) {
        self.operations.mouse_event_manager.ReleaseMousePress(&*self.registry)
    }
    fn HandleMouseReleaseEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.operations.mouse_event_manager.HandleMouseReleaseEvent(&*self.registry, event)
    }
    fn HandleMouseReleaseEventUpdateStates(&self) {
        self.operations.mouse_event_manager.HandleMouseReleaseEventUpdateStates(&*self.registry)
    }
    fn SetElementUnderMouseAndDispatchMouseUp(&self, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult {
        self.operations.mouse_event_manager.SetElementUnderMouseAndDispatchMouseUp(&*self.registry, target, event)
    }
    fn GetElementUnderMouse(&self) -> Option<NodeRef> {
        self.operations.mouse_event_manager.GetElementUnderMouse(&*self.registry)
    }
    fn SetMouseDownMayStartAutoscroll(&self) {
        self.operations.mouse_event_manager.SetMouseDownMayStartAutoscroll(&*self.registry)
    }
    fn RecomputeMouseHoverStateIfNeeded(&self) {
        self.operations.mouse_event_manager.RecomputeMouseHoverStateIfNeeded(&*self.registry)
    }
    fn MarkHoverStateDirty(&self) {
        self.operations.mouse_event_manager.MarkHoverStateDirty(&*self.registry)
    }
    fn SetLastMousePositionAsUnknown(&self) {
        self.operations.mouse_event_manager.SetLastMousePositionAsUnknown(&*self.registry)
    }
    fn DispatchContextMenuEvent(&self, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult {
        self.operations.mouse_event_manager.DispatchContextMenuEvent(&*self.registry, target, event)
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

impl<'scope> PointerEventManagerDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn Clear(&self) {
        self.operations.pointer_event_manager.Clear(&*self.registry)
    }
    fn NodeChildrenWillBeRemoved(&self, container: &NodeRef) {
        self.operations.pointer_event_manager.NodeChildrenWillBeRemoved(&*self.registry, container)
    }
    fn NodeWillBeRemoved(&self, node: &NodeRef) {
        self.operations.pointer_event_manager.NodeWillBeRemoved(&*self.registry, node)
    }
    fn HandlePseudoElementRemoval(&self, pseudo: &NodeRef) {
        self.operations.pointer_event_manager.HandlePseudoElementRemoval(&*self.registry, pseudo)
    }
    fn CurrentTouchDownElement(&self) -> Option<NodeRef> {
        self.operations.pointer_event_manager.CurrentTouchDownElement(&*self.registry)
    }
    fn FlushEvents(&self) -> WebInputEventResult {
        self.operations.pointer_event_manager.FlushEvents(&*self.registry)
    }
    fn HandlePointerEvent(&self, event: &WebPointerEvent, coalesced: &[WebPointerEvent], predicted: &[WebPointerEvent]) -> WebInputEventResult {
        self.operations.pointer_event_manager.HandlePointerEvent(&*self.registry, event, coalesced, predicted)
    }
    fn GetMouseCaptureTarget(&self) -> Option<NodeRef> {
        self.operations.pointer_event_manager.GetMouseCaptureTarget(&*self.registry)
    }
    fn IsAnyTouchActive(&self) -> bool {
        self.operations.pointer_event_manager.IsAnyTouchActive(&*self.registry)
    }
    fn SendMouseAndPointerBoundaryEvents(&self, target: Option<NodeRef>, event: &WebMouseEvent) {
        self.operations.pointer_event_manager.SendMouseAndPointerBoundaryEvents(&*self.registry, target, event)
    }
    fn SendEffectivePanActionAtPointer(&self, event: &WebMouseEvent, node: Option<NodeRef>) {
        self.operations.pointer_event_manager.SendEffectivePanActionAtPointer(&*self.registry, event, node)
    }
    fn RemoveLastMousePosition(&self) {
        self.operations.pointer_event_manager.RemoveLastMousePosition(&*self.registry)
    }
    fn IsPointerIdActiveOnFrame(&self, id: PointerId, frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>) -> bool {
        self.operations.pointer_event_manager.IsPointerIdActiveOnFrame(&*self.registry, id, frame)
    }
    fn AppendTouchIdForCanceledPointerDown(&self, id: u32) {
        self.operations.pointer_event_manager.AppendTouchIdForCanceledPointerDown(&*self.registry, id)
    }
    fn IsActive(&self, id: PointerId) -> bool {
        self.operations.pointer_event_manager.IsActive(&*self.registry, id)
    }
    fn SetPointerCapture(&self, id: PointerId, target: &NodeRef) -> bool {
        self.operations.pointer_event_manager.SetPointerCapture(&*self.registry, id, target)
    }
    fn ReleasePointerCapture(&self, id: PointerId, target: &NodeRef) -> bool {
        self.operations.pointer_event_manager.ReleasePointerCapture(&*self.registry, id, target)
    }
    fn HasPointerCapture(&self, id: PointerId, target: &NodeRef) -> bool {
        self.operations.pointer_event_manager.HasPointerCapture(&*self.registry, id, target)
    }
    fn ElementRemoved(&self, target: &NodeRef) {
        self.operations.pointer_event_manager.ElementRemoved(&*self.registry, target)
    }
    fn SendMousePointerEvent(&self, target: Option<NodeRef>, event_type: Type, event: &WebMouseEvent, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent], skip_click: bool) -> WebInputEventResult {
        self.operations.pointer_event_manager.SendMousePointerEvent(&*self.registry, target, event_type, event, coalesced, predicted, skip_click)
    }
    fn DirectDispatchMousePointerEvent(&self, target: NodeRef, event: &WebMouseEvent, event_type: &str, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent]) -> WebInputEventResult {
        self.operations.pointer_event_manager.DirectDispatchMousePointerEvent(&*self.registry, target, event, event_type, coalesced, predicted)
    }
    fn ReleaseMousePointerCapture(&self) {
        self.operations.pointer_event_manager.ReleaseMousePointerCapture(&*self.registry)
    }
}

impl<'scope> GestureManagerDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn HandleTouchDragEnd(&self, event: &WebMouseEvent, operation_is_none: bool) {
        self.operations.gesture_manager.HandleTouchDragEnd(&*self.registry, event, operation_is_none)
    }
    fn GetPointerIdFromWebGestureEvent(&self, event: &WebGestureEvent) -> i32 {
        self.operations.gesture_manager.GetPointerIdFromWebGestureEvent(&*self.registry, event)
    }
    fn Clear(&self) {
        self.operations.gesture_manager.Clear(&*self.registry)
    }
    fn GetHitTypeForGestureType(&self, event_type: Type) -> u32 {
        self.operations.gesture_manager.GetHitTypeForGestureType(&*self.registry, event_type)
    }
    fn HandleGestureEventInFrame(&self, event: &GestureEventWithHitTestResults<Hit>) -> WebInputEventResult {
        self.operations.gesture_manager.HandleGestureEventInFrame(&*self.registry, event)
    }
    fn GestureContextMenuDeferred(&self) -> bool {
        self.operations.gesture_manager.GestureContextMenuDeferred(&*self.registry)
    }
    fn ResetLongTapContextMenuStates(&self) {
        self.operations.gesture_manager.ResetLongTapContextMenuStates(&*self.registry)
    }
}

impl<'scope> GestureTargetingDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn Now(&self) -> TimeTicks {
        self.operations.gesture_targeting.Now(&*self.registry)
    }
    fn InnerNodeFrame(&self, result: &Hit) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.operations.gesture_targeting.InnerNodeFrame(&*self.registry, result)
    }
    fn NodeFrame(&self, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.operations.gesture_targeting.NodeFrame(&*self.registry, node)
    }
    fn ParentLocalFrame(&self) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.operations.gesture_targeting.ParentLocalFrame(&*self.registry)
    }
    fn OwnerElement(&self) -> Option<NodeRef> {
        self.operations.gesture_targeting.OwnerElement(&*self.registry)
    }
    fn HoverElement(&self) -> Option<NodeRef> {
        self.operations.gesture_targeting.HoverElement(&*self.registry)
    }
    fn ContentFrameForOwner(&self, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.operations.gesture_targeting.ContentFrameForOwner(&*self.registry, node)
    }
    fn SubframeForActiveUnboundedElement(&self, point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>> {
        self.operations.gesture_targeting.SubframeForActiveUnboundedElement(&*self.registry, point)
    }
    fn AdjustmentScales(&self) -> (f32, f32, f32) {
        self.operations.gesture_targeting.AdjustmentScales(&*self.registry)
    }
    fn FindBestTouchAdjustmentCandidate(&self, candidate: TouchAdjustmentCandidateType, location: &HitTestLocation, result: &Hit) -> Option<(AdjustmentNode, gfx::Point)> {
        self.operations.gesture_targeting.FindBestTouchAdjustmentCandidate(&*self.registry, candidate, location, result)
    }
}

