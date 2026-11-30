//! EventHandler's manager members (event_handler.h:424-461: Member<
//! SelectionController>, Member<MouseEventManager>, Member<
//! KeyboardEventManager>, Member<PointerEventManager>, Member<GestureManager>)
//! and its gesture-targeting leaves (event_handler.cc:1826-2182).
//!
//! Each member is constructed once per frame (event_handler.cc:269-302) over
//! the frame's retained manager state and takes the input's turn per call.
//! Reads of the retained state are answered here. Each member runs its
//! translated manager here over its retained state and one frame interface
//! the turn's dispatcher lends for one call ([`LocalFrameEventDispatch`]):
//! [`KeyboardEventManagerFrame`], [`MouseEventManagerFrame`] and
//! [`SelectionControllerFrame`] (which lends the translated
//! SelectionController, specialized on the frame's selection positions).
//! PointerEventManager and GestureManager are constructed here over the
//! frame's pointer frame (core `pointer_event_manager_frame`). Core names no
//! facade type.

use std::rc::Rc;

use super::event_handler::{
    gesture::UnboundedGestureTarget, EventHandlerFrame, EventHandlerTurn, HitTestResult as Hit,
    MouseEventWithHitTestResults, NodeRef,
};
use super::gesture_manager::{
    GestureEventWithHitTestResults, GestureFeatures, GestureFrame, GestureHitResult, GestureManager,
    GestureManagerState, GestureMouse, GesturePointer, GesturePointerIdLookup,
    GestureScrollableArea, GestureSelection, GestureSettings,
};
use super::event_handler::LocalFrameEventDispatch;
use interaction_event_dispatch::core::dom::events::{
    event::EventRef, event_dispatch_result::DispatchEventResult,
};
use interaction_event_dispatch::core::events::pointer_event_factory::PointerTargetRef;
use interaction_event_dispatch::core::events::ui_event::AbstractViewRef;
use super::mouse_event_manager::DragHandlingResult;
use super::mouse_drag_frame::{DragHit, FrameMouseDrag};
use super::keyboard_event_manager::{
    KeyboardEventManager, KeyboardEventManagerState, KeyboardFrame, KeyboardManagerKeycodeConverter,
    KeyboardStringOperations,
};
use super::mouse_event_manager::{
    MouseDefaultHitTest,
    MouseDraggedDefaultPort, MouseEventManager, MouseEventManagerState, MouseFeatures,
    MouseFocusHitTest, MouseFocusPorts, MouseFrameViewPort, MousePressDefaultPort, MousePressFrame,
    MouseReleaseDefaultPort, PointerTypeName,
};
use interaction_editing::core::editing::selection_controller::{
    MouseEventWithSelectionHit, PreparedSelectionGeometry, SelectionControllerEntry,
};
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
use interaction_focus::core::page::focus_controller::FocusDispatchScope;
use interaction_scrolling::core::input::scroll_manager::ScrollManager;
use super::pointer_event_manager::{
    PointerEventFeatures, PointerEventManager,
    PointerEventManagerState, PointerMouseManager,
};
use super::pointer_event_manager::MousePointerEventDispatchPort;
use super::pointer_event_manager_frame::FramePointerFrame;
use super::touch_event_manager::{TouchEventManager, TouchEventManagerState};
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
    /// EventHandler's drop target state (event_handler.h:437-440).
    pub drag_state: Rc<super::event_handler_drag::EventHandlerDragState>,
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
    /// EventHandler's drop target state (event_handler.h:437-440).
    pub drag_state: Rc<super::event_handler_drag::EventHandlerDragState>,
}

impl EventHandlerManagers {
    /// EventHandler's constructor order (event_handler.cc:269-302).
    pub fn new(frame: Rc<()>, states: EventHandlerManagerStates) -> Self {
        let pointer = Rc::new(FramePointerEventManager {
            frame_: frame.clone(),
            state_: states.pointer,
            touch_: states.touch,
            mouse_: states.mouse.clone(),
        });
        let selection_controller = Rc::new(FrameSelectionController {
            frame_: frame.clone(),
            state_: states.selection.clone(),
        });
        Self {
            selection_controller: selection_controller.clone(),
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
                selection_controller_: selection_controller,
            }),
            gesture_targeting: Rc::new(FrameGestureTargeting { frame_: frame }),
            drag_state: states.drag_state,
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
    /// The frame EventHandler's MouseEventManager state
    /// (pointer_event_manager.h mouse_event_manager_).
    mouse_: Rc<MouseEventManagerState>,
}
/// Blink's GestureManager member of EventHandler (gesture_manager_).
pub struct FrameGestureManager {
    frame_: Rc<()>,
    state_: Rc<GestureManagerState>,
    /// The frame EventHandler's PointerEventManager (gesture_manager.h
    /// pointer_event_manager_).
    pointer_event_manager_: Rc<FramePointerEventManager>,
    /// The frame EventHandler's SelectionController (gesture_manager.h
    /// selection_controller_; gesture_manager.cc:62-70).
    selection_controller_: Rc<FrameSelectionController>,
}
/// EventHandler's gesture-targeting leaves for one frame.
pub struct FrameGestureTargeting {
    frame_: Rc<()>,
}

/// The frame's interfaces KeyboardEventManager is constructed over
/// (keyboard_event_manager.cc:193-201: its frame_ and scroll_manager_, with
/// the KeycodeConverter of the input's key), lent by the input's turn for one
/// member call ([`LocalFrameEventDispatch::KeyboardFrame`]). The member keeps
/// the manager's retained state.
pub trait KeyboardEventManagerFrame<'f> {
    /// The LocalFrame the manager reaches (its Document, Page and Editor).
    fn Frame(&self) -> Rc<dyn KeyboardFrame<'f> + 'f>;
    /// The frame's ScrollManager (scroll_manager_).
    fn ScrollManager(&self) -> Rc<ScrollManager>;
    /// ui::KeycodeConverter for the input's current key.
    fn KeycodeConverter(&self) -> Rc<dyn KeyboardManagerKeycodeConverter>;
    /// The frame's focus event dispatch, which focus navigation runs in.
    fn FocusScope(&self) -> FocusDispatchScope<'_>;
    /// Sets the Editor's pending edit commands of the key being handled
    /// (WebFrameWidgetImpl::edit_commands_, web_frame_widget_impl.cc:
    /// 4164-4185), consumed once by Editor::HandleKeyboardEvent.
    fn SetEditCommandsForCurrentKey(&self);
    /// Clears them when the KeyEvent returns.
    fn ClearEditCommands(&self);
}

/// Blink's SelectionController of the frame (selection_controller_), over
/// the member's retained state and the frame's FrameSelection and selection
/// geometry, lent for one call ([`LocalFrameEventDispatch::SelectionFrame`]).
/// The controller is specialized on the frame's selection positions, so the
/// frame constructs it and lends its entry points.
pub trait SelectionControllerFrame {
    /// Runs `run` on the frame's SelectionController and the geometry
    /// preparation it uses.
    fn WithController(
        &self,
        run: &mut dyn FnMut(&dyn SelectionControllerEntry<Hit>, &dyn PreparedSelectionGeometry),
    );
    /// Restores the focused text control's cached selection after a mouse
    /// transaction published the selection's DOM endpoints (Rechrom keeps a
    /// text control's selection as UTF-16 offsets on the control).
    fn ActivateFocusedTextControlSelection(&self);
    /// The document marker annotation at `result`'s position over the
    /// frame's selection geometry (AnnotationAgentImpl::IsOverAnnotation,
    /// annotation_agent_impl.cc).
    fn AnnotationAtHit(
        &self,
        result: &Hit,
    ) -> Option<interaction_editing::core::editing::selection_hit_test::MarkerAnnotationType>;
}

