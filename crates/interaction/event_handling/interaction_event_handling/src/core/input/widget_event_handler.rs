// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/widget_event_handler.cc:166-177,206-218
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

use super::event_handler::{EventHandler, EventHandlerTurn, HitTestResult};
use super::event_handler_cursor_owners::BestTapNode;
use super::gesture_manager::GestureEventWithHitTestResults;
use crate::core::events::web_input_event_conversion::{
    LocalFrameRootView, TransformMousePacket, TransformPointerPacket,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use std::rc::Rc;
use interaction_autoscroll::{AutoscrollEngine, IAutoscrollEngine};
use interaction_cursor::{CursorEngine, CursorInput, CursorSelection, ICursorEngine};
use interaction_gesture_input::{GestureInputEngine, IGestureInputEngine, IGestureInputTarget};
use interaction_input::host::input_preferences::InputPreferences;
use interaction_input::platform::widget::input::frame_aligned_input_queue::BorrowedInputPacket;
use interaction_input::public::common::input::web_pointer_event::WebPointerEvent;
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_keyboard_event::WebKeyboardEvent,
};
use interaction_drag::{DragTargetEngine, IDragTargetEngine};
use interaction_drag_source::{DragSourceEngine, IDragSourceEngine};
use interaction_hover::{HoverEngine, IHoverEngine};
use interaction_keyboard_input::{
    IKeyboardInputClient, IKeyboardInputEngine, KeyboardInputEngine, WidgetKeyboardState,
};
use interaction_mouse_input::{
    IMouseInputClient, IMouseInputEngine, MouseContextMenuSettings, MouseInputEngine,
};
use interaction_pointer_input::{
    IPointerInputClient, IPointerInputEngine, PointerInputEngine, PointerPacket,
};
use interaction_wheel_input::{IWheelInputEngine, WheelInputEngine};

/// The widget owns dispatch policy. It borrows the current frame, its
/// keyboard state and its gesture target for one synchronous input.
pub struct EventHandlingEngine {
    pointer: Box<dyn IPointerInputEngine>,
    mouse: Box<dyn IMouseInputEngine>,
    keyboard: Box<dyn IKeyboardInputEngine>,
    gesture: Box<dyn IGestureInputEngine>,
    wheel: Box<dyn IWheelInputEngine>,
    cursor: Box<dyn ICursorEngine>,
    hover: Box<dyn IHoverEngine>,
    drag_target: Box<dyn IDragTargetEngine>,
    drag_source: Box<dyn IDragSourceEngine>,
    // Layout and ScrollManager retain the Page's controller across input turns.
    autoscroll: Rc<dyn IAutoscrollEngine>,
}

impl Default for EventHandlingEngine {
    fn default() -> Self {
        Self::new(
            Box::new(PointerInputEngine),
            Box::new(MouseInputEngine),
            Box::new(KeyboardInputEngine),
            Box::new(GestureInputEngine),
            Box::new(WheelInputEngine),
            Box::new(CursorEngine),
            Box::new(HoverEngine),
            Box::new(DragTargetEngine),
            Box::new(DragSourceEngine),
            Box::new(AutoscrollEngine::default()),
        )
    }
}

impl EventHandlingEngine {
    pub fn new(
        pointer: Box<dyn IPointerInputEngine>,
        mouse: Box<dyn IMouseInputEngine>,
        keyboard: Box<dyn IKeyboardInputEngine>,
        gesture: Box<dyn IGestureInputEngine>,
        wheel: Box<dyn IWheelInputEngine>,
        cursor: Box<dyn ICursorEngine>,
        hover: Box<dyn IHoverEngine>,
        drag_target: Box<dyn IDragTargetEngine>,
        drag_source: Box<dyn IDragSourceEngine>,
        autoscroll: Box<dyn IAutoscrollEngine>,
    ) -> Self {
        Self {
            pointer,
            mouse,
            keyboard,
            gesture,
            wheel,
            cursor,
            hover,
            drag_target,
            drag_source,
            autoscroll: Rc::from(autoscroll),
        }
    }

