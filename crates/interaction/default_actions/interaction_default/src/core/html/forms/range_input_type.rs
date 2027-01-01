/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2011 Apple Inc. All rights reserved.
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
// Source: third_party/blink/renderer/core/html/forms/range_input_type.h:1-107
// Source: third_party/blink/renderer/core/html/forms/range_input_type.cc:149-272

use range_input::{RangeInput, RangeKeyResult};

/// RangeInputType as the input's InputTypeView for one dispatch: keyboard
/// stepping (cc:199-272) over the live element. The pointer / shadow half
/// (thumb drag, tick marks) is not connected yet.
pub struct RangeInputTypeView<'a> {
    element: super::html_input_element::HTMLInputElement<'a>,
}
impl<'a> RangeInputTypeView<'a> {
    pub fn new(element: super::html_input_element::HTMLInputElement<'a>) -> Self {
        Self { element }
    }
    // HTMLInputElement::SetValueAsDecimal -> SetValue(kDispatchInputAndChange):
    // the DOM owner stores the value, then input and change are scoped events.
    fn SetValue(&self, value: String) {
        let context = self.element.Context();
        (context.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlValue,
            target_node_id: self.element.NodeId(),
            value,
            ..Default::default()
        });
        context.DispatchInputEvent(self.element.NodeId());
        context.DispatchChangeEvent(self.element.NodeId());
    }
    // AXObjectCache::HandleValueChanged through the frame's OutputUnit.
    fn NotifyAccessibilityValueChanged(&self) {
        let context = self.element.Context();
        if context.HasExistingAXObjectCache() {
            context.EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
                document: context.DocumentIdentity(),
                notification:
                    crate::default_actions_unit::select_control::SelectAccessibilityNotification::ControlValueChanged {
                        control: self.element.NodeId(),
                    },
            });
        }
    }
}
impl<'a> super::input_type_view::InputTypeView<'a> for RangeInputTypeView<'a> {
    fn GetElement(&self) -> &super::html_input_element::HTMLInputElement<'a> {
        &self.element
    }
    // Source: cc:199-272.
    fn HandleKeydownEvent(&self, event: &crate::default_actions_unit::DefaultEvent<'_>) {
        let context = self.element.Context();
        let Some(engine) = context.RangeInputEngine() else {
            return;
        };
        let key = event.Key();
        let result = crate::default_actions_unit::ReadNode(
            &context.document,
            self.element.NodeId(),
            |document, _, index| {
                engine.HandleKey(&RangeInput {
                    document,
                    index,
                    key: &key,
                    numbers: &context.default_action_state.numbers,
                })
            },
        );
        match result {
            None | Some(RangeKeyResult::Ignored) => return,
            Some(RangeKeyResult::Handled) => {}
            Some(RangeKeyResult::SetValue(value)) => {
                let _scope = context.host.BeginEventQueueScope();
                self.SetValue(value);
                self.NotifyAccessibilityValueChanged();
            }
        }
        event.SetDefaultHandled();
    }
}
