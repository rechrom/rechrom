//! EventHandler's manager members (event_handler.h:424-461: Member<
//! SelectionController>, Member<MouseEventManager>, Member<
//! KeyboardEventManager>, Member<PointerEventManager>, Member<GestureManager>)
//! and its gesture-targeting leaves (event_handler.cc:1826-2182).
//!
//! Each member is constructed once per frame (event_handler.cc:269-302) over
//! the frame's retained manager state and takes the input's turn per call.
//! Reads of the retained state are answered here. PointerEventManager runs
//! here over its retained state and the frame's pointer interfaces
//! ([`PointerEventManagerFrame`]), which the turn's dispatcher lends for one
//! call; the operations that still run on the frame's facade dispatcher
//! (focus, selection, defaults, drag) are the frame dispatcher's `*Dispatch`
//! interfaces, which the turn lends as part of [`LocalFrameEventDispatch`].
//! Core names no facade type.

use std::rc::Rc;

use super::event_handler::{
    gesture::UnboundedGestureTarget, EventHandlerFrame, EventHandlerTurn, HitTestResult as Hit,
    MouseEventWithHitTestResults, NodeRef,
};
use super::gesture_manager::{GestureEventWithHitTestResults, GestureManagerState};
use super::keyboard_event_manager::KeyboardEventManagerState;
use super::mouse_event_manager::{
    MouseBoundaryEventDispatchPort, MouseEventManager, MouseEventManagerState, PointerTypeName,
};
use super::pointer_event_manager::{
    PointerEventDOMPort, PointerEventEnvironment, PointerEventFeatures, PointerEventManager,
    PointerEventManagerState, PointerMouseManager,
};
use super::touch_event_manager::{TouchEventEnvironment, TouchEventManager, TouchEventManagerState};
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
    pub pointer: Rc<PointerEventManagerState>,
    /// PointerEventManager's touch_event_manager_ state.
    pub touch: Rc<TouchEventManagerState>,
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
        let pointer = Rc::new(FramePointerEventManager {
            frame_: frame.clone(),
            state_: states.pointer,
            touch_: states.touch,
        });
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
            pointer_event_manager: pointer.clone(),
            gesture_manager: Rc::new(FrameGestureManager {
                frame_: frame.clone(),
                state_: states.gesture,
                pointer_event_manager_: pointer,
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
    state_: Rc<PointerEventManagerState>,
    /// touch_event_manager_'s retained state.
    touch_: Rc<TouchEventManagerState>,
}
/// Blink's GestureManager member of EventHandler (gesture_manager_).
pub struct FrameGestureManager {
    frame_: Rc<()>,
    state_: Rc<GestureManagerState>,
    /// The frame EventHandler's PointerEventManager (gesture_manager.h
    /// pointer_event_manager_).
    pointer_event_manager_: Rc<FramePointerEventManager>,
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
    fn UpdateSelectionForMouseDrag(&self);
    fn HandleMouseFocus(&self, result: &Hit, capabilities: &InputDeviceCapabilitiesRef) -> WebInputEventResult;
    fn HandleMousePressEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult;
    fn HandleSvgPanIfNeeded(&self, release: bool);
    fn HandleMouseDraggedEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult;
    fn HandleMouseReleaseEvent(&self, event: &MouseEventWithHitTestResults) -> WebInputEventResult;
    fn RecomputeMouseHoverStateIfNeeded(&self);
}

/// The frame dispatcher's operations for Blink's KeyboardEventManager member (keyboard_event_manager_).
pub trait KeyboardEventManagerDispatch<'scope> {
    fn HandleAccessKey(&self, event: &WebKeyboardEvent) -> bool;
    fn KeyEvent(&self, event: &WebKeyboardEvent) -> WebInputEventResult;
    fn DefaultKeyboardEventHandler(&self, event: &KeyboardEventRef, mouse_press_node: Option<NodeRef>);
    fn DefaultTabEventHandler(&self, event: &KeyboardEventRef) -> bool;
    fn CapsLockStateMayHaveChanged(&self);
}

