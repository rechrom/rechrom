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
// Arrow navigation uses the DOM traversal cursor via radio_navigation.
// Checked state and rollback use the current RadioButtonGroupScope.

use super::base_checkable_input_type::BaseCheckableInputType;
use super::checkbox_input_type::CheckableAppearance;
use super::html_input_element::HTMLInputElement;
use super::input_type::{BaseAppearanceValue, Type};
use super::input_type_view::InputTypeView;
use crate::default_actions_unit::{DefaultEvent, ReadNode};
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
    // Source: radio_input_type.cc:340-365.
    pub fn CheckedRadioButtonForGroup(&self) -> Option<u64> {
        Self::CheckedButtonFor(self.GetElement())
    }
    pub(crate) fn CheckedButtonFor(element: &HTMLInputElement<'_>) -> Option<u64> {
        ReadNode(&element.Context().document, element.NodeId(), |document, node, index| {
            if document.ControlChecked(index) {
                return Some(element.NodeId());
            }
            let name = node.FindAttribute("name")?.value.as_str();
            if name.is_empty() {
                return None;
            }
            if let Some(scope) = document.RadioGroupScopeFor(index) {
                return document.RadioCheckedButtonForGroup(scope, name);
            }
            // Detached inputs have no group scope. Walk only their own tree.
            let mut root = index;
            while let Some(parent) = document.Node(root).Parent() {
                root = parent;
            }
            let mut next = document.InclusiveFirstRadioTraversalInput(root);
            while let Some(id) = next {
                let other = document.FindNodeById(id)?;
                if document.InputType(other) == Some(dom::DOMInputType::kRadio)
                    && document.Node(other).FindAttribute("name").is_some_and(|a| a.value == name)
                    && document.FormOwner(other).is_none()
                    && document.ControlChecked(other)
                {
                    return Some(id);
                }
                next = document.NextRadioTraversalInput(other, None, Some(root), true);
            }
            None
        }).flatten()
    }
    // radio_input_type.cc:294-302. Compare the live type, form and name
    // after listeners. The old group's membership can already have changed.
    pub(crate) fn IsInSameGroup(element: &HTMLInputElement<'_>, previous: u64) -> bool {
        ReadNode(&element.Context().document, element.NodeId(), |document, _, index| {
            let Some(other) = document.FindNodeById(previous) else { return false };
            let name = |i| document.Node(i).FindAttribute("name").map_or("", |a| a.value.as_str());
            document.InputType(other) == Some(dom::DOMInputType::kRadio)
                && document.FormOwner(other) == document.FormOwner(index)
                && name(other) == name(index)
        }).unwrap_or(false)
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
    // Source: radio_input_type.cc:100-102.
    fn HandleClickEvent(&self, event: &DefaultEvent<'_>) {
        event.SetDefaultHandled();
    }
    // Source: radio_input_type.cc:117-173.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        self.base.HandleKeyboardActivation(event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        self.base.HandleKeyboardActivation(event);
    }
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        self.base.HandleKeyboardActivation(event);
    }
}
impl<'a> Deref for RadioInputType<'a> {
    type Target = BaseCheckableInputType<'a>;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}
