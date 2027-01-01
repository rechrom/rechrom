// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/widget_event_handler.cc:57-86
// Source: third_party/blink/renderer/core/frame/web_frame_widget_impl.cc:1189-1271
use super::{IMouseInputEngine, MouseInput, WebInputEventResult, WebMouseEvent};
use interaction_event_dispatch::core::events::pointer_event_factory::PointerEventFactory;
use interaction_input::public::common::input::{
    web_input_event::{Type, WebInputEvent},
    web_pointer_properties::Button,
};
use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;
use interaction_input_frame::{
    core::events::web_input_event_conversion::{MousePacket, TransformMousePacket},
    InputFrame,
};

pub struct MouseInputEngine;

impl IMouseInputEngine for MouseInputEngine {
    fn HandleInput(
        &self,
        input: MouseInput<'_>,
        frame: InputFrame<'_, '_>,
    ) -> Result<WebInputEventResult, &'static str> {
        let (event, packet, view, control_click) = match input {
            MouseInput::Hover(event) => {
                frame
                    .handler
                    .HandleMouseMoveEvent(frame.turn, event, &[], &[]);
                return Ok(WebInputEventResult::kHandledSystem);
            }
            MouseInput::Widget {
                event,
                packet,
                view,
                control_click,
            } => (event, packet, view, control_click),
        };
        if event.GetType() == Type::kMouseEnter {
            return Ok(WebInputEventResult::kNotHandled);
        }
        let Some(root) = view() else {
            return Ok(WebInputEventResult::kHandledSuppressed);
        };
        if event.GetType() == Type::kMouseDown && IsDoubleAltClick(&event) {
            frame.handler.CancelDelayedNavigationTask();
        }
        let MousePacket {
            event,
            coalesced,
            predicted,
        } = TransformMousePacket(&root, event, packet)?;
        // Listeners may have detached the root or changed its settings.
        let show_on_mouse_up = || {
            view()?;
            let dispatcher = frame.handler.Dispatcher(frame.turn);
            let show = dispatcher
                .GetPage()
                .GetSettings()
                .is_some_and(|settings| settings.show_context_menu_on_mouse_up);
            Some(show)
        };
        let InputFrame { handler, turn } = frame;
        match event.GetType() {
            Type::kMouseMove => {
                handler.HandleMouseMoveEvent(turn, &event, &coalesced, &predicted);
            }
            Type::kMouseLeave => handler.HandleMouseLeaveEvent(turn, &event),
            Type::kContextMenu => return Ok(handler.SendContextMenuEvent(turn, &event, None)),
            Type::kMouseDown => {
                handler.HandleMousePressEvent(turn, &event);
                let button = event.pointer_properties.button;
                let control_left = button == Button::kLeft
                    && event.GetModifiers() & WebInputEvent::kControlKey != 0;
                if (button == Button::kRight || control_left)
                    && show_on_mouse_up() == Some(false)
                    && (!control_left || control_click)
                {
                    MouseContextMenu(frame, event);
                }
            }
            Type::kMouseUp => {
                let result = handler.HandleMouseReleaseEvent(turn, &event);
                if event.pointer_properties.button == Button::kRight
                    && show_on_mouse_up() == Some(true)
                {
                    MouseContextMenu(frame, event);
                }
                return Ok(result);
            }
            _ => return Ok(WebInputEventResult::kNotHandled),
        }
        Ok(WebInputEventResult::kHandledSystem)
    }
}

// WebFrameWidgetImpl::MouseContextMenu uses the already transformed event.
// Its dispatch is complete, so reuse this packet's owned copy.
fn MouseContextMenu(frame: InputFrame<'_, '_>, mut event: WebMouseEvent) {
    event.menu_source_type = MenuSourceType::kMouse;
    event.pointer_properties.id = PointerEventFactory::kMouseId;
    frame
        .handler
        .SendContextMenuEventToTargetFrame(frame.turn, &event);
}

fn IsDoubleAltClick(mouse_event: &WebMouseEvent) -> bool {
    let is_alt_pressed = mouse_event.GetModifiers() & WebInputEvent::kAltKey != 0;
    if !is_alt_pressed {
        return false;
    }
    mouse_event.click_count == 2
}
