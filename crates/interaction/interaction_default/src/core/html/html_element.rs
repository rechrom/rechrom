/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 * Copyright (C) 2004-2008, 2013, 2014 Apple Inc. All rights reserved.
 * Copyright (C) 2009 Torch Mobile Inc. All rights reserved.
 * (http://www.torchmobile.com/)
 * Copyright (C) 2011 Motorola Mobility. All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/html_element.h:503-504
// Source: third_party/blink/renderer/core/html/html_element.cc:4210-4240
// Only keyboard activation is translated here, over the live DOM element; the
// command, access-key and contenteditable keyboard defaults are not connected.

use crate::default_actions_unit::default_event_handler::button::ButtonKeyboard;

/// Source has two independent results: space keydown returns handled from
/// HTMLElement while deliberately leaving Event::DefaultHandled false.
#[derive(Default)]
pub struct KeyboardActivationResult {
    pub matched: bool,
    pub default_handled: bool,
}

pub struct HTMLElement;

// HTMLElement's native arrow-key virtual (html_element.cc:4163-4169) is
// FocusUnit code: interaction_focus core/html/html_element.rs.
pub use interaction_focus::core::html::html_element::{
    HTMLElementNativeArrowKeyState, NativeArrowKeyAxes,
};

impl HTMLElement {
    // Source: html_element.cc:4210-4240.
    pub(crate) fn HandleKeyboardActivationWithOperations(
        kind: &str,
        key: &str,
        char_code: i32,
        operations: &ButtonKeyboard<'_, '_>,
    ) -> KeyboardActivationResult {
        if kind == "keydown" && key == " " {
            operations.SetActive(true);
            return KeyboardActivationResult {
                matched: true,
                default_handled: false,
            };
        }
        if kind == "keypress" {
            match char_code {
                13 => {
                    operations.DispatchSimulatedClick();
                    return KeyboardActivationResult {
                        matched: true,
                        default_handled: true,
                    };
                }
                32 => {
                    return KeyboardActivationResult {
                        matched: true,
                        default_handled: true,
                    }
                }
                _ => {}
            }
        }
        if kind == "keyup" && key == " " {
            if operations.IsActive() {
                operations.DispatchSimulatedClick();
            }
            return KeyboardActivationResult {
                matched: true,
                default_handled: true,
            };
        }
        KeyboardActivationResult::default()
    }
}