/// MouseEventManager's press/release/drag hit (mouse_event_manager.cc:
/// 684-939: the event's HitTestResult, its inner node and the extending-
/// selection predicate of SelectionController).
pub struct MouseDefaultEvent<'a> {
    pub event: &'a WebMouseEvent,
    pub result: &'a Hit,
    pub inner_node: Option<EventTargetRef>,
    /// The hit's node is user-draggable (IsUserNodeDraggable).
    pub draggable: bool,
}
impl MouseDefaultHitTest for MouseDefaultEvent<'_> {
    fn DefaultEvent(&self) -> &WebMouseEvent {
        self.event
    }
    fn DefaultInnerNode(&self) -> Option<EventTargetRef> {
        self.inner_node.clone()
    }
    fn DefaultIsSelectionOverLink(&self) -> bool {
        interaction_editing::core::editing::selection_controller::IsSelectionOverLink(
            self.event,
            self.result.IsOverLink(),
        )
    }
    fn DefaultIsExtendingSelection(&self) -> bool {
        interaction_editing::core::editing::selection_controller::IsExtendingSelection(
            self.event,
            self.result.IsOverLink(),
            self.result.GetImage().is_some(),
            self.draggable,
        )
    }
}

/// The frame's interfaces MouseEventManager's press, release and drag
/// defaults run over (mouse_event_manager.cc:684-939: the frame's view,
/// selection controller, drag and autoscroll).
pub trait MouseDefaultFramePorts<'h>:
    MousePressDefaultPort<MouseDefaultEvent<'h>>
    + MouseReleaseDefaultPort<MouseDefaultEvent<'h>>
    + MouseDraggedDefaultPort<MouseDefaultEvent<'h>>
{
    /// The hit's inner node as the frame's EventTarget.
    fn InnerNode(&self, result: &Hit) -> Option<EventTargetRef>;
    /// IsUserNodeDraggable(hit) (selection_controller.cc).
    fn IsUserNodeDraggable(&self, result: &Hit) -> bool;
}

/// The frame's interfaces MouseEventManager is constructed over
/// (mouse_event_manager.cc:120-133: its frame_ and the frame's focus and
/// selection owners), lent by the input's turn for one member call
/// ([`LocalFrameEventDispatch::MouseFrame`]). The member keeps the manager's
/// retained state; its drag transaction is core's
/// [`FrameMouseDrag`](super::mouse_drag_frame::FrameMouseDrag).
pub trait MouseEventManagerFrame {
    /// Runs `run` over the frame's focus owners and `result`'s scrollbar
    /// (mouse_event_manager.cc:541-639).
    fn WithFocusPorts(
        &self,
        result: &Hit,
        run: &mut dyn FnMut(&MouseFocusPorts<'_>, &dyn MouseFocusHitTest),
    );
    /// Runs `run` over the frame's press/release/drag default interfaces.
    fn WithDefaultPorts<'h>(&self, run: &mut dyn FnMut(&dyn MouseDefaultFramePorts<'h>));
}

/// MouseEventManager's frame_->View() and frame_->GetPage() leaves
/// (mouse_event_manager.cc:388-429,648-650,699-707,811-815,1234-1239,
/// 1260-1261) over the frame's LocalFrameView and Page
/// ([`LocalFrameEventDispatch::View`], [`LocalFrameEventDispatch::GetPage`]).
/// A missing view or Page owner fails the input
/// ([`LocalFrameEventDispatch::MissingSourceLeaf`]).
pub struct FrameMouseView<'d, 'scope> {
    dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
}
impl<'d, 'scope> FrameMouseView<'d, 'scope> {
    pub fn new(dispatcher: &'d dyn LocalFrameEventDispatch<'scope>) -> Self {
        Self { dispatcher }
    }
    // LocalFrameView::ConvertFromRootFrame, with the gfx::Point overload's
    // integral argument and result when `integer`.
    fn Coordinates(&self, point: PointF, integer: bool) -> PointF {
        let input = if integer {
            PointF::new(point.x().floor(), point.y().floor())
        } else {
            point
        };
        match self
            .dispatcher
            .View()
            .and_then(|view| view.ConvertFromRootFrame(input))
        {
            Some(point) if integer => PointF::new(point.x().floor(), point.y().floor()),
            Some(point) => point,
            None => {
                self.dispatcher
                    .MissingSourceLeaf("LocalFrameView::ConvertFromRootFrame mouse");
                point
            }
        }
    }
}
impl MouseFrameViewPort for FrameMouseView<'_, '_> {
    fn HasView(&self) -> bool {
        self.dispatcher.View().is_some()
    }
    // frame_->GetPage(): the frame's Document has its frame.
    fn HasPage(&self) -> bool {
        self.dispatcher.HasFrame()
    }
    fn IsPageActive(&self) -> bool {
        self.dispatcher.GetPage().IsPageActive()
    }
    fn IsCursorVisible(&self) -> bool {
        self.dispatcher.GetPage().IsCursorVisible().unwrap_or_else(|| {
            self.dispatcher.MissingSourceLeaf("ChromeClient::IsCursorVisible");
            false
        })
    }
    fn IsPointerLocked(&self) -> bool {
        self.dispatcher.GetPage().IsPointerLocked().unwrap_or_else(|| {
            self.dispatcher
                .MissingSourceLeaf("PointerLockController::GetElement");
            false
        })
    }
    fn CurrentModifierState(&self) -> i32 {
        self.dispatcher.GetPage().CurrentModifierState()
    }
    fn ConvertFromRootFrame(&self, point: PointF) -> PointF {
        self.Coordinates(point, false)
    }
    fn ConvertIntPointFromRootFrame(&self, point: PointF) -> PointF {
        self.Coordinates(point, true)
    }
    // VisualViewport first maps viewport CSS coordinates into root-frame
    // space; LocalFrameView then maps that result into this frame.
    fn ViewportToFrame(&self, point: PointF) -> PointF {
        let page = self.dispatcher.GetPage();
        let Some(root) = page.GetVisualViewport().ViewportToRootFrame(point) else {
            self.dispatcher
                .MissingSourceLeaf("VisualViewport::ViewportToRootFrame mouse");
            return point;
        };
        self.Coordinates(root, false)
    }
}

/// The RuntimeEnabledFeatures MouseEventManager reads
/// (mouse_event_manager.cc:541-639,727,811-815).
pub struct RuntimeMouseFeatures;
impl MouseFeatures for RuntimeMouseFeatures {
    fn LightDismissFromClickEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::LightDismissFromClickEnabled()
    }
    fn SyntheticMouseHoverOverInactivePageEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::SyntheticMouseHoverOverInactivePageEnabled()
    }
    fn SuppressPointerStreamAfterDragEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::SuppressPointerStreamAfterDragEnabled()
    }
    fn BoundaryEventDispatchTracksNodeRemovalEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled()
    }
    fn PseudoElementsFocusableEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::PseudoElementsFocusableEnabled()
    }
    fn BarrelButtonForDragEnabled(&self) -> bool {
        // Source Settings.json5:354-355. The embedding has no overriding setter.
        false
    }
}

