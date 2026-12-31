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
// Source: html_input_element.cc:1128-1131, input_type.cc:270-287,
// base_checkable_input_type.cc:77-80, submit_input_type.cc:55-58,
// hidden_input_type.cc:90-105, image_input_type.cc:58-71,
// file_input_type.cc:147-158, base_text_input_type.cc:150-152.
use crate::{control::EqualsAscii, FormData, FormDataError, FormDataInput};
use dom::persistent_document::DOMInputType as Kind;
use fileapi::{File, FileList};
use std::sync::Arc;

impl FormDataInput<'_> {
    pub(super) fn AppendInput(
        &self,
        control: u64,
        i: usize,
        name: &[u16],
        data: &mut FormData,
    ) -> Result<(), FormDataError> {
        let d = self.document;
        let kind = d.InputType(i).expect("native input type");
        let activated = self.submitter == Some(control);
        match kind {
            Kind::kImage => {
                if activated {
                    let point = self
                        .frame
                        .ImageCoordinates(control)
                        .ok_or(FormDataError::NeedsImageCoordinates { control })?;
                    AppendImage(data, name, point);
                }
            }
            _ if name.is_empty() => {}
            Kind::kFile => {
                let files = d
                    .InputFiles(i)
                    .ok_or(FormDataError::NeedsFileList { control })?;
                AppendFiles(data, name, &files);
            }
            Kind::kButton | Kind::kReset => {}
            Kind::kCheckbox | Kind::kRadio => {
                if d.ControlChecked(i) {
                    data.AppendFromElement(name, &d.ControlValueUTF16(i));
                }
            }
            Kind::kSubmit => {
                self.Direction(i, data);
                if activated {
                    data.AppendFromElement(name, &d.InputValueOrDefaultLabelUTF16(i));
                }
            }
            Kind::kHidden if EqualsAscii(name, b"_charset_") => {
                data.AppendString(String::from_utf16_lossy(name), data.EncodingName());
            }
            _ => {
                data.AppendFromElement(name, &d.ControlValueUTF16(i));
                if matches!(
                    kind,
                    Kind::kText
                        | Kind::kSearch
                        | Kind::kTelephone
                        | Kind::kURL
                        | Kind::kEmail
                        | Kind::kPassword
                        | Kind::kHidden
                ) {
                    self.Direction(i, data);
                }
            }
        }
        Ok(())
    }
}

fn AppendImage(data: &mut FormData, name: &[u16], (x, y): (i32, i32)) {
    let mut key = String::from_utf16_lossy(name);
    if !key.is_empty() {
        key.push('.');
    }
    data.AppendString(format!("{key}x"), x.to_string());
    key.push('y');
    data.AppendString(key, y.to_string());
}

fn AppendFiles(data: &mut FormData, name: &[u16], files: &FileList) {
    if files.length() == 0 {
        data.AppendFileFromElement(
            name,
            File::Create(
                String::new(),
                "application/octet-stream".into(),
                File::NowMilliseconds(),
                Arc::from([]),
            ),
        );
    } else {
        for index in 0..files.length() {
            data.AppendFileFromElement(name, files.item(index).expect("canonical FileList entry"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileapi::form_data::EntryValue;

    #[test]
    fn image_entries_use_bare_or_prefixed_coordinates_in_order() {
        let mut data = FormData::default();
        AppendImage(&mut data, &[], (7, 11));
        AppendImage(&mut data, &[97], (9, 15));
        assert_eq!(data.EncodeFormData(false), b"x=7&y=11&a.x=9&a.y=15");
    }

    #[test]
    fn file_entries_preserve_backing_and_empty_selection_is_an_empty_file() {
        let files = FileList::default();
        let name = [117, 112, 108, 111, 97, 100];
        let mut empty = FormData::default();
        AppendFiles(&mut empty, &name, &files);
        let EntryValue::File(file) = empty.Get("upload").unwrap() else {
            panic!("expected File");
        };
        assert_eq!(file.name(), "");
        assert_eq!(file.type_(), "application/octet-stream");
        assert_eq!(file.TrySize().unwrap(), 0);
        let selected = File::Create(
            "report.bin".into(),
            "application/octet-stream".into(),
            1,
            Arc::from([1, 2, 3]),
        );
        files.Append(selected.clone());
        let mut data = FormData::default();
        AppendFiles(&mut data, &name, &files);
        let EntryValue::File(file) = data.Get("upload").unwrap() else {
            panic!("expected File");
        };
        assert!(Arc::ptr_eq(&selected, &file));
    }
}
