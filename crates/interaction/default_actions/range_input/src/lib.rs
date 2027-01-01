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

#![allow(non_snake_case)]
use foundation::number_conversion::decimal::Decimal;
use input_values::{
    number::NumberTypeParser,
    step::{AnyStepHandling, StepDescription, StepRange, StepValueShouldBe},
};

/// One synchronous read. The frame releases the Document before applying
/// a value or dispatching events.
pub struct RangeInput<'a> {
    pub document: &'a dom::Document,
    pub index: usize,
    pub numbers: &'a NumberTypeParser,
    pub key: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RangeKeyResult {
    Ignored,
    /// A recognized key at a bound still consumes the default action.
    Handled,
    SetValue(String),
}

// Kept: RangeInputType::HandleKeydownEvent, range_input_type.cc:199-272.
// This control has its own step=any and PageUp/PageDown rules.
pub trait IRangeInputEngine {
    fn HandleKey(&self, input: &RangeInput<'_>) -> RangeKeyResult;
}

pub struct RangeInputEngine;

#[derive(Clone, Copy)]
struct RangeWritingDirection {
    // Source cc:235-239 PhysicalToLogical mapping, supplied by canonical style.
    inline_end: &'static str,
    line_over: &'static str,
    inline_start: &'static str,
    line_under: &'static str,
    horizontal: bool,
    slider_vertical_appearance: bool,
}

impl RangeInput<'_> {
    // cc:235-239: PhysicalToLogical over the element's computed writing
    // direction, and its effective appearance.
    fn WritingDirection(&self) -> Option<RangeWritingDirection> {
        let style = self
            .document
            .ResolvedStyleFor(self.index)?
            .ComputedStyle()?;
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
    }

    // RangeInputType::CreateStepRange, range_input_type.cc:149-174.
    fn StepRange(&self) -> (StepRange, &str) {
        let element = self.document.Node(self.index);
        let attr = |name: &str| element.FindAttribute(name).map_or("", |a| a.value.as_str());
        let min = self
            .numbers
            .ParseToDecimalForNumberType(attr("min"), Decimal::Nan());
        let zero = Decimal::FromInt(0);
        let base = if min.IsFinite() {
            min
        } else {
            self.numbers
                .ParseToDecimalForNumberType(attr("value"), zero)
        };
        let minimum = if min.IsFinite() { min } else { zero };
        let proposed = self
            .numbers
            .ParseToDecimalForNumberType(attr("max"), Decimal::FromInt(100));
        let maximum = if proposed >= minimum {
            proposed
        } else {
            minimum
        };
        let description = StepDescription::new(1, 0, 1, StepValueShouldBe::kStepValueShouldBeReal);
        let step = attr("step");
        let parsed =
            StepRange::ParseStep(AnyStepHandling::kRejectAny, description, step, self.numbers);
        (
            StepRange::new(
                base,
                minimum,
                maximum,
                true,
                true,
                false,
                parsed,
                description,
            ),
            step,
        )
    }
}
impl IRangeInputEngine for RangeInputEngine {
    fn HandleKey(&self, input: &RangeInput<'_>) -> RangeKeyResult {
        let key = input.key;
        if input.document.IsDisabledFormControl(input.index) {
            return RangeKeyResult::Ignored;
        }
        let current = input
            .numbers
            .ParseToDecimalForNumberType(&input.document.ControlValue(input.index), Decimal::Nan());
        debug_assert!(current.IsFinite());
        let (range, step) = input.StepRange();
        let step = if step.eq_ignore_ascii_case("any") {
            (range.Maximum() - range.Minimum()) / Decimal::FromInt(100)
        } else {
            range.Step()
        };
        let candidate = (range.Maximum() - range.Minimum()) / Decimal::FromInt(10);
        let big_step = if candidate < step { step } else { candidate };
        let mut direction = input.WritingDirection().unwrap_or(RangeWritingDirection {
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
                _ => return RangeKeyResult::Ignored,
            }
        };
        let new_value = range.ClampValue(new_value);
        if new_value == current {
            RangeKeyResult::Handled
        } else {
            RangeKeyResult::SetValue(input.numbers.SerializeForNumberType(new_value))
        }
    }
}
