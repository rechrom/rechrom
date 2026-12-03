// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/parser/html_parser_idioms.cc
// (ParseHTMLInteger, ParseHTMLNonNegativeInteger,
// ParseHTMLClampedNonNegativeInteger and their *Internal templates).
//
//! The HTML integer microsyntaxes the HTML elements use to parse their
//! reflected numeric attributes (HTMLTableCellElement::colSpan/rowSpan,
//! HTMLTableColElement::span, HTMLOListElement::start, HTMLLIElement value,
//! HTMLTextAreaElement::cols/rows, HTMLInputElement::size).

#![allow(non_snake_case)]

// html_parser_idioms.h IsHTMLSpace: space, tab, LF, FF, CR.
fn IsHTMLSpace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

/// WTF::NumberParsingResult as ParseHTMLNonNegativeIntegerInternal reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumberParsingResult {
    kSuccess,
    kError,
    kOverflowMin,
    kOverflowMax,
}

// html_parser_idioms.cc ParseHTMLIntegerInternal: the rules for parsing
// integers (leading HTML whitespace, optional sign, at least one digit,
// trailing garbage ignored, overflow is an error).
pub fn ParseHTMLInteger(input: &str) -> Option<i32> {
    let bytes = input.as_bytes();
    let mut position = 0;
    // Step 4: skip whitespace.
    while position < bytes.len() && IsHTMLSpace(bytes[position]) {
        position += 1;
    }
    // Step 5.
    if position == bytes.len() {
        return None;
    }
    // Step 6.
    let mut is_negative = false;
    if bytes[position] == b'-' {
        is_negative = true;
        position += 1;
    } else if bytes[position] == b'+' {
        position += 1;
    }
    // Step 7.
    if position == bytes.len() || !bytes[position].is_ascii_digit() {
        return None;
    }
    // Steps 8-9: CharactersToInt over the collected digits; overflow fails.
    let mut value: i64 = 0;
    while position < bytes.len() && bytes[position].is_ascii_digit() {
        value = value * 10 + i64::from(bytes[position] - b'0');
        if value > i64::from(i32::MAX) + 1 {
            return None;
        }
        position += 1;
    }
    let value = if is_negative { -value } else { value };
    i32::try_from(value).ok()
}

// html_parser_idioms.cc ParseHTMLNonNegativeIntegerInternal: the rules for
// parsing non-negative integers with the rules for parsing integers folded
// in, so values up to UINT_MAX parse; "-0" is accepted.
fn ParseHTMLNonNegativeIntegerInternal(input: &str) -> (NumberParsingResult, u32) {
    let bytes = input.as_bytes();
    let mut position = 0;
    // Step 4: skip whitespace.
    while position < bytes.len() && IsHTMLSpace(bytes[position]) {
        position += 1;
    }
    // Step 5.
    if position == bytes.len() {
        return (NumberParsingResult::kError, 0);
    }
    // Step 6.
    let mut is_negative = false;
    if bytes[position] == b'-' {
        is_negative = true;
        position += 1;
    } else if bytes[position] == b'+' {
        position += 1;
    }
    // Step 7.
    if position == bytes.len() || !bytes[position].is_ascii_digit() {
        return (NumberParsingResult::kError, 0);
    }
    // Step 8.
    const kMaxMultiplier: u32 = u32::MAX / 10;
    let mut temp: u32 = 0;
    while position < bytes.len() && bytes[position].is_ascii_digit() {
        let digit = u32::from(bytes[position] - b'0');
        if temp > kMaxMultiplier || (temp == kMaxMultiplier && digit > u32::MAX % 10) {
            return (
                if is_negative {
                    NumberParsingResult::kOverflowMin
                } else {
                    NumberParsingResult::kOverflowMax
                },
                0,
            );
        }
        temp = temp * 10 + digit;
        position += 1;
    }
    // Step 9: "-0" is acceptable; any other negative value is an error.
    if is_negative && temp != 0 {
        return (NumberParsingResult::kError, 0);
    }
    (NumberParsingResult::kSuccess, temp)
}

/// ParseHTMLNonNegativeInteger.
pub fn ParseHTMLNonNegativeInteger(input: &str) -> Option<u32> {
    match ParseHTMLNonNegativeIntegerInternal(input) {
        (NumberParsingResult::kSuccess, value) => Some(value),
        _ => None,
    }
}

/// ParseHTMLClampedNonNegativeInteger: an overflow clamps to `max`, a
/// parsed value is clamped into [`min`, `max`], anything else fails.
pub fn ParseHTMLClampedNonNegativeInteger(input: &str, min: u32, max: u32) -> Option<u32> {
    match ParseHTMLNonNegativeIntegerInternal(input) {
        (NumberParsingResult::kOverflowMax, _) => Some(max),
        (NumberParsingResult::kSuccess, value) => Some(value.clamp(min, max)),
        _ => None,
    }
}