    pub fn AutoscrollEngine(&self) -> Rc<dyn IAutoscrollEngine> {
        self.autoscroll.clone()
    }

    pub fn DragSourceEngine(&self) -> &dyn IDragSourceEngine {
        self.drag_source.as_ref()
    }

    pub fn DragTargetEngine(&self) -> &dyn IDragTargetEngine {
        self.drag_target.as_ref()
    }

    /// Post-layout updates and timer callbacks borrow the same child.
    pub fn HoverEngine(&self) -> &dyn IHoverEngine {
        self.hover.as_ref()
    }

    pub fn SelectCursor(&self, input: CursorInput<'_>) -> CursorSelection {
        self.cursor.SelectCursor(input)
    }

    /// Each frame in a wheel turn borrows this same policy. A wheel turn
    /// needs no bindings for the other device classes.
    pub fn WheelInput(&self) -> &dyn IWheelInputEngine {
        self.wheel.as_ref()
    }

    pub fn HandleKeyboardInput(
        &self,
        event: &WebKeyboardEvent,
        state: &WidgetKeyboardState,
        preferences: &InputPreferences,
        client: &dyn IKeyboardInputClient,
    ) -> WebInputEventResult {
        self.keyboard.HandleInput(event, state, preferences, client)
    }

    // WebFrameWidgetImpl::HandleGestureEvent (cc:1274-1408). The Page has
    // already routed scroll and double tap. The remaining gestures use a
    // single hit across frames, including touch adjustment.
    pub fn HandleGestureInput<'scope>(
        &self,
        mut event: WebGestureEvent,
        view: &LocalFrameRootView,
        handler: &EventHandler,
        turn: &dyn EventHandlerTurn<'scope>,
        highlight: &dyn Fn(Option<u64>),
        fade: &dyn Fn(),
    ) -> WebInputEventResult {
        debug_assert!(!event.IsScrollEvent());
        event.SetFrameScale(view.input_events_scale_factor);
        event.SetFrameTranslate(
            view.visual_viewport_visible_rect_origin.OffsetFromOrigin() + view.elastic_overscroll,
        );
        let targeted = handler.TargetGestureEvent(turn, &event, false);
        self.gesture.HandleInput(&WidgetGestureTarget {
            targeted: &targeted,
            handler,
            turn,
            highlight,
            fade,
        })
    }

    // WidgetEventHandler::HandleInputEvent and HandleMouseDown (cc:57-86,179-188).
    // Mouse enter is synthesized during boundary dispatch. An absent view
    // suppresses other mouse input before a manager can see it.
    pub fn HandleMouseInput<'scope>(
        &self,
        event: WebMouseEvent,
        packet: BorrowedInputPacket<'_>,
        handler: &EventHandler,
        turn: &dyn EventHandlerTurn<'scope>,
        view: &dyn Fn() -> Option<LocalFrameRootView>,
        control_click: bool,
    ) -> Result<WebInputEventResult, &'static str> {
        if event.GetType() == Type::kMouseEnter {
            return Ok(WebInputEventResult::kNotHandled);
        }
        let Some(root) = view() else {
            return Ok(WebInputEventResult::kHandledSuppressed);
        };
        if event.GetType() == Type::kMouseDown && IsDoubleAltClick(&event) {
            handler.CancelDelayedNavigationTask();
        }
        let packet = TransformMousePacket(&root, event, packet)?;
        Ok(self.mouse.HandleInput(
            packet,
            &WidgetMouseClient {
                handler,
                turn,
                view,
                control_click,
            },
        ))
    }

    pub fn HandlePointerInput<'scope>(
        &self,
        packet: BorrowedInputPacket<'_>,
        handler: &EventHandler,
        turn: &dyn EventHandlerTurn<'scope>,
        notify: &dyn Fn(&WebPointerEvent),
        view: &dyn Fn() -> Option<LocalFrameRootView>,
    ) -> Result<WebInputEventResult, &'static str> {
        self.pointer.HandleInput(
            packet,
            &WidgetPointerClient {
                handler,
                turn,
                notify,
                view,
            },
        )
    }
}

