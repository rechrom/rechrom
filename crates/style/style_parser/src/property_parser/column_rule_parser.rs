// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium gap-rule consumers used by standard column-rule properties.
#![allow(non_snake_case)]
use super::*;
use crate::css_value::ValueRef;
pub(super) fn IsShorthand(id: CSSPropertyID) -> bool {
    matches!(
        id,
        CSSPropertyID::kColumnRule
            | CSSPropertyID::kRowRule
            | CSSPropertyID::kRule
            | CSSPropertyID::kRuleBreak
            | CSSPropertyID::kRuleVisibilityItems
            | CSSPropertyID::kRuleColor
            | CSSPropertyID::kRuleStyle
            | CSSPropertyID::kRuleWidth
            | CSSPropertyID::kWebkitColumnBreakBefore
            | CSSPropertyID::kWebkitColumnBreakAfter
            | CSSPropertyID::kWebkitColumnBreakInside
    )
}
// css_parsing_utils.cc:5870-5892. Border style and color use existing consumers.
fn Entry<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    s: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    use CSSPropertyID::*;
    if s.Peek().FunctionId() == Some(CSSValueID::kRepeat) {
        // Only a top-level list can contain repeat().
        return Err(invalid(id));
    }
    match id {
        kColumnRuleColor | kRowRuleColor => ConsumeColor(id, s, mode),
        kColumnRuleStyle | kRowRuleStyle => {
            if s.Peek().GetType() != kIdentToken {
                return Err(invalid(id));
            }
            ConsumeLonghand(kBorderLeftStyle, s, mode).map_err(|e| error(id, e.kind, e.operation))
        }
        // Source explicitly forbids unitless quirks, even in quirks mode.
        kColumnRuleWidth | kRowRuleWidth => {
            if s.Peek().GetType() == kFunctionToken && !IsMathFunction(s) {
                return Err(invalid(id));
            }
            ConsumeLiteral(
                id,
                s,
                mode,
                Grammar::Length {
                    percent: false,
                    nonnegative: true,
                    quirks: false,
                    keywords: keywords![kThin, kMedium, kThick],
                },
            )
        }
        _ => Err(invalid(id)),
    }
}
// Blink css/properties/css_parsing_utils.cc:5894-5939,7979-8069.
// Each shorthand segment contributes one value to every longhand. Keep the
// count shared and the lists compact until Layout knows the number of gaps.
fn Repeat<T: TokenStreamTokenizer, const N: usize>(
    id: CSSPropertyID,
    s: &mut Stream<T>,
    mode: CSSParserMode,
    seen_auto: &mut bool,
    parse: impl Fn(&mut Stream<T>) -> Result<[ValueRef; N], PropertyParseError>,
) -> Result<[ValueRef; N], PropertyParseError> {
    let count;
    let mut lists: [Vec<ValueRef>; N] = std::array::from_fn(|_| Vec::new());
    {
        let mut args = RestoringBlockGuard::new(s);
        args.ConsumeWhitespace();
        count = if args.Peek().Id() == CSSValueID::kAuto {
            if *seen_auto {
                return Err(invalid(id));
            }
            *seen_auto = true;
            args.ConsumeIncludingWhitespace();
            None
        } else {
            Some(ConsumeLiteral(
                id,
                &mut args,
                mode,
                Grammar::Integer { minimum: 1 },
            )?)
        };
        if args.Peek().GetType() != kCommaToken {
            return Err(invalid(id));
        }
        loop {
            args.ConsumeIncludingWhitespace();
            // The shorthand uses the greedy segment loop, while longhands
            // require another entry after each comma.
            if N > 1 && !lists[0].is_empty() && args.AtEnd() {
                break;
            }
            for (list, value) in lists.iter_mut().zip(parse(&mut args)?) {
                list.push(value);
            }
            if args.Peek().GetType() != kCommaToken {
                break;
            }
        }
        if !args.AtEnd() || !args.Release() {
            return Err(invalid(id));
        }
    }
    s.ConsumeWhitespace();
    Ok(lists.map(|entries| {
        let values = values::list_in(entries, values::ListSeparator::Comma, s.ValueAllocator());
        Value::SharedIn(
            CSSValuePayload::kRepeatClass(crate::css_repeat_value::CSSRepeatValue::new(
                count.clone(),
                values,
            )),
            s.ValueAllocator(),
        )
    }))
}

