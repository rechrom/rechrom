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
    pub fn ExtendsName(&self) -> Option<&AtomicString> {
        let Payload::kValuePairClass(pair) = self
            .properties
            .GetPropertyCSSValue(CSSPropertyID::kSystem)?
            .Payload()
        else {
            return None;
        };
        match pair.second.Payload() {
            Payload::kCustomIdentClass(name) => Some(&name.name),
            _ => None,
        }
    }

    pub fn FallbackName(&self) -> Option<&AtomicString> {
        match self
            .properties
            .GetPropertyCSSValue(CSSPropertyID::kFallback)?
            .Payload()
        {
            Payload::kCustomIdentClass(name) => Some(&name.name),
            _ => None,
        }
    }

    // core/css/style_rule_counter_style.cc:93-119. An extends rule must
    // inherit all its symbols, even if the extended name cannot be found.
    pub fn IsValidExtension(&self) -> bool {
        self.ExtendsName().is_some()
            && self
                .properties
                .GetPropertyCSSValue(CSSPropertyID::kSymbols)
                .is_none()
            && self
                .properties
                .GetPropertyCSSValue(CSSPropertyID::kAdditiveSymbols)
                .is_none()
    }

    pub fn Extend(&self, base: &CounterStyle) -> CounterStyle {
        let mut style = base.Extended();
        self.ApplyDescriptors(&mut style);
        style
    }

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
            _ => return None,
        };
        if !matches!(system, System::Additive(_)) {
            let Payload::kValueListClass(list) = descriptor(kSymbols)? else {
                return None;
            };
            symbols.extend(list.values.iter().map(|value| Symbol(value)));
        }
        let mut style = CounterStyle::Create(system, symbols)?;
        self.ApplyDescriptors(&mut style);
        Some(style)
    }

    fn ApplyDescriptors(&self, style: &mut CounterStyle) {
        use CSSPropertyID::*;
        let descriptor = |id: CSSPropertyID| {
            self.properties
                .GetPropertyCSSValue(id)
                .map(CSSValue::Payload)
        };
        if let Some(fallback) = self.FallbackName() {
            style.SetFallbackName(fallback.clone());
        }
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
        // Explicit auto drops an inherited range. An absent descriptor keeps it.
        let Some(range) = descriptor(kRange) else {
            return;
        };
        style.ranges.clear();
        if let Payload::kValueListClass(list) = range {
            let bound = |value: &CSSValue, infinite| {
                if value.IsIdentifierValue() {
                    infinite
                } else {
                    Integer(value)
                }
            };
            for item in &list.values {
                let Payload::kValuePairClass(pair) = item.Payload() else {
                    unreachable!("counter range grammar")
                };
                style
                    .ranges
                    .push((bound(&pair.first, i32::MIN), bound(&pair.second, i32::MAX)));
            }
        }
    }
}
