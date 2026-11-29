//! Retained native input state shared by translated ingress and managers.
//! Frame/style, scrolling and capture remain borrowed owner ports;
//! this module installs no placeholder DOM, frame, timer or drag services.

use crate::core::input::pointer_event_manager::{PointerPanAction, PointerTouchAction};
use crate::core::input::touch_event_manager::TouchEventManagerState;
use interaction_input::public::common::frame::user_activation_state::UserActivationState;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The frame's source input effects and activation owner. The Page consumes
/// the unbuffered request inside the synchronous input callback; it is never
/// a queue of DOM work or a copy of PointerEventManager state.
pub struct PointerFrameInputState {
    pub anchor_navigation: RefCell<Option<Rc<dyn interaction_default::core::html::html_anchor_element::AnchorNavigationHost>>>,
    pub identity: Rc<()>,
    pub activation: RefCell<UserActivationState>,
    pub unbuffered_requested: Cell<bool>,
    pub touch_action: Cell<PointerTouchAction>,
    pub pan_action: Cell<PointerPanAction>,
    /// WebFrameWidget's handling-input flag, shared by input ingress and IME.
    pub handling_input_event: Cell<bool>,
    pub caret_browsing_enabled: Cell<bool>,
}
impl Default for PointerFrameInputState {
    fn default() -> Self {
        Self {
            anchor_navigation: RefCell::new(None),
            identity: Rc::new(()),
            activation: RefCell::new(Default::default()),
            unbuffered_requested: Cell::new(false),
            touch_action: Cell::new(PointerTouchAction::kAuto),
            pan_action: Cell::new(PointerPanAction::kScroll),
            handling_input_event: Cell::new(false),
            caret_browsing_enabled: Cell::new(false),
        }
    }
}

/// WebFrameWidget input scopes nest across synchronous listener reentry.
pub struct HandlingInputEventScope {
    owner: Rc<PointerFrameInputState>,
    previous: bool,
}
impl PointerFrameInputState {
    pub fn EnterHandlingInputEvent(self: &Rc<Self>) -> HandlingInputEventScope {
        HandlingInputEventScope {
            owner: self.clone(),
            previous: self.handling_input_event.replace(true),
        }
    }
}
impl Drop for HandlingInputEventScope {
    fn drop(&mut self) {
        self.owner.handling_input_event.set(self.previous);
    }
}

use interaction_editing::core::editing::selection_controller::SelectionControllerState;
use interaction_input::public::common::input::{
    web_input_event::Type, web_mouse_event::WebMouseEvent, web_pointer_properties::PointF,
};

use crate::core::input::{
    event_handler::EventHandlerCursorState,
    event_handler_cursor::{
        CursorEventHandlerState, CursorFrame, CursorMouseEventManager, CursorScrollManager,
        CursorSelectionController, EventHandlerCursor, PointF as CursorPointF,
    },
    keyboard_event_manager::KeyboardEventManagerState,
    mouse_event_manager::MouseEventManagerState,
    pointer_event_manager::MousePointerEventManager,
};

/// These are the original source state owners, not snapshots for cursor reads.
/// Full source managers accept these same Rc values in their WithState
/// constructors when their dispatch/default services are connected.
#[derive(Clone)]
pub struct ResidentCursorOwners {
    /// EventHandler's retained identity, constructed with the frame's
    /// EventHandlingUnit entry around the cursor-visible owner below.
    event_handler_state: Rc<crate::core::input::event_handler::EventHandlerState>,
    pub drag_target: Rc<crate::core::input::event_handler_drag::EventHandlerDragState>,
    pub drag: Rc<interaction_default::core::page::drag_controller::DragController>,
    pub autoscroll:
        Rc<interaction_default::core::page::autoscroll_controller::AutoscrollControllerState>,
    pub autoscroll_services:
        Rc<RefCell<Option<Rc<crate::event_handling_unit::mouse_autoscroll::PageMouseAutoscroll>>>>,
    pub event_handler: Rc<EventHandlerCursorState>,
    pub mouse: Rc<MouseEventManagerState>,
    pub selection: Rc<SelectionControllerState>,
    pub keyboard: Rc<KeyboardEventManagerState>,
    pub pointer: Rc<MousePointerEventManager>,
    pub touch: Rc<TouchEventManagerState>,
    pub pointer_frame: Rc<PointerFrameInputState>,
    pub gesture: Rc<crate::core::input::gesture_manager::GestureManagerState>,
    /// The LocalFrameView and Settings owners (core/frame/local_frame_view.rs).
    pub frame_view: Rc<crate::core::frame::local_frame_view::LocalFrameViewOwners>,
}

