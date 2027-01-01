/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights
 * reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_form_element.h:105-112,117,127-134,198,209-210,237,242,269,359-364,372
// Source: third_party/blink/renderer/core/html/forms/html_form_element.cc:527-537,552-590,592-1043,1077-1110,1485-1532
// Source: listed_element.cc:436-510,582-665.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
pub mod base_text_input_type;
pub mod constraint_validation_message;
mod control;
pub mod email_input_type;
pub mod html_select_element;
pub mod input_validation;
pub mod listed_element;
pub mod text_field_input_type;
pub mod url_input_type;

pub use control::{ControlValidation, ControlValidationInput, ValidationPatterns};
pub use listed_element::ValidityState;


use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationRequired {
    PatternEngine,
    FocusGeometry,
    ValidationMessageClient,
    FormValidationEngine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationTarget {
    Control(u64),
    Form(u64),
}

/// One synchronous check. The caller keeps the dispatcher and DOM borrow
/// scopes, including any nested invalid event dispatch.
pub struct FormValidationInput<'a> {
    pub target: ValidationTarget,
    pub report: bool,
    pub frame: &'a dyn IFormValidationFrame,
}

// Kept: ListedElement and HTMLFormElement use the live Document and its
// control owners between dispatches (html_form_element.cc:1497-1532).
pub trait IFormValidationFrame {
    fn ListedElements(&self, form: u64) -> Rc<Vec<u64>>;
    fn IsOwnedByForm(&self, form: u64, control: u64) -> bool;
    fn ShouldCheckValidity(&self, control: u64) -> bool;
    fn IsInvalid(&self, control: u64) -> Result<bool, ValidationRequired>;
    fn DocumentIdentity(&self) -> [u64; 2];
    fn IsConnected(&self, control: u64) -> bool;
    fn DispatchInvalid(&self, control: u64) -> bool;
    fn HideValidationMessage(&self, control: u64) -> Result<(), ValidationRequired>;
    fn ValidationAnchorIsFocusable(&self, control: u64) -> bool;
    fn ShowValidationMessage(&self, control: u64) -> Result<(), ValidationRequired>;
}

// Kept: ListedElement::checkValidity and HTMLFormElement::ValidateInteractively
// are shared by script, native control reports and submission preparation.
pub trait IFormValidationEngine {
    /// Compute the live control flags without dispatching events or writing the DOM.
    fn EvaluateControl(&self, input: ControlValidationInput<'_>)
        -> Result<ControlValidation, ValidationRequired>;
    fn CheckValidity(&self, input: &FormValidationInput<'_>) -> Result<bool, ValidationRequired>;
}

pub struct FormValidationEngine;

enum ControlResult {
    Valid,
    Invalid,
    Unhandled,
}

impl IFormValidationEngine for FormValidationEngine {
    fn EvaluateControl(&self, input: ControlValidationInput<'_>)
        -> Result<ControlValidation, ValidationRequired> {
        self.Evaluate(input)
    }

    fn CheckValidity(&self, input: &FormValidationInput<'_>) -> Result<bool, ValidationRequired> {
        match input.target {
            ValidationTarget::Control(control) => match input.CheckControl(control)? {
                ControlResult::Valid => Ok(true),
                ControlResult::Invalid => Ok(false),
                ControlResult::Unhandled => {
                    input.frame.ShowValidationMessage(control)?;
                    Ok(false)
                }
            },
            ValidationTarget::Form(form) => input.CheckForm(form),
        }
    }
}

impl FormValidationInput<'_> {
    // ListedElement::checkValidity: canceling invalid suppresses the
    // report. The invalid control still contributes to the result.
    fn CheckControl(&self, control: u64) -> Result<ControlResult, ValidationRequired> {
        let frame = self.frame;
        if !frame.IsInvalid(control)? {
            return Ok(ControlResult::Valid);
        }
        let document = frame.DocumentIdentity();
        let canceled = frame.DispatchInvalid(control);
        Ok(
            if self.report
                && !canceled
                && frame.IsConnected(control)
                && frame.DocumentIdentity() == document
            {
                ControlResult::Unhandled
            } else {
                ControlResult::Invalid
            },
        )
    }

    fn CheckForm(&self, form: u64) -> Result<bool, ValidationRequired> {
        let frame = self.frame;
        let mut error = None;
        if self.report {
            for &control in frame.ListedElements(form).iter() {
                if let Err(reason) = frame.HideValidationMessage(control) {
                    error = Some(reason);
                }
            }
        }
        // Hold the DOM collection's snapshot across invalid listeners.
        // Check ownership again after dispatch, as html_form_element.cc:1497-1532 does.
        let elements = frame.ListedElements(form);
        let mut invalid = false;
        let mut unhandled = Vec::new();
        for &control in elements.iter() {
            if !frame.IsOwnedByForm(form, control) || !frame.ShouldCheckValidity(control) {
                continue;
            }
            match self.CheckControl(control) {
                Ok(ControlResult::Valid) => continue,
                Ok(ControlResult::Unhandled) => unhandled.push(control),
                Ok(ControlResult::Invalid) => {}
                Err(reason) => error = Some(reason),
            }
            if frame.IsOwnedByForm(form, control) {
                invalid = true;
            }
        }
        if invalid {
            for control in unhandled {
                if frame.ValidationAnchorIsFocusable(control) {
                    frame.ShowValidationMessage(control)?;
                    break;
                }
            }
        }
        error.map_or(Ok(!invalid), Err)
    }
}
