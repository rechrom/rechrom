// Copyright (C) 2010 Google Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.h:40-54,64,66-72,83-84,92-95,99
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:118-134,146-263,404-446,612-712,762-784,795-813
// The existing element owns its value and selection. UTF-16 code units retain
// WTF::String indexing, including unpaired surrogates supplied by bindings.

use super::input_type::Type;
pub use interaction_form_validation::text_field_input_type::*;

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
