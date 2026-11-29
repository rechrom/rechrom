//! EventHandler's manager members (event_handler.h:424-461: Member<
//! SelectionController>, Member<MouseEventManager>, Member<
//! KeyboardEventManager>, Member<PointerEventManager>, Member<GestureManager>)
//! and its gesture-targeting leaves (event_handler.cc:1826-2182).
//!
//! Each member is constructed once per frame (event_handler.cc:269-302) over
//! the frame's retained manager state and takes the input's turn per call.
//! Reads of the retained state are answered here; the operations that still
//! run on the frame's facade dispatcher (DOM/Layout ports of the translated
//! managers, focus, selection, defaults) are the frame dispatcher's
//! `*Dispatch` interfaces, which the turn lends as part of
//! [`LocalFrameEventDispatch`]. Core names no facade type.

use std::rc::Rc;

use super::event_handler::{
    gesture::UnboundedGestureTarget, EventHandlerFrame, EventHandlerTurn, HitTestResult as Hit,
    MouseEventWithHitTestResults, NodeRef,
};
use super::gesture_manager::{GestureEventWithHitTestResults, GestureManagerState};
use super::keyboard_event_manager::KeyboardEventManagerState;
use super::mouse_event_manager::MouseEventManagerState;
use super::touch_adjustment::{NodeRef as AdjustmentNode, TouchAdjustmentCandidateType};
use foundation::{gfx, PhysicalOffset};
use interaction_editing::core::editing::selection_controller::SelectionControllerState;
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DragOperation, events::keyboard_event::KeyboardEventRef,
    events::ui_event::InputDeviceCapabilitiesRef,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::{
    pointer_id::PointerId, web_gesture_event::WebGestureEvent, web_input_event::Type,
    web_keyboard_event::WebKeyboardEvent, web_mouse_event::WebMouseEvent,
    web_pointer_event::WebPointerEvent, web_pointer_properties::PointF,
};

/// The frame's retained manager states the members are constructed over.
pub struct EventHandlerManagerStates {
    pub selection: Rc<SelectionControllerState>,
    pub mouse: Rc<MouseEventManagerState>,
    pub keyboard: Rc<KeyboardEventManagerState>,
    pub gesture: Rc<GestureManagerState>,
}

/// EventHandler's manager members, constructed once per frame
/// (event_handler.cc:269-302) and holding their own retained state.
#[derive(Clone)]
pub struct EventHandlerManagers {
    pub selection_controller: Rc<FrameSelectionController>,
    pub mouse_event_manager: Rc<FrameMouseEventManager>,
    pub keyboard_event_manager: Rc<FrameKeyboardEventManager>,
    pub pointer_event_manager: Rc<FramePointerEventManager>,
    pub gesture_manager: Rc<FrameGestureManager>,
    /// EventHandler's own gesture-targeting leaves (event_handler.cc:1826-2182).
    pub gesture_targeting: Rc<FrameGestureTargeting>,
}

impl EventHandlerManagers {
    /// EventHandler's constructor order (event_handler.cc:269-302).
    pub fn new(frame: Rc<()>, states: EventHandlerManagerStates) -> Self {
        Self {
            selection_controller: Rc::new(FrameSelectionController {
                frame_: frame.clone(),
                state_: states.selection.clone(),
            }),
            mouse_event_manager: Rc::new(FrameMouseEventManager {
                frame_: frame.clone(),
                state_: states.mouse,
                selection_: states.selection.clone(),
            }),
            keyboard_event_manager: Rc::new(FrameKeyboardEventManager {
                frame_: frame.clone(),
                state_: states.keyboard,
            }),
            pointer_event_manager: Rc::new(FramePointerEventManager {
                frame_: frame.clone(),
            }),
            gesture_manager: Rc::new(FrameGestureManager {
                frame_: frame.clone(),
                state_: states.gesture,
            }),
            gesture_targeting: Rc::new(FrameGestureTargeting { frame_: frame }),
        }
    }
}

