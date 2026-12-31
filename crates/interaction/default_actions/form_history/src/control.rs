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
/* Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
 * This library is free software under the GNU Library General Public License,
 * version 2 or (at your option) any later version; see Chromium COPYING.LIB.
 */
// Source: input_type_view.cc:235-257, base_checkable_input_type.cc:67-75,
// html_text_area_element.cc:182-189 and file_input_type.cc:116-145.
use crate::{document::FormDocument, files, state::text, StateString, StateVector};
use dom::{DOMFormControlClass as Control, DOMInputType as Input};
use navigation_history::FormStateRestoreError;
use std::sync::Arc;

impl FormDocument {
    pub(super) fn Save(&self, node: u64) -> StateVector {
        let owner = self.frame.Document().borrow();
        let d = owner.GetDocument();
        let Some(i) = d.FindNodeById(node) else {
            return Vec::new();
        };
        if d.IsFormAssociatedCustomElement(i) {
            return d.SaveElementInternalsFormControlState(i);
        }
        match d.FormControlClass(i) {
            Some(Control::Select) => {
                drop(owner);
                self.frame.SaveSelect(node)
            }
            Some(Control::TextArea) if d.HasDirtyControlValue(i) => vec![d.ControlValueUTF16(i)],
            Some(Control::Input) => match d.InputType(i) {
                Some(Input::kRadio | Input::kCheckbox) => {
                    vec![text(if d.ControlChecked(i) { "on" } else { "off" })]
                }
                Some(Input::kFile) => files::SaveFormControlState(
                    &d.InputFiles(i).expect("file list owner"),
                    d.FormControllerDropReferencedFilePaths(),
                ),
                _ => {
                    let value = d.ControlValueUTF16(i);
                    let changed = value.as_ref()
                        != d.InputValueAttributeUTF16(i).as_deref().unwrap_or_default();
                    drop(owner);
                    self.frame.SaveTemporal(node).unwrap_or_else(|| {
                        if changed {
                            vec![value]
                        } else {
                            Vec::new()
                        }
                    })
                }
            },
            _ => Vec::new(),
        }
    }

    pub(super) fn Restore(
        &self,
        node: u64,
        state: &[StateString],
        reader: Option<Arc<dyn fileapi::NativeFileReader>>,
    ) -> Result<(), FormStateRestoreError> {
        let Some(first) = state.first() else {
            return Ok(());
        };
        let document = self.frame.Document();
        let (custom, class, kind) = {
            let owner = document.borrow();
            let d = owner.GetDocument();
            let Some(i) = d.FindNodeById(node) else {
                return Ok(());
            };
            (
                d.IsFormAssociatedCustomElement(i),
                d.FormControlClass(i),
                d.InputType(i),
            )
        };
        if custom {
            let (value, state) =
                dom::Document::DecodeElementInternalsFormControlState(state, reader)?;
            let mut owner = document.borrow_mut();
            let d = owner.GetDocumentMut();
            if let Some(i) = d.FindNodeById(node) {
                d.RestoreElementInternalsFormControlState(i, value, state);
            }
            return Ok(());
        }
        match (class, kind) {
            (Some(Control::Select), _) => self.frame.RestoreSelect(node, state),
            (Some(Control::Input), Some(Input::kFile)) => {
                let reader = reader.ok_or(FormStateRestoreError::NativeFileReaderUnavailable)?;
                if let Some(files) = files::RestoreFormControlState(state, reader)? {
                    let mut owner = document.borrow_mut();
                    let d = owner.GetDocumentMut();
                    if let Some(i) = d.FindNodeById(node) {
                        d.AssignInputFiles(i, files);
                    }
                }
                dom::attribute_lifecycle::DrainAttributeLifecycle(document);
            }
            (Some(Control::Input), Some(Input::kRadio | Input::kCheckbox)) => {
                self.frame.SetChecked(node, first.as_ref() == [111, 110]);
            }
            (Some(Control::Input), _) if self.frame.RestoreTemporal(node, state) => {}
            (Some(Control::Input | Control::TextArea), _) => {
                self.frame.SetValue(node, first.clone())
            }
            _ => {}
        }
        Ok(())
    }
}
