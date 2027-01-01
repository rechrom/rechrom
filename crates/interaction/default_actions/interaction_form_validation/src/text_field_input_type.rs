// Copyright (C) 2010 Google Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.h:40-54,64,66-72,83-84,92-95,99
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:118-134,146-263,404-446,612-712,762-784,795-813
// The existing element owns its value and selection. UTF-16 code units retain
// WTF::String indexing, including unpaired surrogates supplied by bindings.

use std::rc::Rc;

pub type TextString = Vec<u16>;
pub type TextValue = Rc<[u16]>;

/// TextFieldInputType's value predicates that the live input view and
/// validation read; the element owns its value, selection and shadow tree.
pub struct TextFieldInputType;

impl TextFieldInputType {
    // Source: text_field_input_type.cc:146-159.
    pub fn ValueMissingWithState(
        value: &[u16],
        required: bool,
        disabled_or_readonly: bool,
    ) -> bool {
        required && value.is_empty() && !disabled_or_readonly
    }

    // Source: text_field_input_type.cc:438-446. TextEvent supplies these exact
    // scalar flags; the caller retains the original EventRef during dispatch.
    pub fn ShouldSubmitImplicitlyFor(
        text_event: Option<(bool, bool, &[u16])>,
        base_result: bool,
    ) -> bool {
        if let Some((paste, drop, data)) = text_event {
            if !paste && !drop && data == [b'\n' as u16] {
                return true;
            }
        }
        base_result
    }

    // Source: text_field_input_type.cc:636-646.
    pub fn SanitizeValueFor(proposed: &[u16]) -> TextString {
        if !proposed.iter().any(|&c| MayBeASCIILineBreak(c)) && proposed.len() < i32::MAX as usize {
            return proposed.to_vec();
        }
        let removed: TextString = proposed
            .iter()
            .copied()
            .filter(|&c| !IsASCIILineBreak(c))
            .collect();
        LimitLength(&removed, i32::MAX as usize)
    }
}

// Source: text_field_input_type.cc:616-634.
pub fn IsASCIILineBreak(c: u16) -> bool {
    c == 13 || c == 10
}
fn MayBeASCIILineBreak(c: u16) -> bool {
    c <= 13
}
pub fn LimitLength(string: &[u16], max_length: usize) -> TextString {
    let mut len = max_length.min(string.len());
    if len == string.len() {
        return string.to_vec();
    }
    if len > 0 && (0xd800..=0xdbff).contains(&string[len - 1]) {
        len -= 1;
    }
    string[..len].to_vec()
}
