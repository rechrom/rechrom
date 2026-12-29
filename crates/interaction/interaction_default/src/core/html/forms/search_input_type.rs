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

// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/search_input_type.cc:83-97,120-123

use super::html_input_element::HTMLInputElement;
use super::input_type::Type;
use super::input_type_view::InputTypeView;
use super::text_field_input_type::TextFieldInputTypeView;
use crate::default_actions_unit::DefaultEvent;
use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};

pub struct SearchInputType<'a> {
    text_field: TextFieldInputTypeView<'a>,
}

impl<'a> SearchInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            text_field: TextFieldInputTypeView::new(Type::kSearch, element),
        }
    }

    // search_input_type.cc:120-123. Explicit user searches only. The
    // incremental attribute's delayed search timer is not connected yet.
    pub fn DispatchSearchEvent(element: &HTMLInputElement<'_>) {
        let context = element.Context();
        let search = Event::CreateBubble("search", context.clock.as_ref());
        context.DispatchEvent(element.NodeId(), EventRef::new(search));
    }
}

impl<'a> InputTypeView<'a> for SearchInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.text_field.GetElement()
    }

    fn ShouldSubmitImplicitly(&self, event: &DefaultEvent<'_>) -> bool {
        self.text_field.ShouldSubmitImplicitly(event)
    }

    // search_input_type.cc:83-97. Escape clears a nonempty editable
    // search field and fires search synchronously, unlike Enter.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        let element = self.GetElement();
        if !element.IsDisabledOrReadOnly() && event.Key() == "Escape" && !element.Value().is_empty() {
            element.SetValueForUser(&[]);
            element.OnSearch();
            event.SetDefaultHandled();
            return;
        }
        self.text_field.HandleKeydownEvent(event);
    }
}