/// Blink's SelectionController member of EventHandler (selection_controller_).
pub struct FrameSelectionController {
    frame_: Rc<()>,
    state_: Rc<SelectionControllerState>,
}
/// Blink's MouseEventManager member of EventHandler (mouse_event_manager_).
pub struct FrameMouseEventManager {
    frame_: Rc<()>,
    state_: Rc<MouseEventManagerState>,
    /// The frame EventHandler's SelectionController state, which
    /// MouseEventManager reaches as frame_->GetEventHandler().
    /// GetSelectionController() (mouse_event_manager.cc:1256-1263).
    selection_: Rc<SelectionControllerState>,
}
/// Blink's KeyboardEventManager member of EventHandler (keyboard_event_manager_).
pub struct FrameKeyboardEventManager {
    frame_: Rc<()>,
    state_: Rc<KeyboardEventManagerState>,
}
/// Blink's PointerEventManager member of EventHandler (pointer_event_manager_,
/// which owns touch_event_manager_).
pub struct FramePointerEventManager {
    frame_: Rc<()>,
}
/// Blink's GestureManager member of EventHandler (gesture_manager_).
pub struct FrameGestureManager {
    frame_: Rc<()>,
    state_: Rc<GestureManagerState>,
}
/// EventHandler's gesture-targeting leaves for one frame.
pub struct FrameGestureTargeting {
    frame_: Rc<()>,
}

/// The frame dispatcher's EventHandler manager operations: everything the
/// members still run on the frame's dispatcher.
pub trait EventHandlerManagerDispatch<'scope>:
    SelectionControllerDispatch<'scope>
    + MouseEventManagerDispatch<'scope>
    + KeyboardEventManagerDispatch<'scope>
    + PointerEventManagerDispatch<'scope>
    + GestureManagerDispatch<'scope>
    + GestureTargetingDispatch<'scope>
{
}


/// The frame dispatcher's operations for Blink's SelectionController member (selection_controller_).
pub trait SelectionControllerDispatch<'scope> {
    fn InitializeSelectionState(&self);
    fn NotifySelectionChanged(&self);
    fn HasExtendedSelection(&self) -> bool;
    fn PassMousePressEventToSubframe(&self, event: &MouseEventWithHitTestResults);
}

/// The frame dispatcher's operations for Blink's MouseEventManager member (mouse_event_manager_).
pub trait MouseEventManagerDispatch<'scope> {
    fn DragSourceEndedAt(&self, event: &WebMouseEvent, operation: DragOperation);
    fn Clear(&self);
    fn SetElementUnderMouse(&self, target: Option<NodeRef>, event: &WebMouseEvent);
    fn NodeChildrenWillBeRemoved(&self, container: &NodeRef);
    fn NodeWillBeRemoved(&self, node: &NodeRef);
    fn HandlePseudoElementRemoval(&self, pseudo: &NodeRef);
    fn UpdateSelectionForMouseDrag(&self);
    fn HandleMousePressEventUpdateStates(&self, event: &WebMouseEvent);
    fn SetMousePressNode(&self, node: NodeRef);
    fn MousePressNode(&self) -> Option<NodeRef>;
    fn SetMouseDownElement(&self, node: Option<NodeRef>);
    fn HandleMouseFocus(&self, result: &Hit, capabilities: &InputDeviceCapabilitiesRef) -> WebInputEventResult;
    fn HandleMousePressEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult;
    fn HandleSvgPanIfNeeded(&self, release: bool);
    fn HandleMouseDraggedEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult;
    fn HandleMouseReleaseEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult;
    fn SetElementUnderMouseAndDispatchMouseUp(&self, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult;
    fn GetElementUnderMouse(&self) -> Option<NodeRef>;
    fn RecomputeMouseHoverStateIfNeeded(&self);
    fn MarkHoverStateDirty(&self);
    fn DispatchContextMenuEvent(&self, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult;
}

/// The frame dispatcher's operations for Blink's KeyboardEventManager member (keyboard_event_manager_).
pub trait KeyboardEventManagerDispatch<'scope> {
    fn HandleAccessKey(&self, event: &WebKeyboardEvent) -> bool;
    fn KeyEvent(&self, event: &WebKeyboardEvent) -> WebInputEventResult;
    fn DefaultKeyboardEventHandler(&self, event: &KeyboardEventRef, mouse_press_node: Option<NodeRef>);
    fn DefaultTabEventHandler(&self, event: &KeyboardEventRef) -> bool;
    fn CapsLockStateMayHaveChanged(&self);
}

