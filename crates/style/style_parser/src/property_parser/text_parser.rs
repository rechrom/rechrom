// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium text consumers at stable runtime-feature defaults.
#![allow(non_snake_case)]
use crate::css_value::ValueRef;
use super::*;

pub(super) fn IsTextProperty(id: CSSPropertyID) -> bool {
    use CSSPropertyID::*;
    matches!(
        id,
        kTextAlign
            | kTextTransform
            | kTextOverflow
            | kTextIndent
            | kTextDecorationLine
            | kTextDecorationThickness
            | kTextUnderlineOffset
            | kTextUnderlinePosition
            | kTextJustify
    )
}

pub(super) fn Consume<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    use CSSPropertyID::*;
    use CSSValueID::*;
    match id {
        // css_parser_fast_paths.cc:1388-1397. Unprefixed match-parent is
        // experimental; the prefixed alias remains available at stable defaults.
        kTextAlign => {
            let keyword = stream.Peek().Id();
            if !matches!(
                keyword,
                kWebkitAuto
                    | CSSValueID::kLeft
                    | CSSValueID::kRight
                    | kCenter
                    | kJustify
                    | kWebkitLeft
                    | kWebkitRight
                    | kWebkitCenter
                    | kWebkitMatchParent
                    | kStart
                    | kEnd
            ) && !(keyword == kInternalCenter && mode == CSSParserMode::kUASheetMode)
            {
                return Err(invalid(id));
            }
            stream.ConsumeIncludingWhitespace();
            Ok(values::identifier(keyword))
        }
        // css_parsing_utils.cc:9319-9378. FullWidth/FullSizeKana/MultiKeyword
        // are experimental; stable consumes one case keyword or math-auto.
        kTextTransform => {
            let keyword = stream.Peek().Id();
            if keyword == kNone {
                stream.ConsumeIncludingWhitespace();
                return Ok(values::identifier(keyword));
            }
            if !matches!(keyword, kCapitalize | kUppercase | kLowercase | kMathAuto) {
                return Err(invalid(id));
            }
            stream.ConsumeIncludingWhitespace();
            Ok(values::list_in(
                vec![values::identifier(keyword)],
                values::ListSeparator::Space,
                stream.ValueAllocator(),
            ))
        }
        // css_parsing_utils.cc:10121-10130. TextOverflowString is experimental.
        kTextOverflow => ConsumeLiteral(id, stream, mode, Grammar::Keywords(keywords![kClip, kEllipsis])),
        // longhands_custom.cc:9963-9974,10352-10361.
        kTextDecorationThickness | kTextUnderlineOffset => ConsumeLiteral(
            id,
            stream,
            mode,
            Grammar::Length {
                percent: true,
                nonnegative: false,
                quirks: false,
                keywords: if id == kTextDecorationThickness {
                    keywords![kAuto, kFromFont]
                } else {
                    keywords![kAuto]
                },
            },
        ),
        // css_parsing_utils.cc:9221-9272, canonical order and unique flags.
        kTextDecorationLine => {
            let keyword = stream.Peek().Id();
            if keyword == kNone {
                stream.ConsumeIncludingWhitespace();
                return Ok(values::identifier(keyword));
            }
            if matches!(keyword, kSpellingError | kGrammarError) {
                stream.ConsumeIncludingWhitespace();
                return Ok(values::list_in(
                    vec![values::identifier(keyword)],
                    values::ListSeparator::Space,
                    stream.ValueAllocator(),
                ));
            }
            let order = [kUnderline, kOverline, kLineThrough, kBlink];
            let mut flags = [false; 4];
            loop {
                let keyword = stream.Peek().Id();
                let Some(index) = order.iter().position(|&value| value == keyword) else {
                    break;
                };
                if flags[index] {
                    break;
                }
                flags[index] = true;
                stream.ConsumeIncludingWhitespace();
            }
            let list: Vec<_> = order
                .into_iter()
                .zip(flags)
                .filter_map(|(keyword, present)| present.then(|| values::identifier(keyword)))
                .collect();
            if list.is_empty() {
                return Err(invalid(id));
            }
            Ok(values::list_in(list, values::ListSeparator::Space, stream.ValueAllocator()))
        }
        // longhands_custom.cc:10000-10049. CssTextIndent is stable.
        kTextIndent => {
            let mut length = None;
            let mut hanging = false;
            let mut each_line = false;
            loop {
                if length.is_none() {
                    stream.EnsureLookAhead();
                    let savepoint = stream.Save();
                    if let Ok(value) = ConsumeLiteral(
                        id,
                        stream,
                        mode,
                        Grammar::Length {
                            percent: true,
                            nonnegative: false,
                            quirks: true,
                            keywords: &[],
                        },
                    ) {
                        length = Some(value);
                        continue;
                    }
                    stream.Restore(savepoint);
                }
                match stream.Peek().Id() {
                    kHanging if !hanging => hanging = true,
                    kEachLine if !each_line => each_line = true,
                    _ => break,
                }
                stream.ConsumeIncludingWhitespace();
            }
            let length = length.ok_or_else(|| invalid(id))?;
            if !hanging && !each_line {
                return Ok(length);
            }
            let mut list = vec![length];
            if hanging {
                list.push(values::identifier(kHanging));
            }
            if each_line {
                list.push(values::identifier(kEachLine));
            }
            Ok(values::list_in(list, values::ListSeparator::Space, stream.ValueAllocator()))
        }
        // longhands_custom.cc:10277-10307, canonical order independent of input.
        kTextUnderlinePosition => {
            if stream.Peek().Id() == kAuto {
                stream.ConsumeIncludingWhitespace();
                return Ok(values::identifier(kAuto));
            }
            let mut vertical = None;
            let mut horizontal = None;
            for _ in 0..2 {
                let keyword = stream.Peek().Id();
                match keyword {
                    kFromFont | kUnder if vertical.is_none() => vertical = Some(keyword),
                    CSSValueID::kLeft | CSSValueID::kRight if horizontal.is_none() => {
                        horizontal = Some(keyword)
                    }
                    _ => break,
                }
                stream.ConsumeIncludingWhitespace();
            }
            let list: Vec<_> = vertical
                .into_iter()
                .chain(horizontal)
                .map(values::identifier)
                .collect();
            if list.is_empty() {
                return Err(invalid(id));
            }
            Ok(values::list_in(list, values::ListSeparator::Space, stream.ValueAllocator()))
        }
        // longhands_custom.cc:10108-10123, legacy distribute normalization.
        kTextJustify => {
            let keyword = stream.Peek().Id();
            if !matches!(
                keyword,
                kAuto | kNone | kInterWord | kInterCharacter | kDistribute
            ) {
                return Err(invalid(id));
            }
            stream.ConsumeIncludingWhitespace();
            Ok(values::identifier(if keyword == kDistribute {
                kInterCharacter
            } else {
                keyword
            }))
        }
        _ => Err(unsupported(id, "text consumer")),
    }
}