/// GestureManager's hit-test result (gesture_manager.cc): the frame's
/// HitTestResult with the frame's node and scrollbar resolution.
#[derive(Clone)]
pub struct FrameGestureHit {
    pub result: Hit,
    frame: Rc<dyn GestureHitFrame>,
}
impl FrameGestureHit {
    pub fn new(result: Hit, frame: Rc<dyn GestureHitFrame>) -> Self {
        Self { result, frame }
    }
    pub fn Frame(&self) -> &Rc<dyn GestureHitFrame> {
        &self.frame
    }
}
/// The frame's resolution of a gesture HitTestResult's nodes and scrollbar.
pub trait GestureHitFrame {
    /// The EventTarget of a node of the result (None for another Document's).
    fn EventTarget(&self, node: Option<&NodeRef>) -> Option<EventTargetRef>;
    /// Scrollbar::HandleGestureTapOrPress of the result's scrollbar.
    fn HandleScrollbarGestureTapOrPress(&self, result: &Hit, event: &WebGestureEvent) -> bool;
}
impl GestureHitResult for FrameGestureHit {
    fn InnerNode(&self) -> Option<EventTargetRef> {
        self.frame.EventTarget(self.result.InnerNode())
    }
    fn InnerElement(&self) -> Option<EventTargetRef> {
        self.frame.EventTarget(self.result.InnerElement())
    }
    fn InnerPossiblyPseudoElement(&self) -> Option<EventTargetRef> {
        self.frame.EventTarget(self.result.InnerPossiblyPseudoElement())
    }
    fn InnerPossiblyPseudoNode(&self) -> Option<EventTargetRef> {
        self.frame.EventTarget(self.result.InnerPossiblyPseudoNode())
    }
    fn HasScrollbar(&self) -> bool {
        self.result.GetScrollbar().is_some()
    }
    fn HandleScrollbarGestureTapOrPress(&self, event: &WebGestureEvent) -> bool {
        self.frame.HandleScrollbarGestureTapOrPress(&self.result, event)
    }
    fn SetToShadowHostIfInUAShadowRoot(&mut self) {
        self.result.SetToShadowHostIfInUAShadowRoot();
    }
    fn HasURLElement(&self) -> bool {
        self.result.URLElement().is_some()
    }
    fn HasImageURL(&self) -> bool {
        self.result.AbsoluteImageURL().is_some()
    }
    fn HasMediaURL(&self) -> bool {
        self.result.AbsoluteMediaURL().is_some()
    }
    fn HasInnerNodeFrame(&self) -> bool {
        self.result.InnerNodeFrame().is_some()
    }
}

/// The frame's resolution of a gesture HitTestResult (gesture_manager.cc):
/// its nodes as the frame Document's EventTargets and its Scrollbar's
/// gesture handling over the frame view's scroll controls. A Scrollbar
/// owner failure is recorded and fails the input when the member call
/// returns.
struct FrameGestureHitResolver {
    document: Rc<DomEventTargets>,
    controls: Rc<dyn crate::core::frame::local_frame_view::FrameScrollControls>,
    failed: std::cell::Cell<bool>,
}
impl GestureHitFrame for FrameGestureHitResolver {
    // A node of another frame's Document (a root-frame retargeted
    // HitTestResultAtLocation) resolves to no target of this frame, as
    // LocalFrameDOMDispatch::EventTargetForNode does.
    fn EventTarget(&self, node: Option<&NodeRef>) -> Option<EventTargetRef> {
        let node = node?;
        if !Rc::ptr_eq(node.DocumentOwner(), &self.document.DocumentOwner()) {
            return None;
        }
        self.document.ResolveTarget(node.DOMNodeId()?)
    }
    // Source: gesture_manager.cc HandleGestureTap / HandleGestureShortPress:
    // current_hit_test.GetScrollbar()->HandleGestureTapOrPress(event).
    fn HandleScrollbarGestureTapOrPress(&self, result: &Hit, event: &WebGestureEvent) -> bool {
        let Some(owner) = result
            .GetScrollbar()
            .and_then(|scrollbar| scrollbar.NativeScrollbarOwner())
            .cloned()
        else {
            return false;
        };
        self.controls.HandleGestureTapOrPress(owner, event).unwrap_or_else(|()| {
            self.failed.set(true);
            false
        })
    }
}

/// PointerEventManager's pointer_event_factory_ reads GestureManager makes
/// through its pointer_event_manager_ (gesture_manager.cc HandleGestureTap,
/// GetPointerIdFromWebGestureEvent).
struct GesturePointerMember<'m, 'f>(&'m PointerEventManager<'f>);
impl GesturePointer for GesturePointerMember<'_, '_> {
    fn PrimaryPointerdownCanceled(&self, id: u32) -> bool {
        self.0.PrimaryPointerdownCanceled(id)
    }
    fn GetPointerIdForTouchGesture(&self, id: u32) -> i32 {
        self.0.GetPointerIdForTouchGesture(id)
    }
    fn GetPointerDownTarget(&self, id: i32) -> Option<PointerTargetRef> {
        self.0.GetPointerDownTarget(id)
    }
    fn GetPointerUpTarget(&self, id: i32) -> Option<PointerTargetRef> {
        self.0.GetPointerUpTarget(id)
    }
    fn RemovePointerTargets(&self, id: i32) {
        self.0.RemovePointerTargets(id);
    }
}

/// GestureManager's mouse_event_manager_ for one member call
/// (gesture_manager.cc:62-77): the frame EventHandler's MouseEventManager
/// member with the input's turn (its retained mouse-down element, click
/// count and drag heuristics, and the press/release/focus defaults over
/// the frame's MouseEventManager interfaces), and its compatibility mouse
/// event dispatch over the frame's pointer frame.
struct GestureMouseMember<'a, 't, 'scope> {
    /// The frame's pointer frame as PointerEventManager's
    /// mouse_event_manager_ (its mouse dispatch).
    pointer: &'a (dyn PointerMouseManager + 'a),
    handler: Rc<super::event_handler::EventHandler>,
    turn: &'t dyn EventHandlerTurn<'scope>,
    dispatcher: Rc<dyn LocalFrameEventDispatch<'scope> + 'scope>,
    document: Rc<DomEventTargets>,
}
impl GestureMouseMember<'_, '_, '_> {
    fn Mouse(&self) -> &FrameMouseEventManager {
        self.handler.MouseEventManager()
    }
    fn Event(event: &WebMouseEvent, location: &HitTestLocation, hit: &FrameGestureHit) -> MouseEventWithHitTestResults {
        MouseEventWithHitTestResults {
            event: event.clone(),
            location: location.clone(),
            result: hit.result.clone(),
        }
    }
}
impl GestureMouse<FrameGestureHit> for GestureMouseMember<'_, '_, '_> {
    fn SetElementUnderMouseAndDispatchMouseEvent(
        &self,
        node: Option<EventTargetRef>,
        kind: &str,
        event: &WebMouseEvent,
        down: Option<PointerTargetRef>,
        up: Option<PointerTargetRef>,
    ) -> WebInputEventResult {
        // Source: mouse_event_manager.cc:297-325: SetElementUnderMouse, then
        // DispatchMouseEvent of the event type; the click (gesture_manager.cc
        // HandleGestureTap) with the pointer down/up targets, its result the
        // click dispatch's own.
        self.pointer.SetElementUnderMouse(node.clone(), event);
        if kind == "click" {
            return self.pointer.DispatchMouseClickIfNeeded(
                node,
                None,
                event,
                event.pointer_properties.id,
                PointerTypeName(event.pointer_properties.pointer_type),
                down,
                up,
            );
        }
        let last = self.Mouse().state_.LastKnownMousePositionInRootFrame();
        self.pointer.DispatchMouseEvent(node, kind, event, &last).1
    }
    // Source: mouse_event_manager.h SetMouseDownElement (mouse_down_element_).
    fn SetMouseDownElement(&self, node: Option<EventTargetRef>) {
        self.Mouse().state_.SetMouseDownElement(node.as_ref())
    }
    // Source: mouse_event_manager.cc SetClickCount.
    fn SetClickCount(&self, count: i32) {
        self.Mouse().state_.SetClickCount(count)
    }
    // Source: gesture_manager.cc HandleGestureTap:
    // mouse_event_manager_->HandleMouseFocus(current_hit_test,
    // frame_->DomWindow()->GetInputDeviceCapabilities()->FiresTouchEvents(
    // true)).
    fn HandleMouseFocusWithTouchCapabilities(&self, hit: &FrameGestureHit) -> WebInputEventResult {
        let capabilities = self.document.InputDeviceCapabilities(true);
        self.Mouse()
            .HandleMouseFocus(self.turn, &hit.result, &capabilities)
    }
    // Source: gesture_manager.cc HandleGestureTap / HandleGestureShortPress:
    // mouse_event_manager_->HandleMousePressEvent(mev)
    // (mouse_event_manager.cc:684-769).
    fn HandleMousePressEvent(
        &self,
        event: &WebMouseEvent,
        location: &HitTestLocation,
        hit: &FrameGestureHit,
    ) -> WebInputEventResult {
        self.Mouse()
            .HandleMousePressEvent(self.turn, &Self::Event(event, location, hit))
    }
    // Source: gesture_manager.cc HandleGestureTap:
    // mouse_event_manager_->HandleMouseReleaseEvent(mev)
    // (mouse_event_manager.cc:1205-1230).
    fn HandleMouseReleaseEvent(
        &self,
        event: &WebMouseEvent,
        location: &HitTestLocation,
        hit: &FrameGestureHit,
    ) -> WebInputEventResult {
        self.Mouse()
            .HandleMouseReleaseEvent(self.turn, &Self::Event(event, location, hit))
    }
    // Source: mouse_event_manager.cc:1248-1254.
    fn ClearDragHeuristicState(&self) {
        self.Mouse().state_.ClearDragHeuristicState()
    }
    // Source: gesture_manager.cc HandleGestureTap:
    // frame_->GetPage()->GetFocusController().FocusDocumentView(frame_).
    fn FocusDocumentView(&self) {
        self.dispatcher.GetPage().FocusDocumentView()
    }
    fn HandleDragDropIfPossible(
        &self,
        event: &GestureEventWithHitTestResults<FrameGestureHit>,
        pointer_id: i32,
    ) -> DragHandlingResult {
        self.Mouse()
            .HandleDragDropIfPossible(self.turn, event, pointer_id)
    }
}