/// The frame dispatcher's operations for Blink's PointerEventManager member (pointer_event_manager_).
pub trait PointerEventManagerDispatch<'scope> {
    fn Clear(&self);
    fn NodeChildrenWillBeRemoved(&self, container: &NodeRef);
    fn NodeWillBeRemoved(&self, node: &NodeRef);
    fn HandlePseudoElementRemoval(&self, pseudo: &NodeRef);
    fn CurrentTouchDownElement(&self) -> Option<NodeRef>;
    fn FlushEvents(&self) -> WebInputEventResult;
    fn HandlePointerEvent(&self, event: &WebPointerEvent, coalesced: &[WebPointerEvent], predicted: &[WebPointerEvent]) -> WebInputEventResult;
    fn GetMouseCaptureTarget(&self) -> Option<NodeRef>;
    fn IsAnyTouchActive(&self) -> bool;
    fn SendMouseAndPointerBoundaryEvents(&self, target: Option<NodeRef>, event: &WebMouseEvent);
    fn SendEffectivePanActionAtPointer(&self, event: &WebMouseEvent, node: Option<NodeRef>);
    fn RemoveLastMousePosition(&self);
    fn IsPointerIdActiveOnFrame(&self, id: PointerId, frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>) -> bool;
    fn AppendTouchIdForCanceledPointerDown(&self, id: u32);
    fn IsActive(&self, id: PointerId) -> bool;
    fn SetPointerCapture(&self, id: PointerId, target: &NodeRef) -> bool;
    fn ReleasePointerCapture(&self, id: PointerId, target: &NodeRef) -> bool;
    fn HasPointerCapture(&self, id: PointerId, target: &NodeRef) -> bool;
    fn ElementRemoved(&self, target: &NodeRef);
    fn SendMousePointerEvent(&self, target: Option<NodeRef>, event_type: Type, event: &WebMouseEvent, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent], skip_click: bool) -> WebInputEventResult;
    fn DirectDispatchMousePointerEvent(&self, target: NodeRef, event: &WebMouseEvent, event_type: &str, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent]) -> WebInputEventResult;
    fn ReleaseMousePointerCapture(&self);
}

/// The frame dispatcher's operations for Blink's GestureManager member (gesture_manager_).
pub trait GestureManagerDispatch<'scope> {
    fn HandleTouchDragEnd(&self, event: &WebMouseEvent, operation_is_none: bool);
    fn GetPointerIdFromWebGestureEvent(&self, event: &WebGestureEvent) -> i32;
    fn GetHitTypeForGestureType(&self, event_type: Type) -> u32;
    fn HandleGestureEventInFrame(&self, event: &GestureEventWithHitTestResults<Hit>) -> WebInputEventResult;
}

