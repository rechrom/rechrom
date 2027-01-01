/* Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
 * This library is free software under the GNU Library General Public License,
 * version 2 or (at your option) any later version; see Chromium COPYING.LIB.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Copyright (C) 2010 Google Inc. All rights reserved.
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:616-634,670-712
// Source: third_party/blink/renderer/core/html/forms/html_text_area_element.cc:512-548
#![allow(non_snake_case)]

pub use interaction_editing_core::core::editing::control_insertion::{
    ControlInsertionContext, ControlKind, IControlInsertionEngine,
};
use std::borrow::Cow;

pub struct ControlInsertionEngine;

impl IControlInsertionEngine for ControlInsertionEngine {
    fn Filter<'t>(
        &self,
        context: &ControlInsertionContext<'_>,
        text: &'t [u16],
    ) -> Option<Cow<'t, [u16]>> {
        let kind = context.kind;
        let max = usize::try_from(context.max_length).ok();
        if kind == ControlKind::TextArea && max.is_none() {
            return Some(Cow::Borrowed(text));
        }
        let max = max.unwrap_or(i32::MAX as usize);
        let current = kind.Length(context.current);
        if kind == ControlKind::TextArea && current.saturating_add(kind.Length(text)) < max {
            return Some(Cow::Borrowed(text));
        }
        let selected = match context.selected_length {
            Some(read) => read()?,
            None => 0,
        };
        let available = max.saturating_sub(current.checked_sub(selected)?);
        Some(match kind {
            ControlKind::TextField => FilterField(text, available),
            ControlKind::TextArea => Cow::Borrowed(FilterArea(text, available)),
        })
    }
}

// Keep a complete surrogate pair together at a truncation boundary.
fn PrefixLength(text: &[u16], end: usize) -> usize {
    if end > 0 && (0xd800..=0xdbff).contains(&text[end - 1]) {
        end - 1
    } else {
        end
    }
}

// TextFieldInputType::HandleBeforeTextInsertedEvent. Trim trailing line
// breaks first. A CRLF inside the remaining prefix produces one space.
fn FilterField(mut text: &[u16], available: usize) -> Cow<'_, [u16]> {
    while matches!(text.last(), Some(10 | 13)) {
        text = &text[..text.len() - 1];
    }
    let end = available.min(text.len());
    let Some(first) = text[..end].iter().position(|c| matches!(c, 10 | 13)) else {
        let len = if end < text.len() {
            PrefixLength(text, end)
        } else {
            end
        };
        return Cow::Borrowed(&text[..len]);
    };
    let mut result = Vec::with_capacity(end);
    result.extend_from_slice(&text[..first]);
    let mut i = first;
    while i < text.len() && result.len() < available {
        let unit = text[i];
        i += 1;
        if unit == 13 && text.get(i) == Some(&10) {
            i += 1;
        }
        result.push(if matches!(unit, 10 | 13) { 32 } else { unit });
    }
    if i < text.len() {
        result.truncate(PrefixLength(&result, result.len()));
    }
    Cow::Owned(result)
}

// HTMLTextAreaElement::SanitizeUserInputValue counts CRLF once, retaining
// both units until TypingCommand performs line-ending normalization.
fn FilterArea(text: &[u16], mut available: usize) -> &[u16] {
    let mut end = 0;
    while end < text.len() && available > 0 {
        if text[end] == 13 && text.get(end + 1) == Some(&10) {
            end += 1;
        }
        end += 1;
        available -= 1;
    }
    &text[..PrefixLength(text, end)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_only_allocates_for_internal_breaks_in_the_kept_prefix() {
        let units = [97, 98, 13, 10];
        let Cow::Borrowed(prefix) = FilterField(&units, 20) else {
            panic!()
        };
        assert_eq!(prefix, &[97, 98]);
        assert_eq!(prefix.as_ptr(), units.as_ptr());
        assert_eq!(
            FilterField(&[97, 13, 10, 98, 10, 99], 4).as_ref(),
            &[97, 32, 98, 32]
        );
        assert!(matches!(FilterField(&[97, 10, 98], 1), Cow::Borrowed([97])));
    }

    #[test]
    fn length_cut_preserves_crlf_and_never_splits_a_surrogate_pair() {
        let text = [13, 10, 0xd83d, 0xde42, 97];
        assert!(FilterArea(&text, 0).is_empty());
        assert_eq!(FilterArea(&text, 2), &[13, 10]);
        assert_eq!(FilterArea(&text, 3), &text[..4]);
        assert_eq!(FilterField(&text, 2).as_ref(), &[32]);
        assert!(FilterField(&text[2..], 1).is_empty());
    }

    #[test]
    fn area_reads_live_range_only_at_the_limit_and_propagates_failure() {
        let mut context = ControlInsertionContext {
            kind: ControlKind::TextArea,
            current: &[97, 13, 10],
            max_length: 4,
            selected_length: Some(&|| None),
        };
        let filter = |ctx: &ControlInsertionContext<'_>, text: &'static [u16]| {
            ControlInsertionEngine.Filter(ctx, text)
        };
        assert!(matches!(filter(&context, &[97]), Some(Cow::Borrowed([97]))));
        assert!(filter(&context, &[97, 98]).is_none());
        context.selected_length = Some(&|| Some(1));
        assert_eq!(
            filter(&context, &[97, 98, 99, 100]).unwrap().as_ref(),
            &[97, 98, 99]
        );
        context.selected_length = None;
        assert_eq!(filter(&context, &[97, 98, 99]).unwrap().as_ref(), &[97, 98]);
    }
}
