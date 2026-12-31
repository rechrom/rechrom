/*
 * Copyright (C) 2010, 2012 Google Inc. All rights reserved.
 * Copyright (C) 2011 Apple Inc. All rights reserved.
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
// Source: core/html/html_element.cc:4210-4240, core/html/forms/
// keyboard_clickable_input_type_view.cc:41-68, input_type_view.cc:73-77,
// base_checkable_input_type.cc:82-96, checkbox_input_type.cc:63-71,
// radio_input_type.cc:117-193.
#![allow(non_snake_case)]

pub use radio_navigation::{
    IRadioNavigationEngine, IRadioNavigationFrame, RadioArrow, RadioNavigationEngine,
    RadioNavigationInput,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardActivationTarget {
    Button,
    Summary,
    ClickableInput,
    Checkbox,
    Radio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationKey {
    Space,
    Enter,
    Arrow(RadioArrow),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardActivationEvent {
    Down {
        key: ActivationKey,
        ctrl_alt_meta: bool,
    },
    Press {
        key: ActivationKey,
        char_code: i32,
    },
    Up {
        key: ActivationKey,
    },
}

/// Space keydown matches but must leave the event available for keypress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardActivationResult {
    Ignored,
    Matched,
    Handled,
}

// Kept: live Element flags and the original event for synchronous clicks.
pub trait IKeyboardActivationFrame: IRadioNavigationFrame {
    fn HasLayoutObject(&self) -> bool;
    fn SetActive(&self, active: bool);
    fn IsActive(&self) -> bool;
    fn Checked(&self) -> bool;
    fn FocusRadio(&self, node: u64);
    fn DispatchSimulatedClick(&self, node: u64);
}

pub struct KeyboardActivationInput<'a> {
    pub node: u64,
    pub target: KeyboardActivationTarget,
    pub event: KeyboardActivationEvent,
    pub frame: &'a dyn IKeyboardActivationFrame,
}

// Kept: keyboard activation virtuals installed by the activation owner.
pub trait IKeyboardActivationEngine {
    fn HandleKey(&self, input: &KeyboardActivationInput<'_>) -> KeyboardActivationResult;
}

pub struct KeyboardActivationEngine {
    radio: Box<dyn IRadioNavigationEngine>,
}

impl KeyboardActivationEngine {
    pub fn new(radio: Box<dyn IRadioNavigationEngine>) -> Self {
        Self { radio }
    }
}

impl Default for KeyboardActivationEngine {
    fn default() -> Self {
        Self::new(Box::new(RadioNavigationEngine))
    }
}

impl IKeyboardActivationEngine for KeyboardActivationEngine {
    fn HandleKey(&self, input: &KeyboardActivationInput<'_>) -> KeyboardActivationResult {
        use ActivationKey::*;
        use KeyboardActivationEvent::*;
        use KeyboardActivationResult::*;
        use KeyboardActivationTarget::*;
        let frame = input.frame;
        match input.event {
            Down { key, ctrl_alt_meta } => {
                if input.target == Radio && !frame.HasLayoutObject() {
                    return Ignored;
                }
                match key {
                    Space => {
                        frame.SetActive(true);
                        Matched
                    }
                    Arrow(arrow) if input.target == Radio && !ctrl_alt_meta => {
                        let Some(node) = self.radio.Destination(&RadioNavigationInput {
                            node: input.node,
                            arrow,
                            frame,
                        }) else {
                            return Ignored;
                        };
                        frame.FocusRadio(node);
                        frame.DispatchSimulatedClick(node);
                        Handled
                    }
                    _ => Ignored,
                }
            }
            Press { key, char_code } => {
                // KeyboardClickableInputTypeView uses key. HTMLElement
                // and BaseCheckableInputType use the character code.
                let click = match input.target {
                    ClickableInput => key == Enter,
                    Button | Summary => char_code == 13,
                    Checkbox | Radio => false,
                };
                if click {
                    frame.DispatchSimulatedClick(input.node);
                    return Handled;
                }
                let space = if input.target == ClickableInput {
                    key == Space
                } else {
                    char_code == 32
                };
                if space {
                    Handled
                } else {
                    Ignored
                }
            }
            // KeyboardEventManager has spatial navigation disabled.
            Up { key: Space } => {
                if input.target == Radio && frame.Checked() {
                    frame.SetActive(false);
                    return Ignored;
                }
                if frame.IsActive() {
                    frame.DispatchSimulatedClick(input.node);
                }
                Handled
            }
            Up { .. } => Ignored,
        }
    }
}