/// The frame dispatcher's operations for EventHandler's gesture-targeting leaves.
pub trait GestureTargetingDispatch<'scope> {
    fn Now(&self) -> TimeTicks;
    fn InnerNodeFrame(&self, result: &Hit) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    fn NodeFrame(&self, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    fn ParentLocalFrame(&self) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    fn OwnerElement(&self) -> Option<NodeRef>;
    fn HoverElement(&self) -> Option<NodeRef>;
    fn ContentFrameForOwner(&self, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    fn SubframeForActiveUnboundedElement(&self, point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>>;
    fn AdjustmentScales(&self) -> (f32, f32, f32);
    fn FindBestTouchAdjustmentCandidate(&self, candidate: TouchAdjustmentCandidateType, location: &HitTestLocation, result: &Hit) -> Option<(AdjustmentNode, gfx::Point)>;
}

impl FrameSelectionController {
    pub fn MouseDownWasSingleClickInSelection<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.MouseDownWasSingleClickInSelection()
    }
    pub fn InitializeSelectionState<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        SelectionControllerDispatch::InitializeSelectionState(&*turn.Dispatcher(&self.frame_))
    }
    pub fn NotifySelectionChanged<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        SelectionControllerDispatch::NotifySelectionChanged(&*turn.Dispatcher(&self.frame_))
    }
    pub fn HasExtendedSelection<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> bool {
        SelectionControllerDispatch::HasExtendedSelection(&*turn.Dispatcher(&self.frame_))
    }
    pub fn IsSelectionOverLink<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &Hit, event: &WebMouseEvent) -> bool {
        interaction_editing::core::editing::selection_controller::IsSelectionOverLink(event, result.IsOverLink())
    }
    pub fn PassMousePressEventToSubframe<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) {
        SelectionControllerDispatch::PassMousePressEventToSubframe(&*turn.Dispatcher(&self.frame_), event)
    }
}

impl FrameMouseEventManager {
    pub fn DragSourceEndedAt<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, operation: DragOperation) {
        MouseEventManagerDispatch::DragSourceEndedAt(&*turn.Dispatcher(&self.frame_), event, operation)
    }
    pub fn Clear<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        MouseEventManagerDispatch::Clear(&*turn.Dispatcher(&self.frame_))
    }
    pub fn SetElementUnderMouse<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        MouseEventManagerDispatch::SetElementUnderMouse(&*turn.Dispatcher(&self.frame_), target, event)
    }
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, container: &NodeRef) {
        MouseEventManagerDispatch::NodeChildrenWillBeRemoved(&*turn.Dispatcher(&self.frame_), container)
    }
    pub fn NodeWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) {
        MouseEventManagerDispatch::NodeWillBeRemoved(&*turn.Dispatcher(&self.frame_), node)
    }
    pub fn HandlePseudoElementRemoval<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, pseudo: &NodeRef) {
        MouseEventManagerDispatch::HandlePseudoElementRemoval(&*turn.Dispatcher(&self.frame_), pseudo)
    }
    pub fn UpdateSelectionForMouseDrag<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        MouseEventManagerDispatch::UpdateSelectionForMouseDrag(&*turn.Dispatcher(&self.frame_))
    }
    pub fn HandleMousePressEventUpdateStates<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) {
        MouseEventManagerDispatch::HandleMousePressEventUpdateStates(&*turn.Dispatcher(&self.frame_), event)
    }
    pub fn SetMousePressNode<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: NodeRef) {
        MouseEventManagerDispatch::SetMousePressNode(&*turn.Dispatcher(&self.frame_), node)
    }
    pub fn MousePressNode<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        MouseEventManagerDispatch::MousePressNode(&*turn.Dispatcher(&self.frame_))
    }
    pub fn MousePressed<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.MousePressed()
    }
    // Source: mouse_event_manager.cc:1290-1292
    pub fn SetClickCount<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, count: i32) {
        self.state_.SetClickCount(count)
    }
    pub fn SetMouseDownElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: Option<NodeRef>) {
        MouseEventManagerDispatch::SetMouseDownElement(&*turn.Dispatcher(&self.frame_), node)
    }
    // Source: mouse_event_manager.cc:1265-1268
    pub fn InvalidateClick<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.InvalidateClick()
    }
    pub fn HandleMouseFocus<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit, capabilities: &InputDeviceCapabilitiesRef) -> WebInputEventResult {
        MouseEventManagerDispatch::HandleMouseFocus(&*turn.Dispatcher(&self.frame_), result, capabilities)
    }
    pub fn HandleMousePressEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        MouseEventManagerDispatch::HandleMousePressEvent(&*turn.Dispatcher(&self.frame_), event)
    }
    // Source: mouse_event_manager.cc:671-678
    pub fn SetLastKnownMousePosition<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) {
        self.state_.SetLastKnownMousePosition(event)
    }
    pub fn HandleSvgPanIfNeeded<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, release: bool) {
        MouseEventManagerDispatch::HandleSvgPanIfNeeded(&*turn.Dispatcher(&self.frame_), release)
    }
    // Source: mouse_event_manager.cc:1248-1254
    pub fn ClearDragHeuristicState<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ClearDragHeuristicState()
    }
    pub fn HandleMouseDraggedEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        MouseEventManagerDispatch::HandleMouseDraggedEvent(&*turn.Dispatcher(&self.frame_), event)
    }
    // Source: mouse_event_manager.cc:1274-1276
    pub fn ReleaseMousePress<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ReleaseMousePress()
    }
    pub fn HandleMouseReleaseEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        MouseEventManagerDispatch::HandleMouseReleaseEvent(&*turn.Dispatcher(&self.frame_), event)
    }
    // Source: mouse_event_manager.cc:1256-1263
    pub fn HandleMouseReleaseEventUpdateStates<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ClearDragHeuristicState();
        self.state_.InvalidateClick();
        self.selection_.SetMouseDownMayStartSelect(false);
    }
    pub fn SetElementUnderMouseAndDispatchMouseUp<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult {
        MouseEventManagerDispatch::SetElementUnderMouseAndDispatchMouseUp(&*turn.Dispatcher(&self.frame_), target, event)
    }
    pub fn GetElementUnderMouse<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        MouseEventManagerDispatch::GetElementUnderMouse(&*turn.Dispatcher(&self.frame_))
    }
    pub fn MouseDownMayStartDrag<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.MouseDownMayStartDrag()
    }
    // Source: mouse_event_manager.h:155-157
    pub fn SetMouseDownMayStartAutoscroll<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.SetMouseDownMayStartAutoscroll()
    }
    pub fn RecomputeMouseHoverStateIfNeeded<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        MouseEventManagerDispatch::RecomputeMouseHoverStateIfNeeded(&*turn.Dispatcher(&self.frame_))
    }
    pub fn MarkHoverStateDirty<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        MouseEventManagerDispatch::MarkHoverStateDirty(&*turn.Dispatcher(&self.frame_))
    }
    pub fn IsMousePositionUnknown<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.IsMousePositionUnknown()
    }
    // Source: mouse_event_manager.cc:680-682
    pub fn SetLastMousePositionAsUnknown<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.SetLastMousePositionAsUnknown()
    }
    pub fn LastKnownMousePositionInViewport<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> HitTestLocation {
        HitTestLocation::FromPointF(self.state_.LastKnownMousePositionInViewport())
    }
    pub fn LastKnownMouseScreenPosition<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> PointF {
        self.state_.LastKnownMouseScreenPosition()
    }
    pub fn DispatchContextMenuEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult {
        MouseEventManagerDispatch::DispatchContextMenuEvent(&*turn.Dispatcher(&self.frame_), target, event)
    }
}

