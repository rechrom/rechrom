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
// Source: third_party/blink/renderer/core/html/forms/base_button_input_type.h:1-72
// Source: third_party/blink/renderer/core/html/forms/base_button_input_type.cc:1-116
// BaseButtonInputType : InputType, KeyboardClickableInputTypeView. The
// concrete button types (submit, reset, button, image) are the views; each
// forwards the keyboard handling here and adds its DOMActivate default.

pub use super::input_type::InputTypeFormData as ButtonFormData;
use super::html_input_element::HTMLInputElement;
use super::input_type::{BaseAppearanceValue, InputType, Type, ValueMode};
use super::keyboard_clickable_input_type_view::KeyboardClickableInputTypeView;
use crate::default_actions_unit::DefaultEvent;
use std::ops::Deref;

/// Typed allocation/style values consumed by the owning Layout/Style adapter.
pub enum ButtonLayoutObject {
    LayoutBlockFlow,
}
pub enum ButtonAppearance {
    PushButton,
}
pub trait ButtonStyleAdjustment {
    fn SetShouldIgnoreOverflowPropertyForInlineBlockBaseline(&mut self);
    fn SetInlineBlockBaselineEdgeContentBox(&mut self);
    fn BaseInputAdjustStyle(&mut self);
}

// Source: base_button_input_type.h:39-67.
pub struct BaseButtonInputType<'a> {
    pub input_type: InputType<'a>,
}
impl<'a> BaseButtonInputType<'a> {
    // Source: base_button_input_type.cc:44-50.
    pub fn new(input_type: Type, element: HTMLInputElement<'a>) -> Self {
        Self {
            input_type: InputType::new(input_type, element),
        }
    }
    // Source: base_button_input_type.cc:62-65.
    pub fn SupportsPopoverTriggering(&self) -> bool {
        true
    }
    // Source: base_button_input_type.cc:72-89.
    pub fn ShouldSaveAndRestoreFormControlState(&self) -> bool {
        false
    }
    pub fn IsAutoDirectionalityFormAssociated(&self) -> bool {
        true
    }
    pub fn AppendToFormData(&self, _data: &mut dyn ButtonFormData) {}
    pub fn AutoAppearance(&self) -> ButtonAppearance {
        ButtonAppearance::PushButton
    }
    pub fn CreateLayoutObject(&self) -> ButtonLayoutObject {
        ButtonLayoutObject::LayoutBlockFlow
    }
    // Source: base_button_input_type.cc:91-101.
    pub fn GetValueMode(&self) -> ValueMode {
        ValueMode::kDefault
    }
    // Source: base_button_input_type.cc:110-114.
    pub fn SupportsBaseAppearance(&self, value: BaseAppearanceValue, enabled: bool) -> bool {
        enabled && value == BaseAppearanceValue::kBase
    }

    // KeyboardClickableInputTypeView's handlers, inherited by every button
    // type's view.
    pub fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeydownEventFor(self.GetElement(), event);
    }
    pub fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeypressEventFor(self.GetElement(), event);
    }
    pub fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeyupEventFor(self.GetElement(), event);
    }
}
impl<'a> Deref for BaseButtonInputType<'a> {
    type Target = InputType<'a>;
    fn deref(&self) -> &Self::Target {
        &self.input_type
    }
}

/// The InputTypeView of a button type: the KeyboardClickableInputTypeView
/// handlers plus the type's own DOMActivate default.
macro_rules! button_input_type_view {
    ($type:ident) => {
        impl<'a> super::input_type_view::InputTypeView<'a> for $type<'a> {
            fn GetElement(&self) -> &super::html_input_element::HTMLInputElement<'a> {
                self.base.GetElement()
            }
            fn HasActivationBehavior(&self) -> bool {
                true
            }
            fn HandleKeydownEvent(&self, event: &crate::default_actions_unit::DefaultEvent<'_>) {
                self.base.HandleKeydownEvent(event);
            }
            fn HandleKeypressEvent(&self, event: &crate::default_actions_unit::DefaultEvent<'_>) {
                self.base.HandleKeypressEvent(event);
            }
            fn HandleKeyupEvent(&self, event: &crate::default_actions_unit::DefaultEvent<'_>) {
                self.base.HandleKeyupEvent(event);
            }
            fn HandleDOMActivateEvent(
                &self,
                event: &crate::default_actions_unit::DefaultEvent<'_>,
            ) {
                $type::HandleDOMActivateEvent(self, event);
            }
        }
    };
}
pub(super) use button_input_type_view;
