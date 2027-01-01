// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: core/css/parser/at_rule_counter_style_descriptor_parser.cc:19-357
use super::list_counter_parser::{ConsumeCounterStyleName, CustomIdentWithNone};
use super::*;
use crate::at_rule_descriptors::AtRuleDescriptorID as Descriptor;
use foundation::AtomicString;

// cpp: core/css/properties/css_parsing_utils.cc:9784-9822. Apply the same
// name folding as list-style-type, after rejecting protected UA names.
pub fn ConsumeCounterStyleNameInPrelude<T: TokenStreamTokenizer>(
    stream: &mut Stream<T>,
    context: &CSSParserContext,
) -> AtomicString {
    use CSSValueID::*;
    if context.Mode() != CSSParserMode::kUASheetMode
        && matches!(
            stream.Peek().Id(),
            kDecimal | kDisc | kCircle | kSquare | kDisclosureOpen | kDisclosureClosed
        )
    {
        return AtomicString::default();
    }
    let Ok(value) = ConsumeCounterStyleName(CSSPropertyID::kInvalid, stream, context.Mode()) else {
        return AtomicString::default();
    };
    let CSSValuePayload::kCustomIdentClass(name) = value.Payload() else {
        unreachable!()
    };
    name.name.clone()
}

fn Symbol<T: TokenStreamTokenizer>(stream: &mut Stream<T>) -> Option<ValueRef> {
    if stream.Peek().GetType() == kStringToken {
        return Some(values::string_in(
            stream.ConsumeIncludingWhitespace().Value().ToString(),
            stream.ValueAllocator(),
        ));
    }
    CustomIdentWithNone(CSSPropertyID::kInvalid, stream, true).ok()
}

fn Integer<T: TokenStreamTokenizer>(stream: &mut Stream<T>) -> Option<i32> {
    let token = stream.Peek();
    if token.GetType() != kNumberToken
        || token.GetNumericValueType() != NumericValueType::kIntegerValueType
    {
        return None;
    }
    Some(stream.ConsumeIncludingWhitespace().NumericValue() as i32)
}

fn Number<T: TokenStreamTokenizer>(stream: &Stream<T>, number: i32) -> ValueRef {
    values::numeric_in(number as f64, UnitType::kInteger, stream.ValueAllocator())
}

fn Pair<T: TokenStreamTokenizer>(
    stream: &Stream<T>,
    first: ValueRef,
    second: ValueRef,
) -> ValueRef {
    Value::SharedIn(
        CSSValuePayload::kValuePairClass(values::CSSValuePair {
            first,
            second,
            drop_identical: false,
        }),
        stream.ValueAllocator(),
    )
}

// <integer [0,∞]> && <symbol>, stored in weight-first order.
fn WeightedSymbol<T: TokenStreamTokenizer>(stream: &mut Stream<T>) -> Option<(i32, ValueRef)> {
    let (weight, symbol) = if let Some(weight) = Integer(stream) {
        (weight, Symbol(stream)?)
    } else {
        let symbol = Symbol(stream)?;
        (Integer(stream)?, symbol)
    };
    (weight >= 0).then(|| (weight, Pair(stream, Number(stream, weight), symbol)))
}

fn RangeBound<T: TokenStreamTokenizer>(
    stream: &mut Stream<T>,
    infinite: i32,
) -> Option<(i32, ValueRef)> {
    if stream.Peek().Id() == CSSValueID::kInfinite {
        return Some((
            infinite,
            values::identifier(stream.ConsumeIncludingWhitespace().Id()),
        ));
    }
    let bound = Integer(stream)?;
    Some((bound, Number(stream, bound)))
}

pub fn ParseAtCounterStyleDescriptor<T: TokenStreamTokenizer>(
    id: Descriptor,
    stream: &mut Stream<T>,
    context: &CSSParserContext,
) -> Option<ValueRef> {
    use CSSValueID::*;
    let parsed = match id {
        Descriptor::System => {
            if stream.Peek().GetType() != kIdentToken {
                return None;
            }
            let system = stream.ConsumeIncludingWhitespace().Id();
            match system {
                kCyclic | kSymbolic | kAlphabetic | kNumeric | kAdditive => {
                    values::identifier(system)
                }
                kFixed => {
                    let first = if stream.AtEnd() { 1 } else { Integer(stream)? };
                    Pair(stream, values::identifier(system), Number(stream, first))
                }
                kExtends => {
                    let name =
                        ConsumeCounterStyleName(CSSPropertyID::kSystem, stream, context.Mode())
                            .ok()?;
                    Pair(stream, values::identifier(system), name)
                }
                _ => return None,
            }
        }
        Descriptor::Prefix | Descriptor::Suffix => Symbol(stream)?,
        Descriptor::Negative => {
            let first = Symbol(stream)?;
            if stream.AtEnd() {
                first
            } else {
                let second = Symbol(stream)?;
                Pair(stream, first, second)
            }
        }
        Descriptor::Symbols => {
            let mut symbols = vec![Symbol(stream)?];
            while !stream.AtEnd() {
                symbols.push(Symbol(stream)?);
            }
            values::list_in(
                symbols,
                values::ListSeparator::Space,
                stream.ValueAllocator(),
            )
        }
        Descriptor::Pad => WeightedSymbol(stream)?.1,
        Descriptor::Range if stream.Peek().Id() == kAuto => {
            values::identifier(stream.ConsumeIncludingWhitespace().Id())
        }
        Descriptor::Range | Descriptor::AdditiveSymbols => {
            let mut list = Vec::new();
            let mut last_weight = None;
            loop {
                if id == Descriptor::Range {
                    let (lower, first) = RangeBound(stream, i32::MIN)?;
                    let (upper, second) = RangeBound(stream, i32::MAX)?;
                    if lower > upper {
                        return None;
                    }
                    list.push(Pair(stream, first, second));
                } else {
                    let (weight, pair) = WeightedSymbol(stream)?;
                    if last_weight.is_some_and(|last| weight >= last) {
                        return None;
                    }
                    last_weight = Some(weight);
                    list.push(pair);
                }
                if stream.Peek().GetType() != kCommaToken {
                    break;
                }
                stream.ConsumeIncludingWhitespace();
            }
            values::list_in(list, values::ListSeparator::Comma, stream.ValueAllocator())
        }
        Descriptor::Fallback => {
            ConsumeCounterStyleName(CSSPropertyID::kFallback, stream, context.Mode()).ok()?
        }
        _ => return None,
    };
    stream.AtEnd().then_some(parsed)
}
