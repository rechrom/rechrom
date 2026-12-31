/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2011 Apple Inc. All rights reserved.
 * Copyright (C) 2012 Samsung Electronics. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are
 * met:
 *
 *     * Redistributions of source code must retain the above copyright
 * notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above
 * copyright notice, this list of conditions and the following disclaimer
 * in the documentation and/or other materials provided with the
 * distribution.
 *     * Neither the name of Google Inc. nor the names of its
 * contributors may be used to endorse or promote products derived from
 * this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
 * "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
 * LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
 * A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
 * OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
 * SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
 * LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/input_type.h:56-98,104-117,139-143,188-190,203-205,212,217-218,248,259-261,287,295,311,342-344,383-384
// Source: third_party/blink/renderer/core/html/forms/input_type.cc:321-327,364-371,750-776,781-787,841-843,932-934,1349-1351
// The translated base contract includes the source's non-virtual
// CanSetStringValue dispatch; concrete families retain their other branches in
// their own modules.

pub use super::text_control_element::{TextControlSetValueSelection, TextFieldEventBehavior};
pub use crate::core::dom::element::{BaseAppearanceValue, UpdateBehavior};
use super::html_input_element::HTMLInputElement;
use super::input_type_view::InputTypeView;
use crate::public::mojom::forms::form_control_type::FormControlType;

pub use input_values::kind::Type;

// Source: input_type.h:188-190.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueMode {
    kValue,
    kDefault,
    kDefaultOn,
    kFilename,
}

// Source: input_type.h:56-59,341-344,383-384. `element_` is the
// Member<HTMLInputElement>: the live DOM node this type belongs to.
pub struct InputType<'a> {
    type_: Type,
    element_: HTMLInputElement<'a>,
}
impl<'a> InputType<'a> {
    pub fn new(input_type: Type, element: HTMLInputElement<'a>) -> Self {
        Self {
            type_: input_type,
            element_: element,
        }
    }
    /// InputType::Create (input_type.cc, the InputTypeFactory switch over
    /// input_type_names) for the type the DOM parsed, returning the type's
    /// InputTypeView: every concrete type below is its own view
    /// (CheckboxInputType : BaseCheckableInputType : InputType, InputTypeView;
    /// BaseButtonInputType / FileInputType / ColorInputType :
    /// KeyboardClickableInputTypeView; TextFieldInputType; RangeInputType;
    /// the temporal types' MultipleFieldsTemporalInputTypeBase).
    pub fn CreateView(element: HTMLInputElement<'a>) -> Box<dyn InputTypeView<'a> + 'a> {
        use super::{
            button_input_type::ButtonInputType, checkbox_input_type::CheckboxInputType,
            image_input_type::ImageInputType,
            radio_input_type::RadioInputType, range_input_type::RangeInputTypeView,
            reset_input_type::ResetInputType, submit_input_type::SubmitInputType,
            text_field_input_type::TextFieldInputTypeView,
        };
        let Some(input_type) = element.FormControlType() else {
            return Box::new(super::input_type_view::BaseInputTypeView::new(element));
        };
        match input_type {
            Type::kCheckbox => Box::new(CheckboxInputType::new(element)),
            Type::kRadio => Box::new(RadioInputType::new(element)),
            Type::kSubmit => Box::new(SubmitInputType::new(element)),
            Type::kReset => Box::new(ResetInputType::new(element)),
            Type::kButton => Box::new(ButtonInputType::new(element)),
            Type::kImage => Box::new(ImageInputType::new(element)),
            Type::kRange => Box::new(RangeInputTypeView::new(element)),
            Type::kFile => Box::new(super::file_input_type::FileInputType::new(element)),
            Type::kColor => Box::new(super::color_input_type::ColorInputType::new(element)),
            Type::kDate | Type::kDateTimeLocal | Type::kMonth | Type::kTime | Type::kWeek => {
                crate::default_actions_unit::form_validation::CreateTemporalInputTypeView(element)
            }
            Type::kHidden => Box::new(super::input_type_view::BaseInputTypeView::new(element)),
            // NumberInputType : TextFieldInputType, with the spin-button half.
            Type::kNumber => Box::new(super::number_input_type::NumberInputType::new(element)),
            Type::kSearch => Box::new(super::search_input_type::SearchInputType::new(element)),
            Type::kEmail | Type::kPassword | Type::kTelephone | Type::kURL | Type::kText => {
                Box::new(TextFieldInputTypeView::new(input_type, element))
            }
        }
    }
    // Source: input_type.h:111,139-143.
    pub fn r#type(&self) -> Type {
        self.type_
    }
    // Source: input_type.h:114-117. Match expresses the source numeric cast
    // without an unsafe enum conversion.
    pub fn FormControlType(&self) -> FormControlType {
        match self.type_ {
            Type::kButton => FormControlType::kInputButton,
            Type::kColor => FormControlType::kInputColor,
            Type::kFile => FormControlType::kInputFile,
            Type::kHidden => FormControlType::kInputHidden,
            Type::kImage => FormControlType::kInputImage,
            Type::kNumber => FormControlType::kInputNumber,
            Type::kRange => FormControlType::kInputRange,
            Type::kReset => FormControlType::kInputReset,
            Type::kSubmit => FormControlType::kInputSubmit,
            Type::kRadio => FormControlType::kInputRadio,
            Type::kCheckbox => FormControlType::kInputCheckbox,
            Type::kDate => FormControlType::kInputDate,
            Type::kDateTimeLocal => FormControlType::kInputDatetimeLocal,
            Type::kMonth => FormControlType::kInputMonth,
            Type::kTime => FormControlType::kInputTime,
            Type::kWeek => FormControlType::kInputWeek,
            Type::kEmail => FormControlType::kInputEmail,
            Type::kPassword => FormControlType::kInputPassword,
            Type::kSearch => FormControlType::kInputSearch,
            Type::kTelephone => FormControlType::kInputTelephone,
            Type::kURL => FormControlType::kInputUrl,
            Type::kText => FormControlType::kInputText,
        }
    }
    pub fn IsRadioInputType(&self) -> bool {
        self.type_ == Type::kRadio
    }
    pub fn IsCheckboxInputType(&self) -> bool {
        self.type_ == Type::kCheckbox
    }
    pub fn IsBaseCheckableInputType(&self) -> bool {
        self.IsRadioInputType() || self.IsCheckboxInputType()
    }
    pub fn GetElement(&self) -> &HTMLInputElement<'a> {
        &self.element_
    }
    // Source: input_type.cc:321-327.
    pub fn ReadingChecked(&self) {}
    pub fn WillUpdateCheckedness(&self, _checked: bool) {}
    // Source: input_type.cc:937-969. Source dispatch is a typed discriminant,
    // including date/time types that may be supplied by additional subclasses.
    pub fn IsSteppable(&self) -> bool {
        self.type_.IsSteppable()
    }
    pub fn SupportsValidation(&self) -> bool {
        true
    }
    // Source: input_type.cc:364-371.
    pub fn TypeMismatch(&self) -> bool {
        false
    }
    pub fn SupportsRequired(&self) -> bool {
        self.SupportsValidation()
    }
    // Source: input_type.cc:750-776. The source avoids a virtual call here.
    // FileInputType's selected implementation is file_input_type.cc:256-258.
    pub fn CanSetStringValue(&self) -> bool {
        match self.type_ {
            Type::kRadio | Type::kCheckbox | Type::kFile => false,
            Type::kEmail
            | Type::kPassword
            | Type::kSearch
            | Type::kTelephone
            | Type::kURL
            | Type::kText
            | Type::kDate
            | Type::kDateTimeLocal
            | Type::kMonth
            | Type::kTime
            | Type::kWeek
            | Type::kNumber
            | Type::kColor
            | Type::kRange
            | Type::kButton
            | Type::kHidden
            | Type::kImage
            | Type::kReset
            | Type::kSubmit => true,
        }
    }
    // Source: input_type.cc:841-843.
    pub fn ShouldSendChangeEventAfterCheckedChanged(&self) -> bool {
        true
    }
    // Source: input_type.cc:932-934.
    pub fn IsCheckable(&self) -> bool {
        false
    }
    // Source: input_type.cc:1349-1351.
    pub fn SupportsBaseAppearance(&self, _value: BaseAppearanceValue) -> bool {
        false
    }
}