// css_parsing_utils.cc:5941-5985. Source accepts a consumed trailing comma.
pub(super) fn Consume<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    s: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut list = Vec::new();
    if s.AtEnd() {
        return Err(invalid(id));
    }
    let mut seen_auto = false;
    while !s.AtEnd() {
        if s.Peek().FunctionId() == Some(CSSValueID::kRepeat) {
            let [value] = Repeat(id, s, mode, &mut seen_auto, |args| {
                Entry(id, args, mode).map(|v| [v])
            })?;
            list.push(value);
        } else {
            list.push(Entry(id, s, mode)?);
        }
        if s.Peek().GetType() != kCommaToken {
            break;
        }
        s.ConsumeIncludingWhitespace();
    }
    if list.is_empty() {
        Err(invalid(id))
    } else {
        Ok(values::list_in(
            list,
            values::ListSeparator::Comma,
            s.ValueAllocator(),
        ))
    }
}
pub(super) fn ParseShorthand<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    s: &mut Stream<T>,
    mode: CSSParserMode,
    out: &mut Vec<PropertyValue>,
) -> Result<(), PropertyParseError> {
    use CSSPropertyID::*;
    use CSSValueID::*;
    if CSS_REGISTRY.Contains(CSSModule::GapDecorations)
        && matches!(id, kRuleBreak | kRuleVisibilityItems)
    {
        let (fields, words): ([CSSPropertyID; 2], &[CSSValueID]) = if id == kRuleBreak {
            (
                [kColumnRuleBreak, kRowRuleBreak],
                keywords![kNone, kIntersection, kNormal],
            )
        } else {
            (
                [kColumnRuleVisibilityItems, kRowRuleVisibilityItems],
                keywords![kNormal, kAll, kAround, kBetween],
            )
        };
        let v = ConsumeLiteral(id, s, mode, Grammar::Keywords(words))?;
        for f in fields {
            out.push(make_expanded(f, id, v.clone(), false));
        }
        return Ok(());
    }
    // shorthands_custom.cc:6105-6129,6141-6165,6177-6201: consume
    // one list and retain its identity in both physical gap directions.
    if matches!(id, kRuleColor | kRuleStyle | kRuleWidth) {
        let properties = ShorthandFor(id);
        let value = Consume(properties[0], s, mode)?;
        for &property in properties {
            out.push(make_expanded(property, id, value.clone(), false));
        }
        return Ok(());
    }
    if !matches!(id, kColumnRule | kRowRule | kRule) {
        // css_parsing_utils.cc:8306-8325; legacy always becomes column.
        let value = s.ConsumeIncludingWhitespace().Id();
        let inside = id == kWebkitColumnBreakInside;
        if !matches!(value, kAuto | kAvoid) && (inside || value != kAlways) {
            return Err(invalid(id));
        }
        out.push(make_expanded(
            ShorthandFor(id)[0],
            id,
            values::identifier(if value == kAlways { kColumn } else { value }),
            false,
        ));
        return Ok(());
    }
    // css_parsing_utils.cc:8209-8266.
    let mut lists: [Vec<ValueRef>; 3] = std::array::from_fn(|_| Vec::new());
    let mut seen_auto = false;
    while !s.AtEnd() {
        let values = if s.Peek().FunctionId() == Some(kRepeat) {
            Repeat(id, s, mode, &mut seen_auto, |args| Segment(id, args, mode))?
        } else {
            Segment(id, s, mode)?
        };
        for (list, value) in lists.iter_mut().zip(values) {
            list.push(value);
        }
        if s.Peek().GetType() != kCommaToken {
            break;
        }
        s.ConsumeIncludingWhitespace();
    }
    if lists[0].is_empty() {
        return Err(invalid(id));
    }
    // RowRule:1185-1211 and Rule:6057-6085 share the same consumed
    // lists. Rule adds the column direction first and then the row direction;
    // it does not reset cap/inset/junction/visibility longhands.
    let lists =
        lists.map(|list| values::list_in(list, values::ListSeparator::Comma, s.ValueAllocator()));
    let column = [kColumnRuleWidth, kColumnRuleStyle, kColumnRuleColor];
    let row = [kRowRuleWidth, kRowRuleStyle, kRowRuleColor];
    for direction in [column, row] {
        if (direction == column && id == kRowRule) || (direction == row && id == kColumnRule) {
            continue;
        }
        // CSSGapDecorationUtils::AddProperties assigns the directional
        // shorthand identity even when called by Rule::ParseShorthand.
        let shorthand = if direction == column {
            kColumnRule
        } else {
            kRowRule
        };
        for (property, list) in direction.into_iter().zip(&lists) {
            out.push(make_expanded(property, shorthand, list.clone(), false));
        }
    }
    Ok(())
}

// Blink css/properties/css_parsing_utils.cc:7901-7972.
fn Segment<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    s: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<[ValueRef; 3], PropertyParseError> {
    use CSSPropertyID::*;
    use CSSValueID::*;
    let properties = [kColumnRuleWidth, kColumnRuleStyle, kColumnRuleColor];
    let mut segment: [Option<ValueRef>; 3] = std::array::from_fn(|_| None);
    while !s.AtEnd() && s.Peek().GetType() != kCommaToken {
        let mut success = false;
        for (index, &property) in properties.iter().enumerate() {
            s.EnsureLookAhead();
            let save = s.Save();
            match Entry(property, s, mode) {
                Ok(v) => {
                    if segment[index].is_some() {
                        return Err(invalid(id));
                    }
                    segment[index] = Some(v);
                    success = true;
                }
                Err(e) if e.kind == PropertyParseErrorKind::Unsupported => return Err(e),
                Err(_) => {
                    s.EnsureLookAhead();
                    s.Restore(save);
                }
            }
        }
        if !success {
            break;
        }
    }
    if segment.iter().all(Option::is_none) {
        return Err(invalid(id));
    }
    let defaults = [kMedium, kNone, kCurrentcolor];
    Ok(std::array::from_fn(|i| {
        segment[i]
            .take()
            .unwrap_or_else(|| values::identifier(defaults[i]))
    }))
}
