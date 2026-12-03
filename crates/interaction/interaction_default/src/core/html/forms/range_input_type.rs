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

use super::input_type::EventQueueScope;
use super::step_range::{AnyStepHandling, StepDescription, StepRange, StepValueShouldBe};
use crate::core::html::parser::html_parser_idioms::NumberTypeParser;
use crate::platform::wtf::decimal::Decimal;

#[derive(Clone, Copy)]
pub struct RangeWritingDirection {
    // Source cc:235-239 PhysicalToLogical mapping, supplied by canonical style.
    pub inline_end: &'static str,
    pub line_over: &'static str,
    pub inline_start: &'static str,
    pub line_under: &'static str,
    pub horizontal: bool,
    pub slider_vertical_appearance: bool,
}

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
    fn Numbers(&self) -> &NumberTypeParser {
        &self.element.Context().default_action_state.numbers
    }
    // Source: input_type.cc:1274-1282.
    fn FindStepBase(&self, default_base: Decimal) -> Decimal {
        super::input_type::FindStepBase(
            &self.element.FastGetAttribute("min"),
            &self.element.FastGetAttribute("value"),
            default_base,
            self.Numbers(),
        )
    }
    // Source: cc:149-174.
    pub fn CreateStepRange(&self, handling: AnyStepHandling) -> StepRange {
        let numbers = self.Numbers();
        let description = StepDescription::new(1, 0, 1, StepValueShouldBe::kStepValueShouldBeReal);
        let base = self.FindStepBase(Decimal::FromInt(0));
        let minimum = numbers.ParseToDecimalForNumberType(
            &self.element.FastGetAttribute("min"),
            Decimal::FromInt(0),
        );
        let proposed = numbers.ParseToDecimalForNumberType(
            &self.element.FastGetAttribute("max"),
            Decimal::FromInt(100),
        );
        let maximum = if proposed >= minimum {
            proposed
        } else {
            minimum
        };
        let step = StepRange::ParseStep(
            handling,
            description,
            &self.element.FastGetAttribute("step"),
            numbers,
        );
        StepRange::new(base, minimum, maximum, true, true, false, step, description)
    }
    // HTMLInputElement::SetValueAsDecimal -> SetValue(kDispatchInputAndChange):
    // the DOM owner stores the value, then input and change are scoped events.
    fn SetValueAsDecimal(&self, value: Decimal) {
        let context = self.element.Context();
        (context.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlValue,
            target_node_id: self.element.NodeId(),
            value: self.Numbers().SerializeForNumberType(value),
            ..Default::default()
        });
        context.DispatchInputEvent(self.element.NodeId());
        context.DispatchChangeEvent(self.element.NodeId());
    }
    // cc:235-239: PhysicalToLogical over the element's computed writing
    // direction, and its effective appearance.
    fn WritingDirection(&self) -> Option<RangeWritingDirection> {
        crate::default_actions_unit::ReadNode(
            &self.element.Context().document,
            self.element.NodeId(),
            |document, _, index| {
                let style = document.ResolvedStyleFor(index)?.ComputedStyle()?;
                let direction = style.GetWritingDirection();
                let mapper = foundation::PhysicalToLogical::new(
                    direction,
                    "ArrowUp",
                    "ArrowRight",
                    "ArrowDown",
                    "ArrowLeft",
                );
                Some(RangeWritingDirection {
                    inline_end: mapper.InlineEnd(),
                    line_over: mapper.LineOver(),
                    inline_start: mapper.InlineStart(),
                    line_under: mapper.LineUnder(),
                    horizontal: direction.IsHorizontal(),
                    slider_vertical_appearance: style.EffectiveAppearance()
                        == foundation::AppearanceValue::kSliderVertical,
                })
            },
        )
        .flatten()
    }
    fn BeginEventQueueScope(&self) -> Box<dyn EventQueueScope + '_> {
        self.element.Context().host.BeginEventQueueScope()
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
    // Source: cc:199-272.
    fn HandleKeydown(&self, key: &str) -> bool {
        if self.element.IsDisabledFormControl() {
            return false;
        }
        let current = self
            .Numbers()
            .ParseToDecimalForNumberType(&self.element.Value(), Decimal::Nan());
        debug_assert!(current.IsFinite());
        let range = self.CreateStepRange(AnyStepHandling::kRejectAny);
        let step = if self
            .element
            .FastGetAttribute("step")
            .eq_ignore_ascii_case("any")
        {
            (range.Maximum() - range.Minimum()) / Decimal::FromInt(100)
        } else {
            range.Step()
        };
        let candidate = (range.Maximum() - range.Minimum()) / Decimal::FromInt(10);
        let big_step = if candidate < step { step } else { candidate };
        let mut direction = self.WritingDirection().unwrap_or(RangeWritingDirection {
            inline_end: "ArrowRight",
            line_over: "ArrowUp",
            inline_start: "ArrowLeft",
            line_under: "ArrowDown",
            horizontal: true,
            slider_vertical_appearance: false,
        });
        if foundation::RuntimeEnabledFeatures::NonStandardAppearanceValueSliderVerticalEnabled()
            && direction.horizontal
            && direction.slider_vertical_appearance
        {
            direction = RangeWritingDirection {
                inline_end: "ArrowUp",
                line_over: "ArrowRight",
                inline_start: "ArrowDown",
                line_under: "ArrowLeft",
                horizontal: false,
                slider_vertical_appearance: true,
            };
        }
        let new_value = if key == direction.inline_end || key == direction.line_over {
            current + step
        } else if key == direction.inline_start || key == direction.line_under {
            current - step
        } else {
            match key {
                "PageUp" => current + big_step,
                "PageDown" => current - big_step,
                "Home" => range.Minimum(),
                "End" => range.Maximum(),
                _ => return false,
            }
        };
        let new_value = range.ClampValue(new_value);
        if new_value != current {
            let _scope = self.BeginEventQueueScope();
            self.SetValueAsDecimal(new_value);
            self.NotifyAccessibilityValueChanged();
        }
        true
    }
}
impl<'a> super::input_type_view::InputTypeView<'a> for RangeInputTypeView<'a> {
    fn GetElement(&self) -> &super::html_input_element::HTMLInputElement<'a> {
        &self.element
    }
    // Source: cc:199-272.
    fn HandleKeydownEvent(&self, event: &crate::default_actions_unit::DefaultEvent<'_>) {
        if self.HandleKeydown(&event.Key()) {
            event.SetDefaultHandled();
        }
    }
}
