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
// Source: third_party/blink/renderer/core/html/forms/checkbox_input_type.h:1-67
// Source: third_party/blink/renderer/core/html/forms/checkbox_input_type.cc:1-139

use super::base_checkable_input_type::BaseCheckableInputType;
use super::html_input_element::HTMLInputElement;
use super::input_type::{BaseAppearanceValue, CheckableLocale, TextFieldEventBehavior, Type};
use super::input_type_view::{ClickHandlingState, InputTypeView};
use crate::default_actions_unit::DefaultEvent;
use std::ops::Deref;

// Source: checkbox_input_type.h:38-56.
pub struct CheckboxInputType<'a> {
    pub base: BaseCheckableInputType<'a>,
}
impl<'a> CheckboxInputType<'a> {
    // Source: checkbox_input_type.h:40-41.
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            base: BaseCheckableInputType::new(Type::kCheckbox, element),
        }
    }
    // Source: checkbox_input_type.cc:47-49.
    pub fn CountUsage(&self) { /* TODO: checkbox_input_type.cc:48 UseCounter. */
    }
    // Source: checkbox_input_type.cc:51-53.
    pub fn AutoAppearance(&self) -> CheckableAppearance {
        CheckableAppearance::kCheckbox
    }
    // Source: checkbox_input_type.cc:55-57.
    pub fn ValueMissingWithState(required: bool, checked: bool) -> bool {
        required && !checked
    }
    // Source: checkbox_input_type.cc:59-61; input_type.cc:745-747.
    pub fn ValueMissingText(&self, locale: &dyn CheckableLocale) -> String {
        locale.ValueMissingCheckbox()
    }
    // Source: checkbox_input_type.cc:127-129.
    pub fn ShouldAppearIndeterminate(&self) -> bool {
        self.GetElement().indeterminate()
    }
    // Source: checkbox_input_type.cc:131-137.
    pub fn SupportsBaseAppearance(
        &self,
        value: BaseAppearanceValue,
        appearance_base_enabled: bool,
    ) -> bool {
        if !appearance_base_enabled {
            return false;
        }
        value == BaseAppearanceValue::kBase
    }
}
impl<'a> InputTypeView<'a> for CheckboxInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.base.GetElement()
    }
    fn HasActivationBehavior(&self) -> bool {
        true
    }
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        self.base.HandleKeydownEvent(event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        self.base.HandleKeypressEvent(event);
    }
    // Source: checkbox_input_type.cc:63-71. Spatial navigation is off, so
    // Enter does not click.
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        if event.Key() == " " {
            super::input_type_view::DispatchSimulatedClickIfActive(self.GetElement(), event);
        }
    }
    // Source: checkbox_input_type.cc:73-97 (WillDispatchClick).
    fn LegacyPreActivationBehavior(&self) -> Option<ClickHandlingState> {
        let element = self.GetElement();
        let state = ClickHandlingState {
            checked: element.Checked(),
            indeterminate: element.indeterminate(),
            checked_radio_button: None,
        };
        element.SetChecked(!state.checked, TextFieldEventBehavior::kDispatchChangeEvent);
        element.setIndeterminate(false);
        self.base.is_in_click_handler_.set(true);
        Some(state)
    }
    // Source: checkbox_input_type.cc:99-125 (DidDispatchClick). No Event
    // borrow crosses the effects.
    fn RunInputActivationBehavior(&self, event: &DefaultEvent<'_>, state: &ClickHandlingState) {
        let element = self.GetElement();
        if event.DefaultPrevented() || event.DefaultHandled() {
            element.setIndeterminate(state.indeterminate);
            element.SetChecked(state.checked, TextFieldEventBehavior::kDispatchNoEvent);
        } else {
            if event.Trusted() {
                element.SetUserHasEditedTheField();
            }
            element.DispatchInputAndChangeEventIfNeeded();
        }
        self.base.is_in_click_handler_.set(false);
        // The work we did in WillDispatchClick() was default handling.
        event.SetDefaultHandled();
    }
}
// Source: checkbox_input_type.cc:51-53 and radio_input_type.cc:61-63. This
// narrow output carries only the source appearance choice to Style's owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckableAppearance {
    kCheckbox,
    kRadio,
}
impl<'a> Deref for CheckboxInputType<'a> {
    type Target = BaseCheckableInputType<'a>;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}
