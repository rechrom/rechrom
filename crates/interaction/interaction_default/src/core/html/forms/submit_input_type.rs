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
// Source: third_party/blink/renderer/core/html/forms/submit_input_type.h:1-61
// Source: third_party/blink/renderer/core/html/forms/submit_input_type.cc:1-93
use super::base_button_input_type::{BaseButtonInputType, ButtonStyleAdjustment};
use super::html_input_element::HTMLInputElement;
use super::input_type::Type;
use crate::default_actions_unit::DefaultEvent;
use std::ops::Deref;
use std::rc::Rc;
// Source: submit_input_type.h:38-56.
pub struct SubmitInputType<'a> {
    pub base: BaseButtonInputType<'a>,
}
impl<'a> SubmitInputType<'a> {
    // Source: submit_input_type.cc:48-51.
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        // TODO: cc:50 UseCounter.
        Self {
            base: BaseButtonInputType::new(Type::kSubmit, element),
        }
    }
    pub fn AllowFrom(input_type: Type) -> bool {
        input_type == Type::kSubmit
    }
    // Source submit_input_type.cc:55-58. Base InputType append precedes this.
    pub fn AppendActivatedValue(
        activated: bool,
        name: Rc<[u16]>,
        value: Rc<[u16]>,
        data: &mut interaction_event_dispatch::core::fileapi::form_data::FormData,
    ) {
        if activated {
            data.AppendFromElement(&name, &value);
        }
    }
    // Source: submit_input_type.cc:61-79.
    pub fn SupportsRequired(&self) -> bool {
        false
    }
    pub fn HandleDOMActivateEvent(&self, event: &DefaultEvent<'_>) {
        let element = self.base.GetElement();
        if element.IsDisabledFormControl() {
            return;
        }
        let Some(form) = element.Form() else {
            return;
        };
        // Event handlers can run.
        // HTMLFormElement::PrepareForSubmission(&event, &GetElement()).
        crate::default_actions_unit::input_types::SubmitForm(
            element.Context(),
            form,
            Some(element.NodeId()),
            true,
        );
        event.SetDefaultHandled();
    }
    pub fn CanBeSuccessfulSubmitButton(&self) -> bool {
        true
    }
    pub fn AdjustStyle(&self, style: &mut dyn ButtonStyleAdjustment) {
        style.SetShouldIgnoreOverflowPropertyForInlineBlockBaseline();
        style.SetInlineBlockBaselineEdgeContentBox();
        style.BaseInputAdjustStyle();
    }
}
super::base_button_input_type::button_input_type_view!(SubmitInputType);
impl<'a> Deref for SubmitInputType<'a> {
    type Target = BaseButtonInputType<'a>;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}
