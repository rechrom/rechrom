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
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/keyboard_clickable_input_type_view.h:1-54
// Source: third_party/blink/renderer/core/html/forms/keyboard_clickable_input_type_view.cc:1-70
// The three key handlers are the view's; the types deriving from it
// (BaseButtonInputType, FileInputType, ColorInputType) call them from their
// InputTypeView overrides. A file or color input whose own type is not
// translated further is this view alone.

use super::html_input_element::HTMLInputElement;
use super::input_type::{InputType, Type};
use super::input_type_view::InputTypeView;
use crate::default_actions_unit::DefaultEvent;

// Source: keyboard_clickable_input_type_view.h:40-49.
pub struct KeyboardClickableInputTypeView<'a> {
    input_type: InputType<'a>,
}
impl<'a> KeyboardClickableInputTypeView<'a> {
    // Source: keyboard_clickable_input_type_view.h:43-44.
    pub fn new(input_type: Type, element: HTMLInputElement<'a>) -> Self {
        Self {
            input_type: InputType::new(input_type, element),
        }
    }
    // keyboard_clickable_input_type_view.cc:41-68.
    pub fn HandleActivation(element: &HTMLInputElement<'_>, event: &DefaultEvent<'_>) {
        crate::default_actions_unit::default_event_handler::keyboard::HandleInput(
            element, crate::activation::KeyboardActivationTarget::ClickableInput, event,
        );
    }
}
impl<'a> InputTypeView<'a> for KeyboardClickableInputTypeView<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.input_type.GetElement()
    }
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        Self::HandleActivation(self.GetElement(), event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        Self::HandleActivation(self.GetElement(), event);
    }
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        Self::HandleActivation(self.GetElement(), event);
    }
}
