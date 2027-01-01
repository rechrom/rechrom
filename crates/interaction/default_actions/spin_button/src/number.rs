// Copyright (C) 2010 Google Inc. All rights reserved.
// Copyright (C) 2011 Apple Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/number_input_type.cc:59-61,125-129,179-188,227-232
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:338-385,816-855
// Source: third_party/blink/renderer/core/html/forms/input_type.cc:487-489,1038-1141,1178-1272,1274-1282,1306-1336

use super::SpinButtonInput;
use foundation::number_conversion::decimal::Decimal;
use input_values::step::{AnyStepHandling, StepDescription, StepRange, StepValueShouldBe};

impl SpinButtonInput<'_> {
    // NumberInputType::CreateStepRange. Borrow all attributes together and
    // release the document before entering a control or event callback.
    fn NumberStepRange(&self, node: u64) -> Option<(StepRange, bool)> {
        self.Read(node, |document, i| {
            let element = document.Node(i);
            let attr = |name: &str| element.FindAttribute(name).map_or("", |a| a.value.as_str());
            let parse = |name: &str| {
                self.numbers
                    .ParseToDecimalForNumberType(attr(name), Decimal::Nan())
            };
            let min = parse("min");
            let max = parse("max");
            let base = if min.IsFinite() {
                min
            } else {
                self.numbers
                    .ParseToDecimalForNumberType(attr("value"), Decimal::FromInt(0))
            };
            let limit = self.numbers.FromDouble(f64::MAX);
            let description =
                StepDescription::new(1, 0, 1, StepValueShouldBe::kStepValueShouldBeReal);
            let step = attr("step");
            let range = StepRange::new(
                base,
                if min.IsFinite() { min } else { -limit },
                if max.IsFinite() { max } else { limit },
                min.IsFinite(),
                max.IsFinite(),
                false,
                StepRange::ParseStep(
                    AnyStepHandling::kAnyIsDefaultStep,
                    description,
                    step,
                    self.numbers,
                ),
                description,
            );
            (range, step.eq_ignore_ascii_case("any"))
        })
    }

    // Source: input_type.cc:1178-1272 (StepUpFromLayoutObject), shared by
    // the keyboard (HandleKeydownEventForSpinButton), the inner spin
    // button's wheel forwarding and its mouse steps (SpinButtonStepUp /
    // SpinButtonStepDown).
    pub fn Step(&self, node: u64, n: i32) {
        debug_assert!(n != 0);
        if n == 0 {
            return;
        }
        let Some((step_range, any)) = self.NumberStepRange(node) else {
            return;
        };
        if !step_range.HasStep() {
            return;
        }
        let _scope = self.owner.BeginEventQueueScope();
        let step = step_range.Step();
        let zero = Decimal::FromInt(0);
        let sign = if step > zero {
            n
        } else if step < zero {
            -n
        } else {
            0
        };
        let Some(mut current) = self.Read(node, |d, i| {
            self.numbers
                .ParseToDecimalForNumberType(&d.ControlValue(i), Decimal::Nan())
        }) else {
            return;
        };
        let initialized = !current.IsFinite();
        if initialized {
            // InputType::DefaultValueForStepUp (input_type.cc:487-489).
            current = zero;
            let next_diff = step * Decimal::FromInt(n);
            if current < step_range.Minimum() - next_diff {
                current = step_range.Minimum() - next_diff;
            }
            if current > step_range.Maximum() - next_diff {
                current = step_range.Maximum() - next_diff;
            }
            self.owner
                .SetNumberValue(node, self.numbers.SerializeForNumberType(current), false);
        }
        if (sign > 0 && current < step_range.Minimum())
            || (sign < 0 && current > step_range.Maximum())
        {
            let limit = if sign > 0 {
                step_range.Minimum()
            } else {
                step_range.Maximum()
            };
            self.owner
                .SetNumberValue(node, self.numbers.SerializeForNumberType(limit), true);
            return;
        }
        if (sign > 0 && current >= step_range.Maximum())
            || (sign < 0 && current <= step_range.Minimum())
        {
            return;
        }
        // ApplyStep uses the live constraints after the initial value write.
        let (range, any) = if initialized {
            let Some(updated) = self.NumberStepRange(node) else {
                return;
            };
            updated
        } else {
            (step_range, any)
        };
        if !range.HasStep() {
            return;
        }
        let _apply_scope = self.owner.BeginEventQueueScope();
        let Some(next) = range.ApplyStep(current, false, f64::from(n), any, self.numbers) else {
            return;
        };
        if !self.owner.BeforeInputInsertText(&next.ToString()) {
            return;
        }
        self.owner
            .SetNumberValue(node, self.numbers.SerializeForNumberType(next), true);
        self.owner.NotifyValueChanged(node);
    }
}