/// GestureManager's frame_ for one member call: the LocalFrame, its
/// Document, EventHandler, LocalFrameView, Page, ChromeClient and
/// AXObjectCache, read through the input's turn and the frame's dispatcher.
struct GestureLocalFrame<'t, 'scope> {
    turn: &'t dyn EventHandlerTurn<'scope>,
    frame: &'t Rc<()>,
    dispatcher: Rc<dyn LocalFrameEventDispatch<'scope> + 'scope>,
    document: Rc<DomEventTargets>,
    hit: Rc<dyn GestureHitFrame>,
}
impl<'scope> GestureLocalFrame<'_, 'scope> {
    fn LocalFrame(&self) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        self.turn.Frame(self.frame)
    }
    // frame_->LocalFrameRoot()'s dispatcher bound to the input.
    fn RootDispatcher(&self) -> Rc<dyn LocalFrameEventDispatch<'scope> + 'scope> {
        let root = self.LocalFrame().LocalFrameRoot(self.turn);
        self.turn.Dispatcher(&root.Identity())
    }
}
/// The local root's GestureManager member with the input's turn
/// (gesture_manager.cc GetPointerIdFromWebGestureEvent:
/// frame_->LocalFrameRoot().GetEventHandler().GetGestureManager()).
struct LocalRootGestureManager<'t, 'scope> {
    root: Rc<super::event_handler::EventHandler>,
    turn: &'t dyn EventHandlerTurn<'scope>,
}
impl GesturePointerIdLookup for LocalRootGestureManager<'_, '_> {
    fn GetPointerIdFromWebGestureEvent(&self, event: &WebGestureEvent) -> i32 {
        self.root
            .GestureManager()
            .GetPointerIdFromWebGestureEvent(self.turn, event)
    }
}
impl GestureFrame<FrameGestureHit> for GestureLocalFrame<'_, '_> {
    // Source: gesture_manager.cc:105: frame_->GetDocument()->
    // GetActiveElement() (document.h active_element_).
    fn ActiveElementExists(&self) -> bool {
        self.dispatcher.HasActiveElement()
    }
    // frame_->GetSettings() (gesture_manager.cc:55,466-467,501-508,527-528).
    fn Settings(&self) -> Option<GestureSettings> {
        self.dispatcher.GetPage().GetSettings()
    }
    fn Features(&self) -> GestureFeatures {
        GestureFeatures {
            touch_text_editing_redesign:
                foundation::RuntimeEnabledFeatures::TouchTextEditingRedesignEnabled(),
            touch_drag_on_short_press:
                foundation::RuntimeEnabledFeatures::TouchDragOnShortPressEnabled(),
            touch_drag_and_context_menu:
                foundation::RuntimeEnabledFeatures::TouchDragAndContextMenuEnabled(),
            text_fragment_tap_opens_context_menu:
                foundation::RuntimeEnabledFeatures::TextFragmentTapOpensContextMenuEnabled(),
            enable_unhandled_tap: false,
        }
    }
    // frame_->View() (gesture_manager.cc:414,503,643,662).
    fn HasView(&self) -> bool {
        self.dispatcher.View().is_some()
    }
    // frame_->GetPage() (gesture_manager.cc:448): the frame's Document is
    // active.
    fn HasPage(&self) -> bool {
        self.document.ReadDocument(|document| document.IsActive())
    }
    // frame_->IsLocalRoot() (gesture_manager.cc:701) of the input's
    // LocalFrame.
    fn IsLocalRoot(&self) -> bool {
        self.LocalFrame().IsLocalRoot()
    }
    fn LocalRootGestureManager(&self) -> Rc<dyn GesturePointerIdLookup + '_> {
        let root = self.LocalFrame().LocalFrameRoot(self.turn).Handler();
        Rc::new(LocalRootGestureManager {
            root,
            turn: self.turn,
        })
    }
    // frame_->View()->ConvertFromRootFrame (gesture_manager.cc:235,276,347,
    // 486,645); the root-frame point when the view has no conversion.
    fn ConvertFromRootFrame(&self, point: PointF) -> HitTestLocation {
        HitTestLocation::FromPointF(
            self.dispatcher
                .View()
                .and_then(|view| view.ConvertFromRootFrame(point))
                .unwrap_or(point),
        )
    }
    // Source: gesture_manager.cc:278-279,348-349,437-438:
    // event_handling_util::HitTestResultInFrame(frame_, location, hit_type),
    // the frame's own hit test (event_handling_util.cc).
    fn HitTestResultInFrame(&self, location: &HitTestLocation, bits: u32) -> FrameGestureHit {
        FrameGestureHit::new(
            self.LocalFrame().HitTesting().HitTestResultInFrame(bits, location),
            self.hit.clone(),
        )
    }
    // Source: gesture_manager.cc:488-489:
    // frame_->GetEventHandler().HitTestResultAtLocation(location), with
    // event_handler.h's default kReadOnly | kActive request.
    fn HitTestResultAtLocation(&self, location: &HitTestLocation) -> FrameGestureHit {
        use interaction_hit_testing::core::layout::hit_test_request::RequestType;
        FrameGestureHit::new(
            self.LocalFrame().Handler().HitTestResultAtLocation(
                self.turn,
                location,
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
                false,
            ),
            self.hit.clone(),
        )
    }
    // Source: gesture_manager.cc:270-273,343-344: frame_->LocalFrameRoot().
    // View()->UpdateAllLifecyclePhasesExceptPaint(DocumentUpdateReason::
    // kHitTest).
    fn UpdateRootLifecycleExceptPaint(&self) -> bool {
        self.RootDispatcher()
            .View()
            .is_some_and(|view| view.UpdateAllLifecyclePhasesExceptPaint())
    }
    fn RootHasView(&self) -> bool {
        self.RootDispatcher().View().is_some()
    }
    // Source: gesture_manager.cc:432-436: current_hit_test.InnerNodeFrame()->
    // View()->UpdateAllLifecyclePhasesExceptPaint, the inner node's frame.
    fn UpdateInnerNodeFrameLifecycleExceptPaint(&self, result: &FrameGestureHit) {
        let Some(frame) = result
            .result
            .InnerNode()
            .and_then(|node| self.LocalFrame().NodeFrame(self.turn, node))
        else {
            return;
        };
        if let Some(view) = self.turn.Dispatcher(&frame.Identity()).View() {
            view.UpdateAllLifecyclePhasesExceptPaint();
        }
    }
    // Source: gesture_manager.cc:439-441: AnnotationAgentImpl::
    // IsOverAnnotation(current_hit_test) == kSharedHighlight
    // (annotation_agent_impl.cc), the marker query of the frame's selection
    // geometry.
    fn IsOverSharedHighlight(&self, result: &FrameGestureHit) -> bool {
        use interaction_editing::core::editing::selection_hit_test::MarkerAnnotationType;
        self.dispatcher.SelectionFrame().AnnotationAtHit(&result.result)
            == Some(MarkerAnnotationType::SharedHighlight)
    }
    // Source: gesture_manager.cc:137-138: event_target->GetDocument().
    // domWindow() of a node of this frame's Document.
    fn ViewForNode(&self, target: &EventTargetRef) -> Option<AbstractViewRef> {
        self.document
            .TargetNodeId(target)
            .map(|_| self.document.WindowView())
    }
    // Source: gesture_manager.cc HandleGestureEventInFrame:
    // event_target->DispatchEvent(*gesture_dom_event), EventTarget::
    // DispatchEvent's trusted dispatch (event_target.cc) through the frame's
    // dispatcher.
    fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef) -> DispatchEventResult {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.dispatcher.DispatchEvent(target, event.clone())
    }
    // Source: gesture_manager.cc HandleGestureTap / HandleGestureLongPress:
    // LocalFrame::NotifyUserActivation(frame_, kInteraction), the frame's
    // user activation (local_frame.cc NotifyUserActivation).
    fn NotifyUserActivation(&self, _: Option<&EventTargetRef>) {
        self.dispatcher.NotifyUserActivation()
    }
    // Node::GetLayoutObject() of the frame Document's node, read on its live
    // LayoutObject.
    fn HasLayoutObject(&self, node: &EventTargetRef) -> bool {
        self.dispatcher
            .NodeForEventTarget(node)
            .is_some_and(|node| node.GetLayoutObject().is_some())
    }
    // Source: gesture_manager.cc:334-339: frame_->GetChromeClient().
    // DidDispatchMouseDown(*result.InnerNode()), the frame's ChromeClient
    // (autofill and record-replay clients) as EventHandler's mouse press.
    fn DidDispatchMouseDown(&self, node: &EventTargetRef) {
        if let Some(node) = self.dispatcher.NodeForEventTarget(node) {
            self.LocalFrame().DidDispatchMouseDown(node);
        }
    }
    fn CommonAncestorForClick(
        &self,
        node: &EventTargetRef,
        other: &EventTargetRef,
    ) -> Option<EventTargetRef> {
        // Source: gesture_manager.cc HandleGestureTap: tapped_node->
        // CommonAncestor(*tapped_element, event_handling_util::
        // ParentForClickEvent), the flat-tree parent walk (node.cc
        // CommonAncestor, event_handling_util.cc ParentForClickEvent) on the
        // frame Document.
        let ancestors = self.document.ReadNode(node, |document, index| {
            let mut ancestors = std::collections::HashSet::new();
            let mut current = Some(index);
            while let Some(index) = current {
                ancestors.insert(index);
                current = document.FlatTreeParent(index);
            }
            ancestors
        })?;
        self.document.RelatedNode(other, |document, index| {
            let mut current = Some(index);
            while let Some(index) = current {
                if ancestors.contains(&index) {
                    return Some(index);
                }
                current = document.FlatTreeParent(index);
            }
            None
        })
    }
    // Source: gesture_manager.cc HandleGestureTap: the click targets'
    // MouseEvent client coordinates of the tap
    // (MouseEvent::SetCoordinatesFromWebPointerProperties, mouse_event.cc)
    // in the frame Document's window.
    fn ClientCoordinates(&self, event: &WebMouseEvent) -> (f64, f64) {
        let window = self.document.WindowView();
        let coordinates = self.dispatcher.MouseCoordinateContext();
        let mut initializer =
            interaction_event_dispatch::core::events::mouse_event_init::MouseEventInit::default();
        interaction_event_dispatch::core::events::mouse_event::MouseEvent::SetCoordinatesFromWebPointerProperties(
            &event.pointer_properties,
            Some(&window),
            coordinates.views.as_deref(),
            &mut initializer,
        );
        (initializer.client_x, initializer.client_y)
    }
    // Source: gesture_manager.cc:414-415: frame_->View()->
    // RegisterTapEvent(tapped_element), which reports to the view's
    // TapFriendlinessChecker when it has one (local_frame_view.cc).
    fn RegisterTapEvent(&self, node: &EventTargetRef) {
        let Some(id) = self.document.TargetNodeId(node) else {
            return;
        };
        if let Some(checker) = self
            .dispatcher
            .View()
            .and_then(|view| view.GetTapFriendlinessChecker())
        {
            checker.RegisterTapEvent(id);
        }
    }
    // Source: gesture_manager.cc:575-577,619-621:
    // frame_->GetEventHandler().SendContextMenuEvent(mouse_event).
    fn SendContextMenuEvent(&self, event: &WebMouseEvent) -> WebInputEventResult {
        self.LocalFrame()
            .Handler()
            .SendContextMenuEvent(self.turn, event, None)
    }
    fn SendContextMenuEventInAllowedScope(&self, event: &WebMouseEvent) {
        self.SendContextMenuEvent(event);
    }
    // Source: gesture_manager.cc:662-665: frame_->View()->ScrollableAreas().
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>> {
        self.dispatcher
            .View()
            .map_or_else(Vec::new, |view| view.ScrollableAreas())
    }
    // Source: gesture_manager.cc:682 (WebNode::IsInsideFocusableElementOr
    // ARIAWidget, web_node.cc:245-248): AXObjectCache's walk over the frame
    // Document (interaction_focus ax_object_cache).
    fn IsInsideFocusableElementOrARIAWidget(&self, node: &EventTargetRef) -> bool {
        self.document.TargetNodeId(node).is_some_and(|id| {
            self.dispatcher
                .GetDocumentFocus()
                .IsInsideFocusableElementOrARIAWidget(id)
        })
    }
    // Source: gesture_manager.cc:455: frame_->GetPage()->GetVisualViewport().
    // RootFrameToViewport(tapped_position).
    fn RootFrameToViewport(&self, point: PointF) -> Option<PointF> {
        let point = self
            .dispatcher
            .GetPage()
            .GetVisualViewport()
            .RootFrameToViewport(point);
        if point.is_none() {
            self.dispatcher
                .MissingSourceLeaf("VisualViewport::RootFrameToViewport");
        }
        point
    }
    // Source: gesture_manager.cc:684-694: the frame's BrowserInterfaceBroker
    // UnhandledTapNotifier, bound only under BUILDFLAG(ENABLE_UNHANDLED_TAP)
    // (Android; `enable_unhandled_tap` is false on the supported desktop
    // platforms), so the host receives no message.
    fn ShowUnhandledTapUI(&self, _: PointF) {}
}

