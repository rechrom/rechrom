// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/widget_event_handler.cc:166-177,206-218
use interaction_autoscroll::{AutoscrollEngine, IAutoscrollEngine};
use interaction_cursor::{
    CursorEngine, CursorInput, CursorRefresh, CursorSelection, CursorUpdateRegistration,
    CursorUpdateRegistry, ICursorEngine,
};
use interaction_drag::{DragTargetEngine, IDragTargetEngine};
use interaction_drag_source::{DragSourceEngine, IDragSourceEngine};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_gesture_input::{GestureInput, GestureInputEngine, IGestureInputEngine};
use interaction_hover::{HoverDispatch, HoverEngine, IHoverEngine};
use interaction_input::host::input_preferences::InputPreferences;
use interaction_input::platform::widget::input::frame_aligned_input_queue::BorrowedInputPacket;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use interaction_input::public::common::input::web_pointer_event::WebPointerEvent;
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_keyboard_event::WebKeyboardEvent,
};
use interaction_input_frame::node_removal::{
    ElementRemoval, NodeRemoval, NodeRemovalRegistration, NodeRemovalRegistry,
};
use interaction_input_frame::{
    core::{
        events::web_input_event_conversion::LocalFrameRootView,
        input::event_handler::{EventHandler, EventHandlerTimerTask, EventHandlerTurn},
    },
    InputFrame,
};
use interaction_keyboard_input::{
    IKeyboardInputClient, IKeyboardInputEngine, KeyboardInputEngine, WidgetKeyboardState,
};
use interaction_mouse_input::{IMouseInputEngine, MouseInput, MouseInputEngine};
use interaction_pointer_input::{IPointerInputEngine, PointerInput, PointerInputEngine};
use interaction_wheel_input::{IWheelInputEngine, WheelInputEngine};
use interaction_scroll_controls::{IScrollControlsEngine, ScrollControlsEngine};
use std::rc::Rc;

