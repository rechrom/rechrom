// Copyright (C) 2010 Google Inc. All rights reserved.
// Copyright (C) 2011 Apple Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/number_input_type.cc:227-232
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:338-385,816-855
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:136-144,404-411,844-879,938-955 (the SpinButtonOwner half)
//
// The input view forwards native events to the installed spin engine.
// The number step, including beforeinput ordering, lives with that engine.
use super::html_input_element::HTMLInputElement;
use super::input_type::Type;
use super::input_type_view::InputTypeView;
use super::text_field_input_type::TextFieldInputTypeView;
use crate::default_actions_unit::DefaultEvent;
use spin_button::SpinButtonEvent;

pub struct NumberInputType<'a> {
    text_field: TextFieldInputTypeView<'a>,
}

impl<'a> NumberInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            text_field: TextFieldInputTypeView::new(Type::kNumber, element),
        }
    }
    fn Element(&self) -> &HTMLInputElement<'a> {
        self.text_field.GetElement()
    }
    fn SpinEvent(&self, event: SpinButtonEvent<'_>) -> bool {
        let element = self.Element();
        let context = element.Context();
        context.SpinButtonEngine().is_some_and(|engine| {
            engine.HandleOwnerEvent(&context.SpinInput(), element.NodeId(), event)
        })
    }
}

impl<'a> InputTypeView<'a> for NumberInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.text_field.GetElement()
    }
    // Source: number_input_type.cc:227-232. TextFieldInputType's own
    // keydown half (datalist / customizable combobox / ChromeClient's
    // HandleKeyboardEventOnEditableElement) is not connected.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        let _scope = self.Element().Context().host.BeginEventQueueScope();
        if self.SpinEvent(SpinButtonEvent::Keydown {
            key: &event.Key(),
            alt: event.Modifiers().alt,
        }) {
            event.SetDefaultHandled();
        }
    }
    // Source: text_field_input_type.cc:363-370: the spin button first.
    fn ForwardEvent(&self, event: &DefaultEvent<'_>) {
        let spin_event = if event.IsType("focus") {
            Some(SpinButtonEvent::Focus)
        } else {
            event
                .Native()
                .borrow()
                .AsWheelEvent()
                .map(|wheel| SpinButtonEvent::Wheel(wheel.wheelDeltaY()))
        };
        if spin_event.is_some_and(|spin| self.SpinEvent(spin)) {
            event.SetDefaultHandled();
            return;
        }
        self.text_field.ForwardEvent(event);
    }
    // Source: text_field_input_type.cc:863-879. The datalist / filter
    // half (IsBaseAppearanceCombobox, FilterTarget) is not connected.
    fn HandleFocusInEvent(
        &self,
        _old_focused_element: Option<u64>,
        _type: crate::public::mojom::input::focus_type::FocusType,
    ) {
        self.SpinEvent(SpinButtonEvent::FocusIn);
    }
    // Source: text_field_input_type.cc:404-411. EndEditing and the
    // base-appearance combobox half run elsewhere or are not connected.
    fn HandleBlurEvent(&self) {
        self.SpinEvent(SpinButtonEvent::Blur);
    }
    fn ShouldSubmitImplicitly(&self, event: &DefaultEvent<'_>) -> bool {
        self.text_field.ShouldSubmitImplicitly(event)
    }
}