impl FrameKeyboardEventManager {
    pub fn IsHandlingKeyEvent<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.is_handling_key_event()
    }
    pub fn HandleAccessKey<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebKeyboardEvent) -> bool {
        KeyboardEventManagerDispatch::HandleAccessKey(&*turn.Dispatcher(&self.frame_), event)
    }
    pub fn KeyEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebKeyboardEvent) -> WebInputEventResult {
        KeyboardEventManagerDispatch::KeyEvent(&*turn.Dispatcher(&self.frame_), event)
    }
    pub fn DefaultKeyboardEventHandler<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &KeyboardEventRef, mouse_press_node: Option<NodeRef>) {
        KeyboardEventManagerDispatch::DefaultKeyboardEventHandler(&*turn.Dispatcher(&self.frame_), event, mouse_press_node)
    }
    pub fn DefaultTabEventHandler<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &KeyboardEventRef) -> bool {
        KeyboardEventManagerDispatch::DefaultTabEventHandler(&*turn.Dispatcher(&self.frame_), event)
    }
    pub fn CapsLockStateMayHaveChanged<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        KeyboardEventManagerDispatch::CapsLockStateMayHaveChanged(&*turn.Dispatcher(&self.frame_))
    }
}

impl FramePointerEventManager {
    pub fn Clear<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        PointerEventManagerDispatch::Clear(&*turn.Dispatcher(&self.frame_))
    }
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, container: &NodeRef) {
        PointerEventManagerDispatch::NodeChildrenWillBeRemoved(&*turn.Dispatcher(&self.frame_), container)
    }
    pub fn NodeWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) {
        PointerEventManagerDispatch::NodeWillBeRemoved(&*turn.Dispatcher(&self.frame_), node)
    }
    pub fn HandlePseudoElementRemoval<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, pseudo: &NodeRef) {
        PointerEventManagerDispatch::HandlePseudoElementRemoval(&*turn.Dispatcher(&self.frame_), pseudo)
    }
    pub fn CurrentTouchDownElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        PointerEventManagerDispatch::CurrentTouchDownElement(&*turn.Dispatcher(&self.frame_))
    }
    pub fn FlushEvents<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> WebInputEventResult {
        PointerEventManagerDispatch::FlushEvents(&*turn.Dispatcher(&self.frame_))
    }
    pub fn HandlePointerEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebPointerEvent, coalesced: &[WebPointerEvent], predicted: &[WebPointerEvent]) -> WebInputEventResult {
        PointerEventManagerDispatch::HandlePointerEvent(&*turn.Dispatcher(&self.frame_), event, coalesced, predicted)
    }
    pub fn GetMouseCaptureTarget<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        PointerEventManagerDispatch::GetMouseCaptureTarget(&*turn.Dispatcher(&self.frame_))
    }
    pub fn IsAnyTouchActive<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> bool {
        PointerEventManagerDispatch::IsAnyTouchActive(&*turn.Dispatcher(&self.frame_))
    }
    pub fn SendMouseAndPointerBoundaryEvents<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        PointerEventManagerDispatch::SendMouseAndPointerBoundaryEvents(&*turn.Dispatcher(&self.frame_), target, event)
    }
    pub fn SendEffectivePanActionAtPointer<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, node: Option<NodeRef>) {
        PointerEventManagerDispatch::SendEffectivePanActionAtPointer(&*turn.Dispatcher(&self.frame_), event, node)
    }
    pub fn RemoveLastMousePosition<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        PointerEventManagerDispatch::RemoveLastMousePosition(&*turn.Dispatcher(&self.frame_))
    }
    pub fn IsPointerIdActiveOnFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>) -> bool {
        PointerEventManagerDispatch::IsPointerIdActiveOnFrame(&*turn.Dispatcher(&self.frame_), id, frame)
    }
    pub fn AppendTouchIdForCanceledPointerDown<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: u32) {
        PointerEventManagerDispatch::AppendTouchIdForCanceledPointerDown(&*turn.Dispatcher(&self.frame_), id)
    }
    pub fn IsActive<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId) -> bool {
        PointerEventManagerDispatch::IsActive(&*turn.Dispatcher(&self.frame_), id)
    }
    pub fn SetPointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &NodeRef) -> bool {
        PointerEventManagerDispatch::SetPointerCapture(&*turn.Dispatcher(&self.frame_), id, target)
    }
    pub fn ReleasePointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &NodeRef) -> bool {
        PointerEventManagerDispatch::ReleasePointerCapture(&*turn.Dispatcher(&self.frame_), id, target)
    }
    pub fn HasPointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &NodeRef) -> bool {
        PointerEventManagerDispatch::HasPointerCapture(&*turn.Dispatcher(&self.frame_), id, target)
    }
    pub fn ElementRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: &NodeRef) {
        PointerEventManagerDispatch::ElementRemoved(&*turn.Dispatcher(&self.frame_), target)
    }
    pub fn SendMousePointerEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event_type: Type, event: &WebMouseEvent, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent], skip_click: bool) -> WebInputEventResult {
        PointerEventManagerDispatch::SendMousePointerEvent(&*turn.Dispatcher(&self.frame_), target, event_type, event, coalesced, predicted, skip_click)
    }
    pub fn DirectDispatchMousePointerEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: NodeRef, event: &WebMouseEvent, event_type: &str, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent]) -> WebInputEventResult {
        PointerEventManagerDispatch::DirectDispatchMousePointerEvent(&*turn.Dispatcher(&self.frame_), target, event, event_type, coalesced, predicted)
    }
    pub fn ReleaseMousePointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        PointerEventManagerDispatch::ReleaseMousePointerCapture(&*turn.Dispatcher(&self.frame_))
    }
}

