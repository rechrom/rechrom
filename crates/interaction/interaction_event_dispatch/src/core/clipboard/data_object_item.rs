/*
 * Copyright (C) 2011 Google Inc. All rights reserved.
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
// Source: data_object_item.h:49-56,64-72,83-94,113-124;
// data_object_item.cc:47-61,77-112,127-132,146-169,199-203,253-255.
// Internal and clipboard source branches retain their original data owners;
// filesystem admission remains with that owner.
use crate::core::fileapi::file::File;
use std::{rc::Rc, sync::Arc};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    kStringKind,
    kFileKind,
}
enum ItemData {
    String(foundation::String),
    File(Arc<File>),
    SharedBuffer(Arc<DragDataFile>),
}
pub struct DataObjectItem {
    type_: String,
    data_: ItemData,
    title_: Option<String>,
    base_url_: Option<String>,
    file_system_id_: String,
}
impl DataObjectItem {
    // Host strings are UTF-8. Blink’s char* constructor reads bytes as Latin-1.
    pub fn CreateFromString(content_type: &str, data: &str) -> Rc<Self> {
        Rc::new(Self {
            type_: content_type.into(),
            data_: ItemData::String(foundation::String::FromUtf8(data.as_bytes())),
            title_: None,
            base_url_: None,
            file_system_id_: String::new(),
        })
    }
    pub fn CreateFromStringUTF16(content_type: &str, data: &[u16]) -> Rc<Self> {
        Rc::new(Self {
            type_: content_type.into(),
            data_: ItemData::String(foundation::String::from_utf16(data)),
            title_: None,
            base_url_: None,
            file_system_id_: String::new(),
        })
    }
    pub fn CreateFromFile(file: Arc<File>) -> Rc<Self> {
        Rc::new(Self {
            type_: file.type_().into(),
            data_: ItemData::File(file),
            title_: None,
            base_url_: None,
            file_system_id_: String::new(),
        })
    }
    // Source data_object_item.cc:64-75. Identity belongs to this same item.
    pub fn CreateFromFileWithFileSystemId(file: Arc<File>, file_system_id: String) -> Rc<Self> {
        Rc::new(Self {
            type_: file.type_().into(),
            data_: ItemData::File(file),
            title_: None,
            base_url_: None,
            file_system_id_: file_system_id,
        })
    }
    pub fn IsFilename(&self) -> bool {
        matches!(self.data_, ItemData::File(_))
    }
    pub fn HasFileSystemId(&self) -> bool {
        self.Kind() == ItemKind::kFileKind && !self.file_system_id_.is_empty()
    }
    pub fn FileSystemId(&self) -> &str {
        &self.file_system_id_
    }
    pub fn CreateFromURL(url: &str, title: &str) -> Rc<Self> {
        Rc::new(Self {
            type_: "text/uri-list".into(),
            data_: ItemData::String(foundation::String::FromUtf8(url.as_bytes())),
            title_: Some(title.into()),
            base_url_: None,
            file_system_id_: String::new(),
        })
    }
    pub fn CreateFromHTML(html: &str, base_url: &str) -> Rc<Self> {
        Rc::new(Self {
            type_: "text/html".into(),
            data_: ItemData::String(foundation::String::FromUtf8(html.as_bytes())),
            title_: None,
            base_url_: Some(base_url.into()),
            file_system_id_: String::new(),
        })
    }
    pub fn CreateFromHTMLUTF16(html: &[u16], base_url: &str) -> Rc<Self> {
        Rc::new(Self {
            type_: "text/html".into(),
            data_: ItemData::String(foundation::String::from_utf16(html)),
            title_: None,
            base_url_: Some(base_url.into()),
            file_system_id_: String::new(),
        })
    }
    pub fn CreateFromFileSharedBuffer(file: Arc<DragDataFile>) -> Rc<Self> {
        Rc::new(Self {
            type_: super::mime_type_registry::GetWellKnownMIMETypeForExtension(
                &file.filename_extension,
            )
            .into(),
            data_: ItemData::SharedBuffer(file),
            title_: None,
            base_url_: None,
            file_system_id_: String::new(),
        })
    }
    pub fn Kind(&self) -> ItemKind {
        match &self.data_ {
            ItemData::String(_) => ItemKind::kStringKind,
            _ => ItemKind::kFileKind,
        }
    }
    pub fn GetType(&self) -> &str {
        &self.type_
    }
    pub fn GetAsString(&self) -> foundation::String {
        match &self.data_ {
            ItemData::String(data) => data.clone(),
            _ => unreachable!("GetAsString requires a string item"),
        }
    }
    pub fn GetAsFile(&self) -> Option<Arc<File>> {
        match &self.data_ {
            ItemData::String(_) => None,
            ItemData::File(file) => Some(file.clone()),
            ItemData::SharedBuffer(file) => {
                if !file.is_image_accessible {
                    return None;
                }
                Some(File::Create(
                    file.filename.clone(),
                    self.type_.clone(),
                    File::NowMilliseconds(),
                    file.bytes.clone(),
                ))
            }
        }
    }
    pub fn Title(&self) -> Option<&str> {
        match &self.data_ {
            ItemData::SharedBuffer(file) => Some(&file.content_disposition),
            _ => self.title_.as_deref(),
        }
    }
    pub fn BaseURL(&self) -> Option<&str> {
        match &self.data_ {
            ItemData::SharedBuffer(file) => Some(&file.source_url),
            _ => self.base_url_.as_deref(),
        }
    }
    // Source: data_object_item.cc:253-255, Trace(file_). Do not call
    // GetAsFile for tracing: shared-buffer items create a new File on each call.
    pub fn FileReference(&self) -> Option<Arc<File>> {
        match &self.data_ {
            ItemData::File(file) => Some(file.clone()),
            _ => None,
        }
    }
    pub fn GetSharedBuffer(&self) -> Option<Arc<DragDataFile>> {
        match &self.data_ {
            ItemData::SharedBuffer(file) => Some(file.clone()),
            _ => None,
        }
    }
}

// Source: data_object_item.cc:96-112,146-169. These shared-buffer fields
// and decoded filename feed the canonical item owner, never DataTransfer state.
// The value lives in the output leaf with the rest of WebDragData, so the
// upward ChromeClient::StartDragging (next to FrameView) can name it.
pub use interaction_output::core::clipboard::web_drag_data::DragDataFile;
