/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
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
// Source: third_party/blink/renderer/core/html/forms/base_checkable_input_type.h:1-85
// Source: third_party/blink/renderer/core/html/forms/base_checkable_input_type.cc:1-139
// The dispatcher's activation result owns click rollback across listeners.
// TODO: base_checkable_input_type.cc:118-123 ReadingChecked UseCounter.

use super::html_input_element::HTMLInputElement;
use super::input_type::{InputType, Type, ValueMode};
use crate::default_actions_unit::DefaultEvent;
use std::ops::Deref;

/// Source layout allocation branch, returned to the owning Layout adapter.
/// Interaction chooses no Layout lifecycle and retains no LayoutObject.
pub enum CheckableLayoutObject {
    InputTypeView,
    GenericObject,
}

/// The existing form-data owner consumes the source name/value append.

// Source: base_checkable_input_type.h:40-57.
pub struct BaseCheckableInputType<'a> {
    pub input_type: InputType<'a>,
}
impl<'a> BaseCheckableInputType<'a> {
    // Source: base_checkable_input_type.h:50-53.
    pub fn new(input_type: Type, element: HTMLInputElement<'a>) -> Self {
        Self {
            input_type: InputType::new(input_type, element),
        }
    }
    // Source: base_checkable_input_type.cc:57-65. The embedding forwards this
    // allocation choice to Layout with its existing style owner.
    pub fn CreateLayoutObject(
        &self,
        inline_layout_enabled: bool,
        display_list_item: bool,
    ) -> CheckableLayoutObject {
        if !inline_layout_enabled || display_list_item {
            CheckableLayoutObject::InputTypeView
        } else {
            CheckableLayoutObject::GenericObject
        }
    }
    // base_checkable_input_type.cc:82-96 and the subclass keyup handlers.
    pub fn HandleKeyboardActivation(&self, event: &DefaultEvent<'_>) {
        use crate::activation::KeyboardActivationTarget;
        let target = if self.IsRadioInputType() {
            KeyboardActivationTarget::Radio
        } else {
            KeyboardActivationTarget::Checkbox
        };
        crate::default_actions_unit::default_event_handler::keyboard::HandleInput(
            self.GetElement(), target, event,
        );
    }
    // Source: base_checkable_input_type.cc:98-108.
    pub fn CanSetStringValue(&self) -> bool {
        false
    }
    pub fn MatchesDefaultPseudoClass(&self) -> bool {
        crate::default_actions_unit::HasAttribute(
            &self.GetElement().Context().document,
            self.GetElement().NodeId(),
            "checked",
        )
    }
    pub fn GetValueMode(&self) -> ValueMode {
        ValueMode::kDefaultOn
    }
    // Source: base_checkable_input_type.cc:125-127.
    pub fn IsCheckable(&self) -> bool {
        true
    }
    // Source: base_checkable_input_type.h:55.
    pub fn NeedsShadowSubtree(&self) -> bool {
        false
    }
}
impl<'a> Deref for BaseCheckableInputType<'a> {
    type Target = InputType<'a>;
    fn deref(&self) -> &InputType<'a> {
        &self.input_type
    }
}
