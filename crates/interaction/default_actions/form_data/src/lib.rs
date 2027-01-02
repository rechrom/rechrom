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
// Source: third_party/blink/renderer/core/html/forms/html_form_element.cc:1045-1074
//! Build an ordered entry list from the current controls of one form.
//! The caller releases its Document borrow before dispatching formdata.
#![allow(non_snake_case)]

mod control;
mod encoding;
mod input;

use dom::persistent_document::DOMInputType;
use dom::{DOMFormControlClass, Document};
pub use fileapi::form_data::FormData;
use std::rc::Rc;

/// Available only during construction. The submitter is local to this
/// transaction, including when two forms are constructed on the same Page.
pub struct FormDataInput<'a> {
    pub form: u64,
    pub submitter: Option<u64>,
    pub encoding: &'a str,
    pub document: &'a Document,
    pub controls: &'a [u64],
    pub frame: &'a dyn IFormDataFrame,
}

/// No partially constructed list escapes when a required value is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormDataError {
    NeedsLayout { control: u64 },
    NeedsFileList { control: u64 },
    NeedsImageCoordinates { control: u64 },
}

// Kept: HTMLTextAreaElement::AppendToFormData needs current editing geometry
// and ImageInputType::AppendToFormData needs the activation's click location.
pub trait IFormDataFrame {
    fn LayoutIsCurrent(&self) -> bool;
    fn HardWrappedValue(&self, editor: u64) -> Option<Rc<[u16]>>;
    fn ImageCoordinates(&self, control: u64) -> Option<(i32, i32)>;
}

// Kept: HTMLFormElement::ConstructEntryList (html_form_element.cc:1045-1074)
// is shared by FormData::Create, submission and POST navigation.
pub trait IFormDataEngine {
    fn Construct(&self, input: &FormDataInput<'_>) -> Result<FormData, FormDataError>;
}

pub struct FormDataEngine;

impl IFormDataEngine for FormDataEngine {
    fn Construct(&self, input: &FormDataInput<'_>) -> Result<FormData, FormDataError> {
        let d = input.document;
        // Preflight before creating files or reading click coordinates. The
        // frame can release layout and retry against a fresh control list.
        for &control in input.controls {
            let Some(i) = d.FindNodeById(control) else {
                continue;
            };
            if d.FormControlClass(i) == Some(DOMFormControlClass::TextArea)
                && !d.IsDisabledFormControl(i)
                && d.Node(i)
                    .AttributeValueUTF16Slice("name")
                    .is_some_and(|name| !name.is_empty())
            {
                if !input.frame.LayoutIsCurrent() {
                    return Err(FormDataError::NeedsLayout { control });
                }
                break;
            }
        }
        let mut data = encoding::EntryList(input.encoding);
        for &control in input.controls {
            let Some(i) = d.FindNodeById(control) else {
                continue;
            };
            if !d.IsDisabledFormControl(i) {
                input.Append(control, i, &mut data)?;
            }
            // Blink checks password presence independently of successful controls.
            if d.InputType(i) == Some(DOMInputType::kPassword) && !d.ControlValueUTF16(i).is_empty()
            {
                data.SetContainsPasswordData(true);
            }
        }
        Ok(data)
    }
}
