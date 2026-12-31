// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/widget_event_handler.cc:57-86
// Source: third_party/blink/renderer/core/frame/web_frame_widget_impl.cc:1189-1271
use super::{
    IMouseInputClient, IMouseInputEngine, MousePacket, WebInputEventResult, WebMouseEvent,
};
use interaction_event_dispatch::core::events::pointer_event_factory::PointerEventFactory;
use interaction_input::public::common::input::{
    web_input_event::{Type, WebInputEvent},
    web_pointer_properties::Button,
};
use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;

pub struct MouseInputEngine;

impl IMouseInputEngine for MouseInputEngine {
    fn HandleInput(
        &self,
        packet: MousePacket,
        client: &dyn IMouseInputClient,
    ) -> WebInputEventResult {
        let MousePacket {
            event,
            coalesced,
            predicted,
        } = packet;
        match event.GetType() {
            Type::kMouseMove => client.HandleMouseMoveEvent(&event, &coalesced, &predicted),
            Type::kMouseLeave => client.HandleMouseLeaveEvent(&event),
            Type::kContextMenu => return client.SendContextMenuEvent(&event),
            Type::kMouseDown => {
                client.HandleMousePressEvent(&event);
                // WebFrameWidgetImpl::HandleMouseDown runs even if the
                // press was swallowed. A listener may have changed the Page.
                let button = event.pointer_properties.button;
                let control_left = button == Button::kLeft
                    && event.GetModifiers() & WebInputEvent::kControlKey != 0;
                if (button == Button::kRight || control_left)
                    && client.ContextMenuSettings().is_some_and(|settings| {
                        !settings.show_on_mouse_up && (!control_left || settings.control_click)
                    })
                {
                    MouseContextMenu(client, event);
                }
            }
            Type::kMouseUp => {
                let result = client.HandleMouseReleaseEvent(&event);
                if event.pointer_properties.button == Button::kRight
                    && client
                        .ContextMenuSettings()
                        .is_some_and(|settings| settings.show_on_mouse_up)
                {
                    MouseContextMenu(client, event);
                }
                return result;
            }
            _ => return WebInputEventResult::kNotHandled,
        }
        WebInputEventResult::kHandledSystem
    }
}

// WebFrameWidgetImpl::MouseContextMenu uses the already transformed event.
// Its dispatch is complete, so reuse this packet's owned copy.
fn MouseContextMenu(client: &dyn IMouseInputClient, mut event: WebMouseEvent) {
    event.menu_source_type = MenuSourceType::kMouse;
    event.pointer_properties.id = PointerEventFactory::kMouseId;
    client.SendContextMenuEventToTargetFrame(&event);
}
