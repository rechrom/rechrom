// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium longhands_custom.cc:11154-11181 ConsumeReflect typed consumer.
#![allow(non_snake_case)]
use crate::css_value::ValueRef;
use super::*;
pub(super) fn Consume<
    T: TokenStreamTokenizer,
>(
    s: &mut Stream<T>,
    mode: CSSParserMode,
    context: &CSSParserContext,
) -> Result<ValueRef, PropertyParseError> {
    let id = CSSPropertyID::kWebkitBoxReflect;
    if !matches!(
        s.Peek().Id(),
        CSSValueID::kAbove | CSSValueID::kBelow | CSSValueID::kLeft | CSSValueID::kRight
    ) {
        return Err(invalid(id));
    }
    let direction = values::identifier(s.ConsumeIncludingWhitespace().Id());
    s.EnsureLookAhead();
    let save = s.Save();
    let offset = match ConsumeLiteral(
        id,
        s,
        mode,
        Grammar::Length {
            percent: true,
            nonnegative: false,
            quirks: false,
            keywords: &[],
        },
    ) {
        Ok(v) => v,
        Err(e) if e.kind == PropertyParseErrorKind::Unsupported => return Err(e),
        Err(_) => {
            s.EnsureLookAhead();
            s.Restore(save);
            return Ok(crate::css_reflect_value::reflect(
                direction,
                values::numeric_in(0.0, UnitType::kPixels, s.ValueAllocator()),
                None,
            ));
        }
    };
    let mask = if at_value_end(s) {
        None
    } else {
        Some(border_image_parser::ConsumeWebkitBorderImage(
            id, s, mode, context,
        )?)
    };
    Ok(crate::css_reflect_value::reflect(
        direction, offset, mask,
    ))
}