impl Default for ResidentCursorOwners {
    fn default() -> Self {
        let event_handler = Rc::new(EventHandlerCursorState::default());
        Self {
            event_handler_state:
                crate::core::input::event_handler::EventHandlerState::WithCursorState(
                    event_handler.clone(),
                ),
            drag_target: Default::default(),
            drag: Default::default(),
            autoscroll: Default::default(),
            autoscroll_services: Default::default(),
            event_handler,
            mouse: Default::default(),
            selection: Default::default(),
            keyboard: Default::default(),
            pointer: Default::default(),
            touch: Default::default(),
            pointer_frame: Default::default(),
            gesture: Default::default(),
            frame_view: Default::default(),
        }
    }
}

impl ResidentCursorOwners {
    pub fn EventHandlerState(&self) -> Rc<crate::core::input::event_handler::EventHandlerState> {
        self.event_handler_state.clone()
    }

    /// Scroll/autoscroll and capture facts must come from live source owners.
    /// They are required ports because SelectCursor reads them unconditionally.
    pub fn CursorHandler<'a>(
        &'a self,
        frame: &'a dyn CursorFrame,
        scroll: &'a dyn CursorScrollManager,
        state: &'a dyn CursorEventHandlerState,
    ) -> EventHandlerCursor<'a> {
        EventHandlerCursor {
            frame,
            mouse_event_manager: self.mouse.as_ref(),
            scroll_manager: scroll,
            selection_controller: self.selection.as_ref(),
            state,
        }
    }

    /// Prepared resident queries use exactly SelectCursor's frame subset;
    /// this borrows the same retained managers as the full EventHandler path.
    pub fn CursorPolicy<'a>(
        &'a self,
        frame: &'a dyn crate::core::input::event_handler_cursor::CursorPolicyFrame,
        scroll: &'a dyn CursorScrollManager,
        state: &'a dyn CursorEventHandlerState,
    ) -> crate::core::input::event_handler_cursor::EventHandlerCursorPolicy<'a> {
        crate::core::input::event_handler_cursor::EventHandlerCursorPolicy {
            frame,
            mouse_event_manager: self.mouse.as_ref(),
            scroll_manager: scroll,
            selection_controller: self.selection.as_ref(),
            state,
        }
    }

    /// The embedding has one local root: these are its already transformed
    /// CSS viewport coordinates. Timestamps remain on the original Web event.
    pub fn HandleMouseEventUpdateStates(&self, event: &WebMouseEvent) {
        match event.GetType() {
            Type::kMouseDown => {
                self.event_handler.ClearMouseCapture();
                let point = event.PositionInRootFrame();
                self.mouse.HandleMousePressEventUpdateStates(
                    event,
                    Some(PointF::new(point.x().floor(), point.y().floor())),
                );
                // EventHandler.cc:950 installs the host-provided native click
                // count on the same retained MouseEventManager before pointer
                // and compatibility mouse dispatch.
                self.mouse.SetClickCount(event.click_count);
                self.selection.SetMouseDownMayStartSelect(false);
            }
            Type::kMouseUp => {
                self.event_handler.ClearMouseCapture();
                self.mouse.SetLastKnownMousePosition(event);
                self.mouse.ReleaseMousePress();
            }
            Type::kMouseMove | Type::kMouseEnter | Type::kMouseLeave => {
                self.mouse.SetLastKnownMousePosition(event);
            }
            _ => (),
        }
    }

    /// Source release cleanup follows pointer/mouse dispatch and selection.
    pub fn HandleMouseReleaseEventUpdateStates(&self) {
        self.mouse.ClearDragHeuristicState();
        self.mouse.InvalidateClick();
        self.selection.SetMouseDownMayStartSelect(false);
    }

    /// Source mouse press heuristic, reached only after uncanceled mousedown.
    /// Selection facts are taken from the existing live selection transaction.
    pub fn HandleMousePressDefault(
        &self,
        event: &WebMouseEvent,
        selection_over_link: bool,
        extending_selection: bool,
    ) {
        self.mouse
            .HandleMousePressEventState(event, selection_over_link, extending_selection);
    }
}

impl CursorMouseEventManager for MouseEventManagerState {
    fn LastKnownMousePositionInViewport(&self) -> CursorPointF {
        let point = MouseEventManagerState::LastKnownMousePositionInViewport(self);
        CursorPointF {
            x: point.x(),
            y: point.y(),
        }
    }
    fn MousePressed(&self) -> bool {
        MouseEventManagerState::MousePressed(self)
    }
    fn MouseDownMayStartDrag(&self) -> bool {
        MouseEventManagerState::MouseDownMayStartDrag(self)
    }
}
impl CursorSelectionController for SelectionControllerState {
    fn MouseDownMayStartSelect(&self) -> bool {
        SelectionControllerState::MouseDownMayStartSelect(self)
    }
}
