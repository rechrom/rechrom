/*
 * Copyright (C) 2014 Google Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are
 * met:
 *
 *     * Redistributions of source code must retain the above copyright
 * notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above
 * copyright notice, this list of conditions and the following disclaimer
 * in the documentation and/or other materials provided with the
 * distribution.
 *     * Neither the name of Google Inc. nor the names of its
 * contributors may be used to endorse or promote products derived from
 * this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
 * "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
 * LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
 * A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
 * OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
 * SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
 * LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/frame/web_frame_widget_impl.cc:1061-1150,1419-1470,5626-5629
use super::{
    FocusedPluginKeyboardState, IKeyboardInputClient, IKeyboardInputEngine, InputPreferences,
    WebInputEventResult, WebKeyboardEvent, WidgetKeyboardState,
};
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};

pub struct KeyboardInputEngine;

impl IKeyboardInputEngine for KeyboardInputEngine {
    fn HandleInput(
        &self,
        event: &WebKeyboardEvent,
        state: &WidgetKeyboardState,
        preferences: &InputPreferences,
        client: &dyn IKeyboardInputClient,
    ) -> WebInputEventResult {
        if event.GetType() == Type::kChar {
            return HandleCharEvent(event, state, client);
        }
        debug_assert!(matches!(
            event.GetType(),
            Type::kRawKeyDown | Type::kKeyDown | Type::kKeyUp
        ));
        state.suppress_next_keypress_event.set(false);
        if let Some(result) = client.HandlePopupKeyEvent(event) {
            if event.GetType() == Type::kRawKeyDown {
                state.suppress_next_keypress_event.set(true);
            }
            return if preferences.page_popup_copy_paste {
                result
            } else {
                WebInputEventResult::kHandledSystem
            };
        }
        let Some(result) =
            client.WithFocusedFrame(&|frame| frame.handler.KeyEvent(frame.turn, event))
        else {
            return WebInputEventResult::kNotHandled;
        };
        if !client.HasLocalRoot() {
            return result;
        }
        if result != WebInputEventResult::kNotHandled {
            if event.GetType() == Type::kRawKeyDown {
                let suppress = match client.FocusedPluginKeyboardState() {
                    Some(FocusedPluginKeyboardState::NotEmbeddedObject) => true,
                    Some(FocusedPluginKeyboardState::EmbeddedObject {
                        supports_keyboard_focus,
                    }) => event.windows_key_code == 0x09 && supports_keyboard_focus == Some(true),
                    None => false,
                };
                if suppress {
                    state.suppress_next_keypress_event.set(true);
                }
            }
            return result;
        }
        let menu_type = if preferences.menu_key_on_key_up {
            Type::kKeyUp
        } else {
            Type::kRawKeyDown
        };
        let modifiers = event.GetModifiers() & WebInputEvent::kInputModifiers;
        let menu_key = modifiers == 0 && event.windows_key_code == 0x5d;
        let shift_f10 = preferences.shift_f10_context_menu
            && modifiers == WebInputEvent::kShiftKey
            && event.windows_key_code == 0x79;
        if (menu_key && event.GetType() == menu_type)
            || (shift_f10 && event.GetType() == Type::kRawKeyDown)
        {
            client.SendKeyboardContextMenu();
            return WebInputEventResult::kHandledSystem;
        }
        WebInputEventResult::kNotHandled
    }
}

fn HandleCharEvent(
    event: &WebKeyboardEvent,
    state: &WidgetKeyboardState,
    client: &dyn IKeyboardInputClient,
) -> WebInputEventResult {
    let suppress = state.suppress_next_keypress_event.replace(false);
    if let Some(result) = client.HandlePopupKeyEvent(event) {
        return result;
    }
    client
        .WithFocusedFrame(&|frame| {
            if !event.IsCharacterKey() {
                return WebInputEventResult::kHandledSuppressed;
            }
            if frame.handler.HandleAccessKey(frame.turn, event) {
                return WebInputEventResult::kHandledSystem;
            }
            if event.is_system_key {
                return WebInputEventResult::kNotHandled;
            }
            if suppress {
                return WebInputEventResult::kHandledSuppressed;
            }
            frame.handler.KeyEvent(frame.turn, event)
        })
        .unwrap_or(if suppress {
            WebInputEventResult::kHandledSuppressed
        } else {
            WebInputEventResult::kNotHandled
        })
}
