// Copyright 2023 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/public/mojom/forms/form_control_type.mojom:1-47
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum FormControlType {
    kButtonButton,
    kButtonSubmit,
    kButtonReset,
    kButtonPopover,
    kFieldset,
    kInputButton,
    kInputCheckbox,
    kInputColor,
    kInputDate,
    kInputDatetimeLocal,
    kInputEmail,
    kInputFile,
    kInputHidden,
    kInputImage,
    kInputMonth,
    kInputNumber,
    kInputPassword,
    kInputRadio,
    kInputRange,
    kInputReset,
    kInputSearch,
    kInputSubmit,
    kInputTelephone,
    kInputText,
    kInputTime,
    kInputUrl,
    kInputWeek,
    kOutput,
    kSelectOne,
    kSelectMultiple,
    kTextArea,
}

// Source: input_type.h:61-98. Numeric identity follows
// public/mojom/forms/form_control_type.mojom:18-39.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Type {
    kButton = FormControlType::kInputButton as i32,
    kColor = FormControlType::kInputColor as i32,
    kFile = FormControlType::kInputFile as i32,
    kHidden = FormControlType::kInputHidden as i32,
    kImage = FormControlType::kInputImage as i32,
    kNumber = FormControlType::kInputNumber as i32,
    kRange = FormControlType::kInputRange as i32,
    kReset = FormControlType::kInputReset as i32,
    kSubmit = FormControlType::kInputSubmit as i32,
    kRadio = FormControlType::kInputRadio as i32,
    kCheckbox = FormControlType::kInputCheckbox as i32,
    kDate = FormControlType::kInputDate as i32,
    kDateTimeLocal = FormControlType::kInputDatetimeLocal as i32,
    kMonth = FormControlType::kInputMonth as i32,
    kTime = FormControlType::kInputTime as i32,
    kWeek = FormControlType::kInputWeek as i32,
    kEmail = FormControlType::kInputEmail as i32,
    kPassword = FormControlType::kInputPassword as i32,
    kSearch = FormControlType::kInputSearch as i32,
    kTelephone = FormControlType::kInputTelephone as i32,
    kURL = FormControlType::kInputUrl as i32,
    kText = FormControlType::kInputText as i32,
}

impl Type {
    // Source: input_type.cc:937-966. Chromium deliberately uses this typed
    // switch rather than virtual dispatch for its hot step capability query.
    pub fn IsSteppable(self) -> bool {
        matches!(
            self,
            Self::kDate
                | Self::kDateTimeLocal
                | Self::kMonth
                | Self::kTime
                | Self::kWeek
                | Self::kNumber
                | Self::kRange
        )
    }
}

pub fn SourceType(input_type: dom::persistent_document::DOMInputType) -> Type {
    use dom::persistent_document::DOMInputType as D;
    match input_type {
        D::kButton => Type::kButton,
        D::kColor => Type::kColor,
        D::kFile => Type::kFile,
        D::kHidden => Type::kHidden,
        D::kImage => Type::kImage,
        D::kNumber => Type::kNumber,
        D::kRange => Type::kRange,
        D::kReset => Type::kReset,
        D::kSubmit => Type::kSubmit,
        D::kRadio => Type::kRadio,
        D::kCheckbox => Type::kCheckbox,
        D::kDate => Type::kDate,
        D::kDateTimeLocal => Type::kDateTimeLocal,
        D::kMonth => Type::kMonth,
        D::kTime => Type::kTime,
        D::kWeek => Type::kWeek,
        D::kEmail => Type::kEmail,
        D::kPassword => Type::kPassword,
        D::kSearch => Type::kSearch,
        D::kTelephone => Type::kTelephone,
        D::kURL => Type::kURL,
        D::kText => Type::kText,
    }
}

pub fn IsTemporal(kind: dom::DOMInputType) -> bool {
    matches!(
        kind,
        dom::DOMInputType::kDate
            | dom::DOMInputType::kDateTimeLocal
            | dom::DOMInputType::kMonth
            | dom::DOMInputType::kTime
            | dom::DOMInputType::kWeek
    )
}
