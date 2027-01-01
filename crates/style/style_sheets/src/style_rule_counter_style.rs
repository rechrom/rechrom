// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: core/css/style_rule_counter_style.cc:24-123 and counter_style.cc:751-841.
#![allow(non_snake_case)]

use foundation::AtomicString;
use layout_style::style::counter_style::{CounterStyle, CounterStyleSystem as System};
use style_parser::css_property_value_set::PropertySetRef;
use style_parser::css_value::{CSSValue, CSSValuePayload as Payload};
use style_values::{CSSPropertyID, CSSValueID};

pub struct StyleRuleCounterStyle {
    pub name: AtomicString,
    pub properties: PropertySetRef,
}

fn Symbol(value: &CSSValue) -> String {
    match value.Payload() {
        Payload::kStringClass(text) => text.0.Utf8(),
        Payload::kCustomIdentClass(ident) => ident.name.Utf8(),
        _ => unreachable!("counter symbol grammar"),
    }
}

fn Integer(value: &CSSValue) -> i32 {
    let Payload::kNumericLiteralClass(number) = value.Payload() else {
        unreachable!()
    };
    number.GetValueIfKnown().unwrap() as i32
}

impl StyleRuleCounterStyle {
    // Only the active RuleSet creates a representation. In particular a rule
    // in an inactive @media block cannot shadow a definition in the same layer.
    pub fn CreateCounterStyle(&self) -> Option<CounterStyle> {
        use CSSPropertyID::*;
        let descriptor = |id: CSSPropertyID| {
            self.properties
                .GetPropertyCSSValue(id)
                .map(CSSValue::Payload)
        };
        let mut symbols = Vec::new();
        let system = match descriptor(kSystem) {
            None => System::Symbolic,
            Some(Payload::kIdentifierClass(id)) => match id.0 {
                CSSValueID::kCyclic => System::Cyclic,
                CSSValueID::kSymbolic => System::Symbolic,
                CSSValueID::kAlphabetic => System::Alphabetic,
                CSSValueID::kNumeric => System::Numeric,
                CSSValueID::kAdditive => {
                    let Payload::kValueListClass(list) = descriptor(kAdditiveSymbols)? else {
                        return None;
                    };
                    let mut weights = Vec::with_capacity(list.values.len());
                    for item in &list.values {
                        let Payload::kValuePairClass(pair) = item.Payload() else {
                            return None;
                        };
                        weights.push(Integer(&pair.first) as u32);
                        symbols.push(Symbol(&pair.second));
                    }
                    System::Additive(weights)
                }
                _ => return None,
            },
            Some(Payload::kValuePairClass(pair)) if matches!(pair.first.Payload(), Payload::kIdentifierClass(id) if id.0 == CSSValueID::kFixed) => {
                System::Fixed(Integer(&pair.second))
            }
            // An unresolved extends rule needs the counter style reference graph.
            _ => return None,
        };
        if !matches!(system, System::Additive(_)) {
            let Payload::kValueListClass(list) = descriptor(kSymbols)? else {
                return None;
            };
            symbols.extend(list.values.iter().map(|value| Symbol(value)));
        }
        let mut style = CounterStyle::Create(system, symbols)?;
        if let Some(value) = self.properties.GetPropertyCSSValue(kPrefix) {
            style.prefix = Symbol(value);
        }
        if let Some(value) = self.properties.GetPropertyCSSValue(kSuffix) {
            style.suffix = Symbol(value).into();
        }
        if let Some(value) = self.properties.GetPropertyCSSValue(kNegative) {
            style.negative = Some(match value.Payload() {
                Payload::kValuePairClass(pair) => (Symbol(&pair.first), Symbol(&pair.second)),
                _ => (Symbol(value), String::new()),
            });
        }
        if let Some(Payload::kValuePairClass(pair)) = descriptor(kPad) {
            style.pad = Some((Integer(&pair.first) as usize, Symbol(&pair.second)));
        }
        if let Some(Payload::kValueListClass(list)) = descriptor(kRange) {
            let bound = |value: &CSSValue, infinite| {
                if value.IsIdentifierValue() {
                    infinite
                } else {
                    Integer(value)
                }
            };
            for item in &list.values {
                let Payload::kValuePairClass(pair) = item.Payload() else {
                    return None;
                };
                style
                    .ranges
                    .push((bound(&pair.first, i32::MIN), bound(&pair.second, i32::MAX)));
            }
        }
        Some(style)
    }
}