/// The frame dispatcher's operations for Blink's GestureManager member (gesture_manager_).
pub trait GestureManagerDispatch<'scope> {
    fn HandleTouchDragEnd(&self, event: &WebMouseEvent, operation_is_none: bool);
    fn HandleGestureEventInFrame(&self, event: &GestureEventWithHitTestResults<Hit>) -> WebInputEventResult;
}

/// The frame dispatcher's operations for EventHandler's gesture-targeting leaves.
pub trait GestureTargetingDispatch<'scope> {
    fn SubframeForActiveUnboundedElement(&self, point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>>;
}

/// The frame's interfaces PointerEventManager is constructed over
/// (pointer_event_manager.cc:74-80: its frame_, touch_event_manager_'s frame
/// and mouse_event_manager_), lent by the input's turn for one member call
/// ([`LocalFrameEventDispatch::PointerFrame`]). The member keeps the
/// manager's retained state, including pointer_event_factory_.
pub trait PointerEventManagerFrame:
    PointerEventDOMPort + PointerEventEnvironment + TouchEventEnvironment + PointerMouseManager
{
    /// MouseEventManager's dispatch of the frame's mouse events
    /// (mouse_event_manager.cc:376-526).
    fn MouseBoundaryDispatch(&self) -> Rc<dyn MouseBoundaryEventDispatchPort + '_>;
    /// Releases the frame's scrollbar and resize-area projections the
    /// manager's captures name, with PointerEventManager::Clear.
    fn ClearScrollControls(&self);
    /// touch_adjustment::FindBestTouchAdjustmentCandidate over the frame's
    /// list-based result (event_handler.cc:1706-1749).
    fn FindBestTouchAdjustmentCandidate(
        &self,
        candidate: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &Hit,
    ) -> Option<(AdjustmentNode, gfx::Point)>;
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
    // Source: mouse_event_manager.cc:541-546 SetElementUnderMouse, over the
    // frame's mouse boundary dispatch.
    pub fn SetElementUnderMouse<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let target = target.and_then(|node| dispatcher.EventTargetForNode(&node));
        let Some(frame) = dispatcher.PointerFrame() else {
            return;
        };
        PointerMouseManager::SetElementUnderMouse(&*frame, target, event)
    }
    // Source: mouse_event_manager.cc NodeChildrenWillBeRemoved.
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, container: &NodeRef) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(target) = dispatcher.EventTargetForNode(container) else {
            return;
        };
        MouseEventManager::WithState(self.state_.clone()).NodeChildrenWillBeRemovedWithRelations(
            dispatcher.NodeRelations(),
            foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled(),
            &target,
        )
    }
    // Source: mouse_event_manager.cc NodeWillBeRemoved.
    pub fn NodeWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(target) = dispatcher.EventTargetForNode(node) else {
            return;
        };
        MouseEventManager::WithState(self.state_.clone()).NodeWillBeRemovedWithRelations(
            dispatcher.NodeRelations(),
            foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled(),
            &target,
        )
    }
    // Source: mouse_event_manager.cc HandlePseudoElementRemoval.
    pub fn HandlePseudoElementRemoval<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, pseudo: &NodeRef) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(target) = dispatcher.EventTargetForNode(pseudo) else {
            return;
        };
        MouseEventManager::WithState(self.state_.clone()).HandlePseudoElementRemovalWithRelations(
            dispatcher.NodeRelations(),
            foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled(),
            &target,
        )
    }
    pub fn UpdateSelectionForMouseDrag<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        MouseEventManagerDispatch::UpdateSelectionForMouseDrag(&*turn.Dispatcher(&self.frame_))
    }
    // Source: mouse_event_manager.cc HandleMousePressEventUpdateStates: the
    // mouse-down position is frame_->View()->ConvertFromRootFrame(
    // gfx::ToFlooredPoint(event.PositionInRootFrame())), and the click is
    // invalidated without a view.
    pub fn HandleMousePressEventUpdateStates<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) {
        let frame = turn.Frame(&self.frame_);
        let view = frame.HitTesting();
        let mouse_down = view.HasView().then(|| {
            let p = event.PositionInRootFrame();
            let p = view.ConvertFromRootFrame(gfx::Point::new(p.x().floor() as i32, p.y().floor() as i32));
            PointF::new(p.x() as f32, p.y() as f32)
        });
        self.state_.HandleMousePressEventUpdateStates(event, mouse_down);
        self.selection_.SetMouseDownMayStartSelect(false);
    }
    // Source: mouse_event_manager.h SetMousePressNode (mouse_press_node_).
    pub fn SetMousePressNode<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: NodeRef) {
        let target = turn.Dispatcher(&self.frame_).EventTargetForNode(&node);
        self.state_.SetMousePressNode(target.as_ref())
    }
    // Source: mouse_event_manager.h MousePressNode.
    pub fn MousePressNode<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        let target = self.state_.MousePressNode()?;
        turn.Dispatcher(&self.frame_).NodeForEventTarget(&target)
    }
    pub fn MousePressed<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.MousePressed()
    }
    // Source: mouse_event_manager.cc:1290-1292
    pub fn SetClickCount<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, count: i32) {
        self.state_.SetClickCount(count)
    }
    // Source: mouse_event_manager.h SetMouseDownElement (mouse_down_element_).
    pub fn SetMouseDownElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: Option<NodeRef>) {
        let target = node.and_then(|node| turn.Dispatcher(&self.frame_).EventTargetForNode(&node));
        self.state_.SetMouseDownElement(target.as_ref())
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
    // Source: mouse_event_manager.cc:532-539
    pub fn SetElementUnderMouseAndDispatchMouseUp<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let target = target.and_then(|node| dispatcher.EventTargetForNode(&node));
        let Some(frame) = dispatcher.PointerFrame() else {
            return WebInputEventResult::kNotHandled;
        };
        PointerMouseManager::SetElementUnderMouse(&*frame, target.clone(), event);
        PointerMouseManager::DispatchMouseEvent(
            &*frame,
            target,
            "mouseup",
            event,
            &self.state_.LastKnownMousePositionInRootFrame(),
        )
        .1
    }
    // Source: mouse_event_manager.cc:528-530
    pub fn GetElementUnderMouse<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        let target = self.state_.GetElementUnderMouse()?;
        turn.Dispatcher(&self.frame_).NodeForEventTarget(&target)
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
    // Source: mouse_event_manager.cc:432-435
    pub fn MarkHoverStateDirty<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        debug_assert!(turn.Frame(&self.frame_).IsLocalRoot());
        self.state_.MarkHoverStateDirty()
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
    // Source: mouse_event_manager.cc:1130-1163 DispatchMouseEvent of
    // kContextmenu at the last known mouse position.
    pub fn DispatchContextMenuEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) -> WebInputEventResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let target = target.and_then(|node| dispatcher.EventTargetForNode(&node));
        let Some(frame) = dispatcher.PointerFrame() else {
            return WebInputEventResult::kNotHandled;
        };
        let dispatch = frame.MouseBoundaryDispatch();
        MouseEventManager::WithState(self.state_.clone())
            .DispatchContextMenuEventWithDispatch(
                &*dispatch,
                target.as_ref(),
                event,
                Some(self.state_.LastKnownMousePositionInRootFrame()),
                event.pointer_properties.id,
                PointerTypeName(event.pointer_properties.pointer_type),
            )
            .1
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
    /// PointerEventManager over the member's retained state (its
    /// pointer_event_factory_, element-under-pointer and capture maps, and
    /// touch_event_manager_'s state) and the frame's interfaces lent for
    /// this call (pointer_event_manager.cc:74-92).
    fn Manager<'f>(&self, frame: &Rc<dyn PointerEventManagerFrame + 'f>) -> PointerEventManager<'f> {
        let touch = Rc::new(TouchEventManager::WithState(self.touch_.clone(), frame.clone()));
        PointerEventManager::WithState(
            self.state_.clone(),
            frame.clone(),
            touch,
            frame.clone(),
            frame.clone(),
            PointerEventFeatures::FromRuntimeEnabledFeatures(),
        )
    }
    /// Runs `run` on the frame's PointerEventManager for the input's turn;
    /// `rejected` when the frame lends no pointer interfaces.
    fn With<'scope, T>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        rejected: T,
        run: impl FnOnce(&PointerEventManager<'_>) -> T,
    ) -> T {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(frame) = dispatcher.PointerFrame() else {
            return rejected;
        };
        let manager = self.Manager(&frame);
        run(&manager)
    }
    // Source: pointer_event_manager.cc:95-114
    pub fn Clear<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(frame) = dispatcher.PointerFrame() else {
            return;
        };
        self.Manager(&frame).Clear();
        frame.ClearScrollControls();
    }
    // Source: pointer_event_manager.cc NodeChildrenWillBeRemoved.
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, container: &NodeRef) {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(container) else {
            return;
        };
        self.With(turn, (), |manager| manager.NodeChildrenWillBeRemoved(&target))
    }
    // Source: pointer_event_manager.cc NodeWillBeRemoved.
    pub fn NodeWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(node) else {
            return;
        };
        self.With(turn, (), |manager| manager.NodeWillBeRemoved(&target))
    }
    // Source: pointer_event_manager.cc:342-349
    pub fn HandlePseudoElementRemoval<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, pseudo: &NodeRef) {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(pseudo) else {
            return;
        };
        self.With(turn, (), |manager| manager.HandlePseudoElementRemoval(&target))
    }
    // Source: pointer_event_manager.cc:1555-1557; touch_event_manager.cc:692-697
    // (the single touch point's target, when it is an Element).
    pub fn CurrentTouchDownElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        let target = self.touch_.CurrentTouchDownTarget()?;
        turn.Dispatcher(&self.frame_)
            .NodeForEventTarget(&target)
            .filter(|node| node.IsElementNode())
    }
    // Source: pointer_event_manager.cc:693-695
    pub fn FlushEvents<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> WebInputEventResult {
        self.With(turn, WebInputEventResult::kNotHandled, |manager| manager.FlushEvents())
    }
    // Source: pointer_event_manager.cc:697-874
    pub fn HandlePointerEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebPointerEvent, coalesced: &[WebPointerEvent], predicted: &[WebPointerEvent]) -> WebInputEventResult {
        self.With(turn, WebInputEventResult::kNotHandled, |manager| {
            manager.HandlePointerEvent(event, coalesced, predicted)
        })
    }
    // Source: pointer_event_manager.cc:1549-1553
    pub fn GetPointerIdForTouchGesture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, unique_touch_event_id: u32) -> PointerId {
        self.With(turn, 0, |manager| manager.GetPointerIdForTouchGesture(unique_touch_event_id))
    }
    // Source: pointer_event_manager.cc:1475-1482
    pub fn GetMouseCaptureTarget<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        let target = self.state_.GetMouseCaptureTarget()?;
        turn.Dispatcher(&self.frame_).NodeForEventTarget(&target)
    }
    // Source: pointer_event_manager.cc:1506-1509; touch_event_manager.cc:688-690
    pub fn IsAnyTouchActive<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.touch_.IsAnyTouchActive()
    }
    // Source: pointer_event_manager.cc:238-263
    pub fn SendMouseAndPointerBoundaryEvents<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        let target = target.and_then(|node| turn.Dispatcher(&self.frame_).EventTargetForNode(&node));
        self.With(turn, (), |manager| manager.SendMouseAndPointerBoundaryEvents(target, event))
    }
    // Source: event_handler.cc:1225-1233 (the flattened mouse event becomes a
    // pointer move, keeping its coordinates and sample time);
    // pointer_event_manager.cc:1038-1068.
    pub fn SendEffectivePanActionAtPointer<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, node: Option<NodeRef>) {
        let target = node.and_then(|node| turn.Dispatcher(&self.frame_).EventTargetForNode(&node));
        let event = WebPointerEvent::FromMouse(Type::kPointerMove, &event.FlattenTransform());
        self.With(turn, (), |manager| manager.SendEffectivePanActionAtPointer(&event, target))
    }
    // Source: pointer_event_manager.cc:1545-1547
    pub fn RemoveLastMousePosition<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.RemoveLastMousePosition()
    }
    // Source: pointer_event_manager.cc:1493-1504: the element under the
    // pointer belongs to `frame` (its GetDocument().GetFrame()).
    pub fn IsPointerIdActiveOnFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>) -> bool {
        let Some(target) = self.state_.ElementUnderPointer(id) else {
            return false;
        };
        Rc::ptr_eq(&frame.Identity(), &self.frame_)
            && turn.Dispatcher(&self.frame_).NodeForEventTarget(&target).is_some()
    }
    // Source: pointer_event_manager.cc:1484-1487
    pub fn AppendTouchIdForCanceledPointerDown<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, id: u32) {
        self.state_.AppendTouchIdForCanceledPointerDown(id)
    }
    // Source: pointer_event_manager.cc:1489-1491
    pub fn IsActive<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, id: PointerId) -> bool {
        self.state_.IsActive(id)
    }
    // Source: pointer_event_manager.cc:1436-1443
    pub fn SetPointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &NodeRef) -> bool {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(target) else {
            return false;
        };
        self.state_.SetPointerCapture(id, target)
    }
    // Source: pointer_event_manager.cc:1445-1459
    pub fn ReleasePointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &NodeRef) -> bool {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(target) else {
            return false;
        };
        self.state_.ReleasePointerCapture(id, &target)
    }
    // Source: pointer_event_manager.cc:1465-1469
    pub fn HasPointerCapture<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &NodeRef) -> bool {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(target) else {
            return false;
        };
        self.state_.HasPointerCapture(id, &target)
    }
    // Source: pointer_event_manager.cc ElementRemoved
    // (RemoveTargetFromPointerCapturingMapping over the pending captures).
    pub fn ElementRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: &NodeRef) {
        if let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(target) {
            self.state_.ElementRemoved(&target)
        }
    }
    // Source: pointer_event_manager.cc:1327-1410
    pub fn SendMousePointerEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event_type: Type, event: &WebMouseEvent, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent], skip_click: bool) -> WebInputEventResult {
        let target = target.and_then(|node| turn.Dispatcher(&self.frame_).EventTargetForNode(&node));
        self.With(turn, WebInputEventResult::kNotHandled, |manager| {
            manager.SendMousePointerEvent(target, event_type, event, coalesced, predicted, skip_click)
        })
    }
    // Source: pointer_event_manager.cc:1103-1129
    pub fn DirectDispatchMousePointerEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: NodeRef, event: &WebMouseEvent, event_type: &str, coalesced: &[WebMouseEvent], predicted: &[WebMouseEvent]) -> WebInputEventResult {
        let Some(target) = turn.Dispatcher(&self.frame_).EventTargetForNode(&target) else {
            return WebInputEventResult::kNotHandled;
        };
        self.With(turn, WebInputEventResult::kNotHandled, |manager| {
            manager.DirectDispatchMousePointerEvent(target, event, event_type, coalesced, predicted)
        })
    }
    // Source: pointer_event_manager.cc:1461-1463
    pub fn ReleaseMousePointerCapture<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ReleaseMousePointerCapture()
    }
}