/// String::DeprecatedLower for the access-key lookup
/// (keyboard_event_manager.cc:214-216); foundation's ICU translation keeps
/// expanding/contextual mappings and unpaired UTF-16 surrogates.
struct KeyboardStrings;
impl KeyboardStringOperations for KeyboardStrings {
    fn DeprecatedLower(&self, text: &[u16]) -> Vec<u16> {
        foundation::String::from_utf16(text)
            .DeprecatedLower()
            .Span16()
            .unwrap_or_default()
            .to_vec()
    }
}

impl FrameSelectionController {
    pub fn MouseDownWasSingleClickInSelection<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.state_.MouseDownWasSingleClickInSelection()
    }
    /// Runs `run` on the frame's SelectionController for the input's turn.
    fn With<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        run: &mut dyn FnMut(&dyn SelectionControllerEntry<Hit>, &dyn PreparedSelectionGeometry),
    ) {
        turn.Dispatcher(&self.frame_).SelectionFrame().WithController(run)
    }
    // Source: selection_controller.cc SelectionController::InitializeSelectionState
    pub fn InitializeSelectionState<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.With(turn, &mut |controller, _| controller.InitializeSelectionState())
    }
    // Source: selection_controller.cc SelectionController::NotifySelectionChanged
    pub fn NotifySelectionChanged<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.With(turn, &mut |controller, _| controller.NotifySelectionChanged())
    }
    // Source: selection_controller.h:79-81
    pub fn HasExtendedSelection<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> bool {
        let mut extended = false;
        self.With(turn, &mut |controller, _| extended = controller.HasExtendedSelection());
        extended
    }
    // Source: selection_controller.cc:1142-1181 SelectionController::HandleMousePressEvent
    // (gesture_manager.cc:213-215: the repeated tap-down's mouse press).
    pub fn HandleMousePressEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, result: &Hit) -> bool {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let frame = dispatcher.SelectionFrame();
        let mut handled = false;
        frame.WithController(&mut |controller, prepared| {
            handled = controller.HandleMousePressEvent(
                &MouseEventWithSelectionHit { event, hit: result },
                prepared,
            )
        });
        frame.ActivateFocusedTextControlSelection();
        handled
    }
    // Source: selection_controller.cc:1321-1349
    // SelectionController::HandleGestureLongPress.
    pub fn HandleGestureLongPress<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit) -> bool {
        let mut handled = false;
        self.With(turn, &mut |controller, prepared| {
            handled = controller.HandleGestureLongPress(
                result,
                foundation::RuntimeEnabledFeatures::LongPressLinkSelectTextEnabled(),
                prepared,
            )
        });
        handled
    }
    // Source: selection_controller.cc:1351-1356
    // SelectionController::HandleGestureTwoFingerTap.
    // (targeted_event.GetHitTestResult() is the only part it reads).
    pub fn HandleGestureTwoFingerTap<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit) {
        self.With(turn, &mut |controller, prepared| {
            controller.HandleGestureTwoFingerTap(result, prepared)
        })
    }
    pub fn IsSelectionOverLink<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &Hit, event: &WebMouseEvent) -> bool {
        interaction_editing::core::editing::selection_controller::IsSelectionOverLink(event, result.IsOverLink())
    }
    // Source: selection_controller.cc SelectionController::PassMousePressEventToSubframe
    pub fn PassMousePressEventToSubframe<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let frame = dispatcher.SelectionFrame();
        frame.WithController(&mut |controller, prepared| {
            controller.PassMousePressEventToSubframe(
                &MouseEventWithSelectionHit {
                    event: &event.event,
                    hit: &event.result,
                },
                prepared,
            )
        });
        frame.ActivateFocusedTextControlSelection();
    }
}

