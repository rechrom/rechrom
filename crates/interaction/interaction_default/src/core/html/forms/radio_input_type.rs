/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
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
 * Copyright (C) 2005, 2011 Apple Inc. All rights reserved.
 * Copyright (C) 2010 Google Inc. All rights reserved.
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
// Source: third_party/blink/renderer/core/html/forms/radio_input_type.h:1-84
// Source: third_party/blink/renderer/core/html/forms/radio_input_type.cc:1-387
// The radio button group is the DOM owner's RadioButtonGroupScope
// (`dom::persistent_document::radio_button_group_scope`), in tree order; the
// group membership, form owner and tree-scope tests of
// NextRadioButtonInGroup (cc:321-338) are that scope's.

use super::base_checkable_input_type::BaseCheckableInputType;
use super::checkbox_input_type::CheckableAppearance;
use super::html_input_element::HTMLInputElement;
use super::input_type::{BaseAppearanceValue, CheckableLocale, TextFieldEventBehavior, Type};
use super::input_type_view::{ClickHandlingState, InputTypeView};
use crate::default_actions_unit::DefaultEvent;
use std::ops::Deref;

// Source: radio_input_type.h:39-73.
pub struct RadioInputType<'a> {
    pub base: BaseCheckableInputType<'a>,
}
impl<'a> RadioInputType<'a> {
    // Source: radio_input_type.h:46-47.
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            base: BaseCheckableInputType::new(Type::kRadio, element),
        }
    }
    // Source: radio_input_type.cc:57-59.
    pub fn CountUsage(&self) { /* TODO: radio_input_type.cc:58 UseCounter. */
    }
    // Source: radio_input_type.cc:61-63.
    pub fn AutoAppearance(&self) -> CheckableAppearance {
        CheckableAppearance::kRadio
    }
    // Source: radio_input_type.cc:65-94 (the group's required/checked facts).
    pub fn ValueMissingWithGroup(required: bool, checked: bool) -> bool {
        required && !checked
    }
    // Source: radio_input_type.cc:96-98; input_type.cc:745-747.
    pub fn ValueMissingText(&self, locale: &dyn CheckableLocale) -> String {
        locale.ValueMissingRadio()
    }
    // Source: radio_input_type.cc:104-115.
    fn FindNextFocusableRadioButtonInGroup(&self, current: u64, forward: bool) -> Option<u64> {
        let mut next = self.NextRadioButtonInGroup(current, forward);
        while let Some(input) = next {
            if HTMLInputElement::new(self.GetElement().Context().clone(), input).IsFocusable() {
                return Some(input);
            }
            next = self.NextRadioButtonInGroup(input, forward);
        }
        None
    }
    // Source: radio_input_type.cc:321-338. The DOM group is the radios with
    // this element's name, form owner and tree scope, in tree order.
    fn NextRadioButtonInGroup(&self, current: u64, forward: bool) -> Option<u64> {
        let group = self.GetElement().RadioButtonGroup();
        let index = group.iter().position(|&id| id == current)?;
        if forward {
            group.get(index + 1).copied()
        } else {
            index.checked_sub(1).and_then(|index| group.get(index).copied())
        }
    }
    // Source: radio_input_type.cc:340-365.
    pub fn CheckedRadioButtonForGroup(&self) -> Option<u64> {
        let element = self.GetElement();
        if element.Checked() {
            return Some(element.NodeId());
        }
        element
            .RadioButtonGroup()
            .into_iter()
            .find(|&id| HTMLInputElement::new(element.Context().clone(), id).Checked())
    }
    // IsSameRadioGroup (radio_input_type.cc:298-302): the same DOM group.
    fn IsInSameGroup(&self, other: u64) -> bool {
        self.GetElement().RadioButtonGroup().contains(&other)
    }
    // Source: radio_input_type.cc:245-249.
    pub fn ShouldSendChangeEventAfterCheckedChanged(&self) -> bool {
        self.GetElement().Checked()
    }
    // Source: radio_input_type.cc:317-319.
    pub fn ShouldAppearIndeterminate(&self) -> bool {
        self.CheckedRadioButtonForGroup().is_none()
    }
    // Source: radio_input_type.cc:379-385.
    pub fn SupportsBaseAppearance(&self, value: BaseAppearanceValue, enabled: bool) -> bool {
        if !enabled {
            return false;
        }
        value == BaseAppearanceValue::kBase
    }
}
impl<'a> InputTypeView<'a> for RadioInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.base.GetElement()
    }
    fn HasActivationBehavior(&self) -> bool {
        true
    }
    // Source: radio_input_type.cc:100-102.
    fn HandleClickEvent(&self, event: &DefaultEvent<'_>) {
        event.SetDefaultHandled();
    }
    // Source: radio_input_type.cc:117-173.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        // TODO(tkent): We should return more earlier.
        if !self.GetElement().GetLayoutObject() {
            return;
        }
        self.base.HandleKeydownEvent(event);
        if event.DefaultHandled() {
            return;
        }
        let key = event.Key();
        if !matches!(key.as_str(), "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight") {
            return;
        }
        let modifiers = event.Modifiers();
        // Spatial navigation is off (cc:139-143).
        if modifiers.control || modifiers.meta || modifiers.alt {
            return;
        }
        // Left and up mean "previous radio button"; right and down mean "next
        // radio button", reversed for a right-to-left element (cc:145-153).
        let mut forward = if self.ComputedTextDirectionIsRtl() {
            key == "ArrowDown" || key == "ArrowLeft"
        } else {
            key == "ArrowDown" || key == "ArrowRight"
        };
        let current = self.GetElement().NodeId();
        // Force focus cycling: wrap to the group's other end (cc:155-164).
        let mut input = self.FindNextFocusableRadioButtonInGroup(current, forward);
        if input.is_none() {
            forward = !forward;
            let mut next = self.FindNextFocusableRadioButtonInGroup(current, forward);
            while let Some(candidate) = next {
                next = self.FindNextFocusableRadioButtonInGroup(candidate, forward);
                input = Some(candidate);
            }
        }
        if let Some(input) = input {
            let input = HTMLInputElement::new(self.GetElement().Context().clone(), input);
            // cc:166-170: focus restoring selection, then a simulated click
            // whose underlying event is this keydown.
            input.FocusRestoringSelection();
            input.DispatchSimulatedClick(Some(event.Native()));
            event.SetDefaultHandled();
        }
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        self.base.HandleKeypressEvent(event);
    }
    // Source: radio_input_type.cc:175-193. Spatial navigation is off, so
    // Enter does not click.
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        if event.Key() != " " {
            return;
        }
        // If an unselected radio is tabbed into (because the entire group has
        // nothing checked, or because of some explicit .focus() call), then
        // allow space to check it.
        if self.GetElement().Checked() {
            // If we are going to honor keyboard click events and dispatch a
            // simulated click, activation should be cleared.
            self.GetElement().SetActive(false);
            return;
        }
        super::input_type_view::DispatchSimulatedClickIfActive(self.GetElement(), event);
    }
    // Source: radio_input_type.cc:251-276 (WillDispatchClick).
    fn LegacyPreActivationBehavior(&self) -> Option<ClickHandlingState> {
        // An event handler can use preventDefault or "return false" to reverse
        // the selection we do here. The ClickHandlingState object contains
        // what we need to undo what we did here in DidDispatchClick.
        let state = ClickHandlingState {
            checked: self.GetElement().Checked(),
            checked_radio_button: self.CheckedRadioButtonForGroup(),
            indeterminate: false,
        };
        self.GetElement()
            .SetChecked(true, TextFieldEventBehavior::kDispatchChangeEvent);
        self.base.is_in_click_handler_.set(true);
        Some(state)
    }
    // Source: radio_input_type.cc:278-315 (DidDispatchClick).
    fn RunInputActivationBehavior(&self, event: &DefaultEvent<'_>, state: &ClickHandlingState) {
        let element = self.GetElement();
        if event.DefaultPrevented() || event.DefaultHandled() {
            // Restore the original selected radio button if possible. Make
            // sure it is still a radio button and only do the restoration if
            // it still belongs to our group.
            if let Some(checked) = state.checked_radio_button {
                if self.IsInSameGroup(checked) {
                    HTMLInputElement::new(element.Context().clone(), checked)
                        .SetChecked(true, TextFieldEventBehavior::kDispatchNoEvent);
                }
            } else {
                element.SetChecked(false, TextFieldEventBehavior::kDispatchNoEvent);
            }
        } else if state.checked != element.Checked() {
            if foundation::RuntimeEnabledFeatures::CSSUserValidAndUserInvalidForRadioEnabled()
                && event.Trusted()
            {
                element.SetUserHasEditedTheField();
            }
            element.DispatchInputAndChangeEventIfNeeded();
        }
        self.base.is_in_click_handler_.set(false);
        // The work we did in WillDispatchClick() was default handling.
        event.SetDefaultHandled();
    }
}
impl<'a> Deref for RadioInputType<'a> {
    type Target = BaseCheckableInputType<'a>;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}