struct WidgetGestureTarget<'call, 'scope> {
    targeted: &'call GestureEventWithHitTestResults<HitTestResult>,
    handler: &'call EventHandler,
    turn: &'call dyn EventHandlerTurn<'scope>,
    highlight: &'call dyn Fn(Option<u64>),
    fade: &'call dyn Fn(),
}

impl IGestureInputTarget for WidgetGestureTarget<'_, '_> {
    fn Event(&self) -> &WebGestureEvent {
        &self.targeted.event
    }

    fn EnableTapHighlight(&self) {
        (self.highlight)(BestTapNode(&self.targeted.result));
    }

    fn FadeTapHighlight(&self) {
        (self.fade)();
    }

    fn Dispatch(&self) -> WebInputEventResult {
        self.handler
            .HandleTargetedGestureEvent(self.turn, self.targeted)
    }
}

struct WidgetPointerClient<'call, 'scope> {
    handler: &'call EventHandler,
    turn: &'call dyn EventHandlerTurn<'scope>,
    notify: &'call dyn Fn(&WebPointerEvent),
    view: &'call dyn Fn() -> Option<LocalFrameRootView>,
}

impl IPointerInputClient for WidgetPointerClient<'_, '_> {
    // widget_event_handler.cc:206-218. A previous contact may have run
    // script. Read fresh geometry once for this pointer and all its samples.
    fn HandlePointerEvent(&self, mut packet: PointerPacket) -> Option<WebInputEventResult> {
        (self.notify)(&packet.event);
        let view = (self.view)()?;
        TransformPointerPacket(&view, &mut packet);
        Some(self.handler.HandlePointerEvent(
            self.turn,
            &packet.event,
            &packet.coalesced,
            &packet.predicted,
        ))
    }

    fn DispatchBufferedTouchEvents(&self) -> WebInputEventResult {
        self.handler.DispatchBufferedTouchEvents(self.turn)
    }
}

struct WidgetMouseClient<'call, 'scope> {
    handler: &'call EventHandler,
    turn: &'call dyn EventHandlerTurn<'scope>,
    view: &'call dyn Fn() -> Option<LocalFrameRootView>,
    control_click: bool,
}

impl IMouseInputClient for WidgetMouseClient<'_, '_> {
    fn HandleMouseMoveEvent(
        &self,
        event: &WebMouseEvent,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
    ) {
        self.handler
            .HandleMouseMoveEvent(self.turn, event, coalesced, predicted);
    }

    fn HandleMouseLeaveEvent(&self, event: &WebMouseEvent) {
        self.handler.HandleMouseLeaveEvent(self.turn, event);
    }

    fn HandleMousePressEvent(&self, event: &WebMouseEvent) {
        self.handler.HandleMousePressEvent(self.turn, event);
    }

    fn HandleMouseReleaseEvent(&self, event: &WebMouseEvent) -> WebInputEventResult {
        self.handler.HandleMouseReleaseEvent(self.turn, event)
    }

    fn SendContextMenuEvent(&self, event: &WebMouseEvent) -> WebInputEventResult {
        self.handler.SendContextMenuEvent(self.turn, event, None)
    }

    fn ContextMenuSettings(&self) -> Option<MouseContextMenuSettings> {
        (self.view)()?;
        let dispatcher = self.handler.Dispatcher(self.turn);
        let show_on_mouse_up = dispatcher
            .GetPage()
            .GetSettings()
            .is_some_and(|settings| settings.show_context_menu_on_mouse_up);
        Some(MouseContextMenuSettings {
            show_on_mouse_up,
            control_click: self.control_click,
        })
    }

    fn SendContextMenuEventToTargetFrame(&self, event: &WebMouseEvent) {
        self.handler
            .SendContextMenuEventToTargetFrame(self.turn, event);
    }
}

// Source: widget_event_handler.cc:166-177
pub fn IsDoubleAltClick(mouse_event: &WebMouseEvent) -> bool {
    let is_alt_pressed = mouse_event.GetModifiers() & WebInputEvent::kAltKey != 0;
    if !is_alt_pressed {
        return false;
    }
    mouse_event.click_count == 2
}