/// HandleMousePressEvent's frame leaves (mouse_event_manager.cc:684-748)
/// over the frame's dispatcher: ResetDragSource over the frame's drag
/// transaction (DragController's DragState, mouse_event_manager.cc:
/// 1205-1230) and the Page FocusController's FocusDocumentView.
struct FrameMousePress<'d, 'scope> {
    dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
    drag: FrameMouseDrag<'d, 'scope>,
}
impl MousePressFrame for FrameMousePress<'_, '_> {
    fn ResetDragSource(&self) {
        MouseEventManager::ResetDragSourceWithDragPorts(&self.drag.Ports());
    }
    // frame_->GetPage()->GetFocusController().FocusDocumentView(frame_,
    // true).
    fn FocusDocumentView(&self) {
        self.dispatcher.GetPage().FocusDocumentView();
    }
}

impl FrameMouseEventManager {
    fn Manager(&self) -> MouseEventManager {
        MouseEventManager::WithState(self.state_.clone())
    }
    /// One of MouseEventManager's press/release/drag defaults over the
    /// frame's default interfaces (mouse_event_manager.cc:684-939).
    fn RunDefault<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
        run: impl for<'h> Fn(&MouseEventManager, &dyn MouseDefaultFramePorts<'h>, &MouseDefaultEvent<'h>) -> WebInputEventResult,
    ) -> WebInputEventResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let frame = dispatcher.MouseFrame();
        let manager = self.Manager();
        let mut result = WebInputEventResult::kNotHandled;
        frame.WithDefaultPorts(&mut |ports| {
            let hit = MouseDefaultEvent {
                event: &event.event,
                result: &event.result,
                inner_node: ports.InnerNode(&event.result),
                draggable: ports.IsUserNodeDraggable(&event.result),
            };
            result = run(&manager, ports, &hit);
        });
        result
    }
    // Source: mouse_event_manager.cc:1184-1198 MouseEventManager::DragSourceEndedAt.
    // The Page's DragController::DragEnded is the widget's
    // (web_frame_widget_impl.cc:782-791, `web_frame_widget_impl::DragSourceEndedAt`).
    pub fn DragSourceEndedAt<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, operation: DragOperation) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let drag = self.Drag(turn, &*dispatcher);
        self.Manager()
            .DragSourceEndedAtWithPorts(&drag.Ports(), event, operation);
    }
    // Source: mouse_event_manager.cc:135-157
    pub fn Clear<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let drag = self.Drag(turn, &*dispatcher);
        self.Manager().ClearWithDragPorts(&drag.Ports());
    }
    /// MouseEventManager's frame_ for its drag transaction with the input's
    /// turn (core `FrameMouseDrag`).
    fn Drag<'d, 'scope>(
        &'d self,
        turn: &'d dyn EventHandlerTurn<'scope>,
        dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
    ) -> FrameMouseDrag<'d, 'scope> {
        FrameMouseDrag::new(turn, &self.frame_, dispatcher, &self.selection_)
    }
    /// The member's retained state (MouseEventManager's fields).
    pub(crate) fn State(&self) -> &Rc<MouseEventManagerState> {
        &self.state_
    }
    /// The frame EventHandler's SelectionController state.
    pub(crate) fn SelectionState(&self) -> &SelectionControllerState {
        &self.selection_
    }
    // Source: mouse_event_manager.cc HandleDragDropIfPossible (the gesture
    // drag of GestureManager::HandleGestureLongPress / LongTap /
    // ShortPress): the drag over a mouse event made from the gesture.
    pub fn HandleDragDropIfPossible<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        gesture: &GestureEventWithHitTestResults<FrameGestureHit>,
        pointer_id: i32,
    ) -> DragHandlingResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let manager = self.Manager();
        let event = manager.PrepareDragDropMouseEvent(dispatcher.Clock(), &gesture.event, pointer_id);
        let drag = self.Drag(turn, &*dispatcher);
        manager.HandleDragDropIfPossibleWithPorts(
            &drag.Ports(),
            &DragHit { event: &event },
            gesture.event.primary_pointer_type,
        )
    }
    // Source: mouse_event_manager.cc:541-546 SetElementUnderMouse, over the
    // frame's mouse boundary dispatch.
    pub fn SetElementUnderMouse<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let target = target.and_then(|node| dispatcher.EventTargetForNode(&node));
        let dispatch = dispatcher.MouseDispatch();
        MousePointerEventDispatchPort::SetElementUnderMouse(&*dispatch, &self.state_, target.as_ref(), event);
    }
    // Source: mouse_event_manager.cc NodeChildrenWillBeRemoved.
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, container: &NodeRef) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(target) = dispatcher.EventTargetForNode(container) else {
            return;
        };
        MouseEventManager::WithState(self.state_.clone()).NodeChildrenWillBeRemovedWithRelations(
            &*dispatcher.GetDocument(),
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
            &*dispatcher.GetDocument(),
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
            &*dispatcher.GetDocument(),
            foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled(),
            &target,
        )
    }
    // Source: mouse_event_manager.cc MouseEventManager::UpdateSelectionForMouseDrag (the frame EventHandler's
    // SelectionController at the last known mouse position).
    pub fn UpdateSelectionForMouseDrag<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let has_view = dispatcher.View().is_some();
        let point = self.state_.LastKnownMousePositionInRootFrame();
        dispatcher.SelectionFrame().WithController(&mut |controller, prepared| {
            controller.UpdateSelectionForMouseDragInRootFrame(
                (point.x() as f64, point.y() as f64),
                has_view,
                prepared,
            )
        });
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
    // Source: mouse_event_manager.cc:541-639
    pub fn HandleMouseFocus<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, result: &Hit, capabilities: &InputDeviceCapabilitiesRef) -> WebInputEventResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let manager = self.Manager();
        let mut handled = WebInputEventResult::kNotHandled;
        dispatcher.MouseFrame().WithFocusPorts(result, &mut |ports, hit| {
            handled = manager.HandleMouseFocusWithPorts(ports, hit, Some(capabilities));
        });
        handled
    }
    // Source: mouse_event_manager.cc:684-769
    pub fn HandleMousePressEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let document = dispatcher.GetDocument();
        let frame = FrameMousePress {
            dispatcher: &*dispatcher,
            drag: self.Drag(turn, &*dispatcher),
        };
        self.RunDefault(turn, event, |manager, ports, hit| {
            manager.HandleMousePressEventWithDefaultPorts(&frame, ports, &document, hit)
        })
    }
    // Source: mouse_event_manager.cc:671-678
    pub fn SetLastKnownMousePosition<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) {
        self.state_.SetLastKnownMousePosition(event)
    }
    // Source: mouse_event_manager.cc MouseEventManager::HandleSvgPanIfNeeded
    pub fn HandleSvgPanIfNeeded<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, release: bool) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        self.Manager().HandleSvgPanIfNeeded(
            &FrameMouseView::new(&*dispatcher),
            &dispatcher.GetDocument(),
            release,
        );
    }
    // Source: mouse_event_manager.cc:1248-1254
    pub fn ClearDragHeuristicState<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ClearDragHeuristicState()
    }
    // Source: mouse_event_manager.cc:818-939
    pub fn HandleMouseDraggedEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let drag = self.Drag(turn, &*dispatcher);
        self.RunDefault(turn, event, |manager, ports, hit| {
            // MouseEventManager::HandleDrag over the frame's drag
            // transaction (mouse_event_manager.cc:936-1031).
            let handle_drag = |hit: &MouseDefaultEvent<'_>, initiator| {
                manager.HandleDragWithPorts(&drag.Ports(), &DragHit { event: hit.event }, initiator)
            };
            manager.HandleMouseDraggedEventWithDefaultPorts(ports, &handle_drag, hit)
        })
    }
    // Source: mouse_event_manager.cc:1274-1276
    pub fn ReleaseMousePress<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>) {
        self.state_.ReleaseMousePress()
    }
    // Source: mouse_event_manager.cc:1205-1230
    pub fn HandleMouseReleaseEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> WebInputEventResult {
        self.RunDefault(turn, event, |manager, ports, hit| {
            manager.HandleMouseReleaseEventWithDefaultPorts(ports, hit)
        })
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
        let dispatch = dispatcher.MouseDispatch();
        MousePointerEventDispatchPort::SetElementUnderMouse(&*dispatch, &self.state_, target.as_ref(), event);
        self.Manager()
            .DispatchMouseEventWithDispatch(
                &*dispatch,
                target.as_ref(),
                "mouseup",
                event,
                Some(self.state_.LastKnownMousePositionInRootFrame()),
                None,
                false,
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
    // Source: mouse_event_manager.cc MouseEventManager::RecomputeMouseHoverStateIfNeeded
    pub fn RecomputeMouseHoverStateIfNeeded<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let drag = self.Drag(turn, &*dispatcher);
        self.Manager().RecomputeMouseHoverStateWithPorts(
            turn,
            &self.frame_,
            &FrameMouseView::new(&*dispatcher),
            &RuntimeMouseFeatures,
            &drag,
            dispatcher.Clock(),
        );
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
        let dispatch = dispatcher.MouseDispatch();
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
    /// Runs `run` on the frame's KeyboardEventManager for the input's turn:
    /// the manager over the member's retained state and the frame's
    /// interfaces lent for this call (keyboard_event_manager.cc:193-201).
    fn With<'scope, T>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        run: impl FnOnce(&KeyboardEventManager<'scope>, &dyn KeyboardEventManagerFrame<'scope>) -> T,
    ) -> T {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let frame = dispatcher.KeyboardFrame();
        let manager = KeyboardEventManager::WithState(
            frame.Frame(),
            frame.ScrollManager(),
            frame.KeycodeConverter(),
            Rc::new(KeyboardStrings),
            self.state_.clone(),
        );
        run(&manager, &*frame)
    }
    // Source: keyboard_event_manager.cc:203-224
    pub fn HandleAccessKey<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebKeyboardEvent) -> bool {
        self.With(turn, |manager, _| manager.HandleAccessKey(event))
    }
    // Source: keyboard_event_manager.cc:226-417. The key's keydown/keypress
    // defaults run in Node::DefaultEventHandler, which calls the frame's
    // EventHandler::DefaultKeyboardEventHandler directly (node.cc:3406-3413);
    // the key's edit commands are pending for that one KeyEvent
    // (web_frame_widget_impl.cc:4164-4185).
    pub fn KeyEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebKeyboardEvent) -> WebInputEventResult {
        self.With(turn, |manager, frame| {
            frame.SetEditCommandsForCurrentKey();
            let result = manager.KeyEvent(event);
            frame.ClearEditCommands();
            result
        })
    }
    // Source: keyboard_event_manager.cc DefaultKeyboardEventHandler, with the
    // mouse press node as the possibly focused node (event_handler.cc).
    pub fn DefaultKeyboardEventHandler<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &KeyboardEventRef, mouse_press_node: Option<NodeRef>) {
        // The press node as the frame Document's Node (Blink's Node is its
        // own EventTarget).
        let target = mouse_press_node
            .and_then(|node| turn.Dispatcher(&self.frame_).EventTargetForNode(&node));
        self.With(turn, |manager, frame| {
            let possible = target.and_then(|target| frame.Frame().GetDocument().Node(target));
            manager.DefaultKeyboardEventHandlerWithFocusScope(
                event,
                possible.as_deref(),
                &frame.FocusScope(),
            )
        })
    }
    // Source: keyboard_event_manager.cc DefaultTabEventHandler
    pub fn DefaultTabEventHandler<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &KeyboardEventRef) -> bool {
        self.With(turn, |manager, frame| {
            manager.DefaultTabEventHandlerWithFocusScope(event, &frame.FocusScope())
        })
    }
    // Source: keyboard_event_manager.cc:419-424
    pub fn CapsLockStateMayHaveChanged<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.With(turn, |manager, _| manager.CapsLockStateMayHaveChanged())
    }
}