/// The DOM EventQueueScope (scoped_event_queue.h) base InputType and the
/// derived families open over the frame's ScopedEventQueue; dropping it
/// drains the queue.
pub use interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope;

// Source: input_type.cc:1274-1282. The same HTML parser/Decimal owner is used
// for min, value and the default, including range keyboard stepping.
pub fn FindStepBase(
    minimum: &str,
    value: &str,
    default_value: crate::platform::wtf::decimal::Decimal,
    parser: &crate::core::html::parser::html_parser_idioms::NumberTypeParser,
) -> crate::platform::wtf::decimal::Decimal {
    let step_base =
        parser.ParseToDecimalForNumberType(minimum, crate::platform::wtf::decimal::Decimal::Nan());
    if step_base.IsFinite() {
        step_base
    } else {
        parser.ParseToDecimalForNumberType(value, default_value)
    }
}

// Source virtual dispatch: base_button_input_type.cc:91-93;
// base_checkable_input_type.cc:106-108; hidden_input_type.cc:78-80;
// file_input_type.cc:252-254; range_input_type.cc:96-98;
// text_field_input_type.cc:132-134; base_temporal_input_type.cc:63-65;
// color_input_type.cc:97-99; image_input_type.h:41 (BaseButtonInputType).
pub fn ValueModeForType(input_type: Type) -> ValueMode {
    match input_type {
        Type::kButton | Type::kReset | Type::kSubmit | Type::kImage | Type::kHidden => {
            ValueMode::kDefault
        }
        Type::kCheckbox | Type::kRadio => ValueMode::kDefaultOn,
        Type::kFile => ValueMode::kFilename,
        _ => ValueMode::kValue,
    }
}