impl FrameGestureManager {
    pub fn HandleTouchDragEnd<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, operation_is_none: bool) {
        GestureManagerDispatch::HandleTouchDragEnd(&*turn.Dispatcher(&self.frame_), event, operation_is_none)
    }
    pub fn GetPointerIdFromWebGestureEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebGestureEvent) -> i32 {
        GestureManagerDispatch::GetPointerIdFromWebGestureEvent(&*turn.Dispatcher(&self.frame_), event)
    }
    // Source: gesture_manager.cc GestureManager::Clear
    pub fn Clear<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.Clear()
    }
    pub fn GetHitTypeForGestureType<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event_type: Type) -> u32 {
        GestureManagerDispatch::GetHitTypeForGestureType(&*turn.Dispatcher(&self.frame_), event_type)
    }
    pub fn HandleGestureEventInFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &GestureEventWithHitTestResults<Hit>) -> WebInputEventResult {
        GestureManagerDispatch::HandleGestureEventInFrame(&*turn.Dispatcher(&self.frame_), event)
    }
    // Source: gesture_manager.h GestureContextMenuDeferred
    pub fn GestureContextMenuDeferred<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.GestureContextMenuDeferred()
    }
    // Source: gesture_manager.cc GestureManager::ResetLongTapContextMenuStates
    pub fn ResetLongTapContextMenuStates<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ResetLongTapContextMenuStates()
    }
}