impl FramePointerEventManager {
    /// Runs `run` on the frame's PointerEventManager for the input's turn:
    /// the manager over the member's retained state (its
    /// pointer_event_factory_, element-under-pointer and capture maps, and
    /// touch_event_manager_'s state) and the frame's interfaces for this
    /// call (pointer_event_manager.cc:74-92); `rejected` when the frame has
    /// no LocalFrameView.
    pub(crate) fn WithFrame<'scope, T>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        rejected: T,
        run: impl FnOnce(&PointerEventManager<'_>, &FramePointerFrame<'_, 'scope>) -> T,
    ) -> T {
        let dispatcher = turn.Dispatcher(&self.frame_);
        let Some(frame) = FramePointerFrame::new(
            turn,
            self.frame_.clone(),
            &*dispatcher,
            self.mouse_.clone(),
            self.state_.clone(),
        ) else {
            return rejected;
        };
        let frame = Rc::new(frame);
        let touch = Rc::new(TouchEventManager::WithState(
            self.touch_.clone(),
            frame.clone(),
            frame.Document().clone(),
        ));
        let manager = PointerEventManager::WithState(
            self.state_.clone(),
            frame.clone(),
            touch,
            frame.clone(),
            frame.clone(),
            PointerEventFeatures::FromRuntimeEnabledFeatures(),
        );
        run(&manager, &frame)
    }
    fn With<'scope, T>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        rejected: T,
        run: impl FnOnce(&PointerEventManager<'_>) -> T,
    ) -> T {
        self.WithFrame(turn, rejected, |manager, _| run(manager))
    }
    // Source: pointer_event_manager.cc PointerEventManager::
    // HandlePointerInterruption (a pointercancel for the interrupted
    // pointers, as a drag start's kPointerCausedUaAction).
    pub fn HandlePointerInterruption<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &WebPointerEvent,
    ) {
        self.With(turn, (), |manager| manager.HandlePointerInterruption(event))
    }
    // Source: pointer_event_manager.cc:95-114
    pub fn Clear<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.WithFrame(turn, (), |manager, frame| {
            manager.Clear();
            frame.ClearScrollControls();
        })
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

