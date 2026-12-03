// Copyright (C) 2010 Google Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.h:40-54,64,66-72,83-84,92-95,99
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:118-134,146-263,404-446,612-712,762-784,795-813
// The existing element owns its value and selection. UTF-16 code units retain
// WTF::String indexing, including unpaired surrogates supplied by bindings.

use super::input_type::Type;
use std::rc::Rc;

pub type TextString = Vec<u16>;
pub type TextValue = Rc<[u16]>;
/// HandleKeydownEventForSpinButton physical-to-logical mapping, cc:342-351.
pub fn SpinButtonKeyDirections(
    direction: Option<foundation::WritingDirectionMode>,
) -> (&'static str, &'static str) {
    use foundation::{PhysicalToLogical, TextDirection, WritingDirectionMode, WritingMode};
    let direction = direction.unwrap_or_else(|| {
        WritingDirectionMode::new(WritingMode::kHorizontalTb, TextDirection::kLtr)
    });
    let keys = PhysicalToLogical::new(direction, "ArrowUp", "ArrowRight", "ArrowDown", "ArrowLeft");
    (keys.LineOver(), keys.LineUnder())
}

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

/// text_field_input_type.cc:670-712. Shared by the original TextFieldInputType
/// owner and its call-scoped paste default-handler projection. The return value
/// is the source DidClearValueInTextField condition; the embedding owns Chrome.
pub fn FilterBeforeTextInserted(
    text: &mut TextString,
    old_length: usize,
    selection_length: usize,
    max: i32,
) -> bool {
    debug_assert!(old_length >= selection_length);
    let appendable = (if max < 0 {
        i32::MAX as usize
    } else {
        max as usize
    })
    .saturating_sub(old_length - selection_length);
    let mut len = text.len();
    while len > 0 && IsASCIILineBreak(text[len - 1]) {
        len -= 1;
    }
    let mut event_text = Vec::with_capacity(len);
    let mut index = 0;
    while index < len {
        let c = text[index];
        if c == 13 && index + 1 < len && text[index + 1] == 10 {
            index += 1;
        }
        event_text.push(if IsASCIILineBreak(c) { 32 } else { c });
        index += 1;
    }
    *text = LimitLength(&event_text, appendable);
    selection_length == old_length && selection_length != 0 && !event_text.is_empty()
}

/// TextFieldInputType as the input's InputTypeView for one dispatch over the
/// live element. Text insertion, deletion and caret movement are the
/// KeyboardEventManager / Editor / InputMethodController path; the view's
/// element-specific default is implicit submission (cc:438-446). The value,
/// spin-button and data-list halves are not connected yet.
pub struct TextFieldInputTypeView<'a> {
    input_type: super::input_type::InputType<'a>,
}
impl<'a> TextFieldInputTypeView<'a> {
    pub fn new(input_type: Type, element: super::html_input_element::HTMLInputElement<'a>) -> Self {
        Self {
            input_type: super::input_type::InputType::new(input_type, element),
        }
    }
}
impl<'a> super::input_type_view::InputTypeView<'a> for TextFieldInputTypeView<'a> {
    fn GetElement(&self) -> &super::html_input_element::HTMLInputElement<'a> {
        self.input_type.GetElement()
    }
    // Source: text_field_input_type.cc:438-446.
    fn ShouldSubmitImplicitly(&self, event: &crate::default_actions_unit::DefaultEvent<'_>) -> bool {
        let text_event = {
            let native = event.Native().borrow();
            native
                .AsTextEvent()
                .map(|text| (text.IsPaste(), text.IsDrop(), text.dataUTF16()))
        };
        let base = event.IsType("keypress")
            && event.Native().borrow().IsKeyboardEvent()
            && event.CharCode() == u32::from('\r');
        TextFieldInputType::ShouldSubmitImplicitlyFor(
            text_event
                .as_ref()
                .map(|(paste, drop, data)| (*paste, *drop, &**data)),
            base,
        )
    }
}
