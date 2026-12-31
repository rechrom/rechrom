/*
 * Copyright (C) 2010 Nokia Corporation and/or its subsidiary(-ies).
 * Copyright (C) 2009, 2011 Apple Inc. All rights reserved.
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2009 Torch Mobile Inc. All rights reserved.
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2010 Apple Inc. All rights reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 * Copyright (C) 2007 Samuel Weinig (sam@webkit.org)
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
// Source: html_button_element.cc:295-302, html_select_element.cc:1328-1338,
// html_text_area_element.cc:325-328,363-377 and listed_element.h:92.
use crate::{FormData, FormDataError, FormDataInput};
use dom::{DOMButtonType, DOMFormControlClass as Control};

pub(super) fn EqualsAscii(value: &[u16], token: &[u8]) -> bool {
    value.len() == token.len()
        && value
            .iter()
            .zip(token)
            .all(|(&unit, &byte)| unit <= 127 && (unit as u8).eq_ignore_ascii_case(&byte))
}

impl FormDataInput<'_> {
    pub(super) fn Append(
        &self,
        control: u64,
        i: usize,
        data: &mut FormData,
    ) -> Result<(), FormDataError> {
        let d = self.document;
        if d.IsFormAssociatedCustomElement(i) {
            d.AppendElementInternalsToFormData(i, data);
            return Ok(());
        }
        let element = d.Node(i);
        let name = element.AttributeValueUTF16Slice("name").unwrap_or_default();
        match d.FormControlClass(i) {
            // Image submitters contribute coordinates even without a name.
            Some(Control::Input) => self.AppendInput(control, i, name, data)?,
            _ if name.is_empty() => {}
            Some(Control::Button) => {
                if self.submitter == Some(control)
                    && element.ButtonType() == Some(DOMButtonType::kSubmit)
                {
                    data.AppendFromElement(
                        name,
                        element
                            .AttributeValueUTF16Slice("value")
                            .unwrap_or_default(),
                    );
                }
            }
            Some(Control::Select) => {
                for &id in d.SelectCollection(i).OptionNodeIds().iter() {
                    let Some(option) = d.FindNodeById(id) else {
                        continue;
                    };
                    if d.OptionSelected(option) && !d.IsDisabledFormControl(option) {
                        data.AppendFromElement(name, &d.OptionValueUTF16(option));
                    }
                }
            }
            Some(Control::TextArea) => {
                let wrap = element.AttributeValueUTF16Slice("wrap").unwrap_or_default();
                let hard = [b"hard".as_slice(), b"physical", b"on"]
                    .iter()
                    .any(|token| EqualsAscii(wrap, token));
                let text = if hard {
                    d.TextControlInnerEditorElement(i)
                        .and_then(|editor| self.frame.HardWrappedValue(d.Node(editor).Id()))
                        .unwrap_or_else(|| d.ControlValueUTF16(i))
                } else {
                    d.ControlValueUTF16(i)
                };
                data.AppendFromElement(name, &text);
                self.Direction(i, data);
            }
            Some(Control::Fieldset | Control::Output | Control::Object) | None => {}
        }
        Ok(())
    }

    pub(super) fn Direction(&self, i: usize, data: &mut FormData) {
        let d = self.document;
        if let Some(name) = d.Node(i).AttributeValueUTF16Slice("dirname") {
            data.AppendFromElement(name, &d.TextControlDirectionForFormData(i));
        }
    }
}