/// GestureManager's selection_controller_ (gesture_manager.h): the frame
/// EventHandler's SelectionController member with the input's turn.
struct GestureSelectionMember<'m, 't, 'scope> {
    selection_controller_: &'m FrameSelectionController,
    turn: &'t dyn EventHandlerTurn<'scope>,
}
impl GestureSelection<FrameGestureHit> for GestureSelectionMember<'_, '_, '_> {
    // Source: gesture_manager.cc:319.
    fn InitializeSelectionState(&self) {
        self.selection_controller_.InitializeSelectionState(self.turn)
    }
    // Source: gesture_manager.cc:213-214.
    fn HandleMousePressEvent(&self, event: &WebMouseEvent, _location: &HitTestLocation, result: &FrameGestureHit) {
        self.selection_controller_
            .HandleMousePressEvent(self.turn, event, &result.result);
    }
    // Source: gesture_manager.cc:523.
    fn HandleGestureLongPress(&self, result: &FrameGestureHit) -> bool {
        self.selection_controller_.HandleGestureLongPress(self.turn, &result.result)
    }
    // Source: gesture_manager.cc:554.
    fn HandleGestureTwoFingerTap(&self, event: &GestureEventWithHitTestResults<FrameGestureHit>) {
        self.selection_controller_
            .HandleGestureTwoFingerTap(self.turn, &event.result.result)
    }
}

impl FrameGestureManager {
    /// Runs `run` on the frame's GestureManager for the input's turn: the
    /// manager over the member's retained state and the frame's interfaces
    /// for this call (gesture_manager.cc:62-77: frame_, the frame
    /// EventHandler's ScrollManager, MouseEventManager and PointerEventManager),
    /// with the frame EventHandler's SelectionController member as its
    /// selection_controller_. Skipped when the frame has no LocalFrameView.
    fn With<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        run: &mut dyn FnMut(&GestureManager<'_, FrameGestureHit, ScrollManager>, &Rc<dyn GestureHitFrame>),
    ) {
        let selection = Rc::new(GestureSelectionMember {
            selection_controller_: &self.selection_controller_,
            turn,
        });
        let dispatcher = turn.Dispatcher(&self.frame_);
        let document = dispatcher.GetDocument();
        let handler = turn.Frame(&self.frame_).Handler();
        let scroll = handler.GetScrollManager().clone();
        let resolver = self.pointer_event_manager_.WithFrame(turn, None, |pointer, pointer_frame| {
            let resolver = Rc::new(FrameGestureHitResolver {
                document: document.clone(),
                controls: dispatcher.View()?.ScrollControls(),
                failed: Default::default(),
            });
            let hit: Rc<dyn GestureHitFrame> = resolver.clone();
            let frame = Rc::new(GestureLocalFrame {
                turn,
                frame: &self.frame_,
                dispatcher: dispatcher.clone(),
                document: document.clone(),
                hit: hit.clone(),
            });
            let mouse = Rc::new(GestureMouseMember {
                pointer: pointer_frame,
                handler: handler.clone(),
                turn,
                dispatcher: dispatcher.clone(),
                document: document.clone(),
            });
            let manager = GestureManager::WithState(
                self.state_.clone(),
                frame,
                document.clone(),
                scroll,
                mouse,
                Rc::new(GesturePointerMember(pointer)),
                selection.clone(),
            );
            run(&manager, &hit);
            Some(resolver)
        });
        if resolver.is_some_and(|resolver| resolver.failed.get()) {
            dispatcher.MissingSourceLeaf("Scrollbar::HandleGestureTapOrPress");
        }
    }
    // Source: gesture_manager.cc GestureManager::HandleTouchDragEnd
    pub fn HandleTouchDragEnd<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent, operation_is_none: bool) {
        self.With(turn, &mut |manager, _| manager.HandleTouchDragEnd(event, operation_is_none))
    }
    // Source: gesture_manager.cc GestureManager::GetPointerIdFromWebGestureEvent
    pub fn GetPointerIdFromWebGestureEvent<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebGestureEvent) -> i32 {
        let frame = turn.Frame(&self.frame_);
        if !frame.IsLocalRoot() {
            return frame
                .LocalFrameRoot(turn)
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
    // Source: gesture_manager.cc GestureManager::HandleGestureEventInFrame
    pub fn HandleGestureEventInFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, event: &GestureEventWithHitTestResults<Hit>) -> WebInputEventResult {
        let mut result = WebInputEventResult::kNotHandled;
        self.With(turn, &mut |manager, hit| {
            result = manager.HandleGestureEventInFrame(&GestureEventWithHitTestResults {
                event: event.event.clone(),
                location: event.location.clone(),
                result: FrameGestureHit::new(event.result.clone(), hit.clone()),
            })
        });
        result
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
        turn.Frame(&self.frame_).NodeFrame(turn, node)
    }
    /// DynamicTo<LocalFrame>(frame->Tree().Parent()) (event_handler.cc:1938-2026).
    pub fn ParentLocalFrame<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.Frame(&self.frame_).ParentLocalFrame(turn)
    }
    /// frame->DeprecatedLocalOwner() (event_handler.cc:1938-2026).
    pub fn OwnerElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        turn.Frame(&self.frame_).OwnerElement(turn)
    }
    /// frame_->GetDocument()->HoverElement().
    pub fn HoverElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        turn.Dispatcher(&self.frame_).HoverElement()
    }
    /// DynamicTo<LocalFrame>(HTMLFrameOwnerElement::ContentFrame())
    /// (event_handler.cc:1875-1933,1938-2026).
    pub fn ContentFrameForOwner<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: &NodeRef) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.Frame(&self.frame_).ContentFrameForOwner(turn, node)
    }
    // Source: event_handler.cc GetTargetSubframeForActiveUnboundedElement
    // (event_handler.cc:2146-2182): only under the UnboundedElement runtime
    // feature, whose overlay owner Rechrom does not have yet.
    pub fn SubframeForActiveUnboundedElement<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, _point: gfx::PointF) -> Option<UnboundedGestureTarget<'scope>> {
        if foundation::RuntimeEnabledFeatures::UnboundedElementEnabled() {
            turn.Dispatcher(&self.frame_)
                .MissingSourceLeaf("EventHandler::GetTargetSubframeForActiveUnboundedElement");
        }
        None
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
        turn.Frame(&self.frame_)
            .Handler()
            .PointerEventManager()
            .WithFrame(turn, None, |_, frame| {
                frame.FindBestTouchAdjustmentCandidate(candidate, location, result)
            })
    }
    pub fn ResolveRectBasedTest<'scope>(&self, _turn: &dyn EventHandlerTurn<'scope>, result: &mut Hit, node: &AdjustmentNode, point: PhysicalOffset) -> HitTestLocation {
        result.ResolveRectBasedTest(node, point)
    }
}