/// The widget owns dispatch policy. It borrows the current frame, its
/// keyboard state and its gesture target for one synchronous input.
pub struct EventHandlingEngine {
    removals: NodeRemovalRegistry,
    _removal_registrations: [Option<NodeRemovalRegistration>; 2],
    pointer: Box<dyn IPointerInputEngine>,
    mouse: Box<dyn IMouseInputEngine>,
    keyboard: Box<dyn IKeyboardInputEngine>,
    gesture: Box<dyn IGestureInputEngine>,
    wheel: Box<dyn IWheelInputEngine>,
    scroll_controls: Box<dyn IScrollControlsEngine>,
    cursor: Box<dyn ICursorEngine>,
    cursor_updates: CursorUpdateRegistry,
    _cursor_registration: Option<CursorUpdateRegistration>,
    hover: HoverDispatch,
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
            Box::new(ScrollControlsEngine),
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
        mut pointer: Box<dyn IPointerInputEngine>,
        mut mouse: Box<dyn IMouseInputEngine>,
        keyboard: Box<dyn IKeyboardInputEngine>,
        gesture: Box<dyn IGestureInputEngine>,
        wheel: Box<dyn IWheelInputEngine>,
        scroll_controls: Box<dyn IScrollControlsEngine>,
        mut cursor: Box<dyn ICursorEngine>,
        hover: Box<dyn IHoverEngine>,
        drag_target: Box<dyn IDragTargetEngine>,
        drag_source: Box<dyn IDragSourceEngine>,
        autoscroll: Box<dyn IAutoscrollEngine>,
    ) -> Self {
        // EventHandler::NodeWillBeRemoved (event_handler.h:92-95) runs
        // mouse before pointer, independently of the input constructor order.
        let mut removals = NodeRemovalRegistry::default();
        let registrations = [
            mouse.RegisterNodeRemoval(&mut removals),
            pointer.RegisterNodeRemoval(&mut removals),
        ];
        let mut cursor_updates = CursorUpdateRegistry::default();
        let cursor_registration = cursor.RegisterCursorUpdates(&mut cursor_updates);
        Self {
            removals,
            _removal_registrations: registrations,
            pointer,
            mouse,
            keyboard,
            gesture,
            wheel,
            scroll_controls,
            cursor,
            cursor_updates,
            _cursor_registration: cursor_registration,
            hover: HoverDispatch::new(hover),
            drag_target,
            drag_source,
            autoscroll: Rc::from(autoscroll),
        }
    }

    pub fn NotifyNodeWillBeRemoved(&self, node: &NodeRemoval<'_>) {
        self.removals.NodeWillBeRemoved(node);
    }

    pub fn NotifyElementRemoved(&self, element: &ElementRemoval<'_>) {
        self.removals.ElementRemoved(element);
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

    pub fn ListensForCursorRefresh(&self, refresh: CursorRefresh) -> bool {
        match refresh {
            CursorRefresh::Lifecycle { .. } => self.cursor_updates.ListensForPostLayout(),
            CursorRefresh::Timer => self.cursor_updates.ListensForTimer(),
        }
    }

    pub fn ListensForPostLayoutHover(&self) -> bool {
        self.hover.ListensForPostLayout()
    }

    pub fn ShouldScheduleHoverUpdate(&self, cursor_visible: bool) -> bool {
        self.hover.HoveredElementDetached(cursor_visible)
    }

    /// All timer kinds still consume the original frame generation. Only
    /// hover delivery depends on the lifetime of the hover subscription.
    pub fn RunTimerTask(&self, frame: InputFrame<'_, '_>, task: &EventHandlerTimerTask) {
        frame.handler.RunTimerTask(frame.turn, task, &self.hover);
    }

    pub fn SelectCursor(&self, input: CursorInput<'_>) -> CursorSelection {
        self.cursor.SelectCursor(input)
    }

    /// Each frame in a wheel turn borrows this same policy. A wheel turn
    /// needs no bindings for the other device classes.
    pub fn ScrollControls(&self) -> &dyn IScrollControlsEngine {
        self.scroll_controls.as_ref()
    }

    pub fn WheelInput(&self) -> &dyn IWheelInputEngine {
        self.wheel.as_ref()
    }

    pub fn KeyboardInput(&self) -> &dyn IKeyboardInputEngine {
        self.keyboard.as_ref()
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

    pub fn HandleGestureInput<'scope>(
        &self,
        event: WebGestureEvent,
        view: &LocalFrameRootView,
        handler: &EventHandler,
        turn: &dyn EventHandlerTurn<'scope>,
        highlight: &dyn Fn(Option<u64>),
        fade: &dyn Fn(),
    ) -> WebInputEventResult {
        self.gesture.HandleInput(GestureInput {
            event,
            view,
            frame: InputFrame { handler, turn },
            highlight,
            fade,
        })
    }

    pub fn HandleMouseInput<'scope>(
        &self,
        event: WebMouseEvent,
        packet: BorrowedInputPacket<'_>,
        handler: &EventHandler,
        turn: &dyn EventHandlerTurn<'scope>,
        view: &dyn Fn() -> Option<LocalFrameRootView>,
        control_click: bool,
    ) -> Result<WebInputEventResult, &'static str> {
        self.mouse.HandleInput(
            MouseInput::Widget {
                event,
                packet,
                view,
                control_click,
            },
            InputFrame { handler, turn },
        )
    }

    pub fn RecomputeHover(&self, frame: InputFrame<'_, '_>) -> Result<(), &'static str> {
        // Frame binding can reenter the embedding after the scheduler's check.
        if !self.ListensForPostLayoutHover() {
            return Ok(());
        }
        if let Some(event) = frame
            .handler
            .RecomputeMouseHoverStateIfNeeded(frame.turn, &self.hover)
        {
            self.mouse.HandleInput(MouseInput::Hover(&event), frame)?;
        }
        Ok(())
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
            &PointerInput {
                frame: InputFrame { handler, turn },
                notify,
                view,
            },
        )
    }
}