impl FrameGestureManager {
    pub fn HandleTouchDragEnd<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, operation_is_none: bool) {
        GestureManagerDispatch::HandleTouchDragEnd(&*turn.Dispatcher(&self.frame_), event, operation_is_none)
    }
    // Source: gesture_manager.cc GestureManager::GetPointerIdFromWebGestureEvent
    pub fn GetPointerIdFromWebGestureEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebGestureEvent) -> i32 {
        let frame = turn.Frame(&self.frame_);
        if !frame.IsLocalRoot() {
            return frame
                .LocalFrameRoot()
                .Handler()
                .GestureManager()
                .GetPointerIdFromWebGestureEvent(turn, event);
        }
        if event.primary_unique_touch_event_id == 0 {
            return 0;
        }
        self.pointer_event_manager_
            .GetPointerIdForTouchGesture(turn, event.primary_unique_touch_event_id)
    }
    // Source: gesture_manager.cc GestureManager::Clear
    pub fn Clear<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.Clear()
    }
    // Source: gesture_manager.cc GestureManager::GetHitTypeForGestureType
    // (frame_->GetDocument()->GetActiveElement() for kGestureTapCancel).
    pub fn GetHitTypeForGestureType<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event_type: Type) -> u32 {
        super::gesture_manager::GetHitTypeForGestureType(
            event_type,
            turn.Dispatcher(&self.frame_).HasActiveElement(),
        )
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
    /// base::TimeTicks::Now() on the frame's event clock.
    pub fn Now<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> TimeTicks {
        turn.Dispatcher(&self.frame_).Clock().Now()
    }
    /// The inner node's Document's frame (event_handler.cc:1826-1868).
    pub fn InnerNodeFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.NodeFrame(turn, result.InnerNode()?)
    }
    /// node.GetDocument().GetFrame() (event_handler.cc:1875-1933).
    pub fn NodeFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.Frame(&self.frame_).NodeFrame(node)
    }
    /// DynamicTo<LocalFrame>(frame->Tree().Parent()) (event_handler.cc:1938-2026).
    pub fn ParentLocalFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.Frame(&self.frame_).ParentLocalFrame()
    }
    /// frame->DeprecatedLocalOwner() (event_handler.cc:1938-2026).
    pub fn OwnerElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        turn.Frame(&self.frame_).OwnerElement()
    }
    /// frame_->GetDocument()->HoverElement().
    pub fn HoverElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        turn.Dispatcher(&self.frame_).HoverElement()
    }
    /// DynamicTo<LocalFrame>(HTMLFrameOwnerElement::ContentFrame())
    /// (event_handler.cc:1875-1933,1938-2026).
    pub fn ContentFrameForOwner<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.Frame(&self.frame_).ContentFrameForOwner(node)
    }
    pub fn SubframeForActiveUnboundedElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>> {
        GestureTargetingDispatch::SubframeForActiveUnboundedElement(&*turn.Dispatcher(&self.frame_), point)
    }
    // Source: event_handler.cc:1706-1749 (GetHitTestRectForAdjustment's scales).
    pub fn AdjustmentScales<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> (f32, f32, f32) {
        turn.Frame(&self.frame_).TouchAdjustmentScales()
    }
    pub fn IsOverResizer<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> bool {
        result.IsOverResizer()
    }
    // Source: event_handler.cc:1706-1749 (touch_adjustment's candidate over
    // the frame's list-based result).
    pub fn FindBestTouchAdjustmentCandidate<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, candidate: TouchAdjustmentCandidateType, location: &HitTestLocation, result: &Hit) -> Option<(AdjustmentNode, gfx::Point)> {
        turn.Dispatcher(&self.frame_)
            .PointerFrame()?
            .FindBestTouchAdjustmentCandidate(candidate, location, result)
    }
    pub fn ResolveRectBasedTest<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &mut Hit, node: &AdjustmentNode, point: PhysicalOffset) -> HitTestLocation {
        result.ResolveRectBasedTest(node, point)
    }
}