impl FrameGestureTargeting {
    pub fn Now<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> TimeTicks {
        GestureTargetingDispatch::Now(&*turn.Dispatcher(&self.frame_))
    }
    pub fn InnerNodeFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        GestureTargetingDispatch::InnerNodeFrame(&*turn.Dispatcher(&self.frame_), result)
    }
    pub fn NodeFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        GestureTargetingDispatch::NodeFrame(&*turn.Dispatcher(&self.frame_), node)
    }
    pub fn ParentLocalFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        GestureTargetingDispatch::ParentLocalFrame(&*turn.Dispatcher(&self.frame_))
    }
    pub fn OwnerElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        GestureTargetingDispatch::OwnerElement(&*turn.Dispatcher(&self.frame_))
    }
    pub fn HoverElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        GestureTargetingDispatch::HoverElement(&*turn.Dispatcher(&self.frame_))
    }
    pub fn ContentFrameForOwner<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        GestureTargetingDispatch::ContentFrameForOwner(&*turn.Dispatcher(&self.frame_), node)
    }
    pub fn SubframeForActiveUnboundedElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>> {
        GestureTargetingDispatch::SubframeForActiveUnboundedElement(&*turn.Dispatcher(&self.frame_), point)
    }
    pub fn AdjustmentScales<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> (f32, f32, f32) {
        GestureTargetingDispatch::AdjustmentScales(&*turn.Dispatcher(&self.frame_))
    }
    pub fn IsOverResizer<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> bool {
        result.IsOverResizer()
    }
    pub fn FindBestTouchAdjustmentCandidate<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, candidate: TouchAdjustmentCandidateType, location: &HitTestLocation, result: &Hit) -> Option<(AdjustmentNode, gfx::Point)> {
        GestureTargetingDispatch::FindBestTouchAdjustmentCandidate(&*turn.Dispatcher(&self.frame_), candidate, location, result)
    }
    pub fn ResolveRectBasedTest<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &mut Hit, node: &AdjustmentNode, point: PhysicalOffset) -> HitTestLocation {
        result.ResolveRectBasedTest(node, point)
    }
}
