// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Borrowed facts used by the style resolver for native controls.
use super::{StateSource, StyleNodeView};
use crate::style_document::ImageFallbackPart;
use crate::values::DateTimeStyleData;
use style_parser::{css_value::ValueRef, property_parser::PropertyParseError};

impl<'a> StyleNodeView<'a> {
    pub fn TextUTF16(self) -> &'a [u16] {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadCharacterDataUTF16Slice(index),
            StateSource::Stored(_, text, _) => text,
            StateSource::Document(..) => &[],
        }
    }

    pub fn BackgroundAttributeImage(self) -> Result<Option<ValueRef>, PropertyParseError> {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadBackgroundAttributeImage(index),
            StateSource::Stored(..) | StateSource::Document(..) => Ok(None),
        }
    }

    pub fn ImageFallbackPart(self) -> Option<ImageFallbackPart> {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadImageFallbackPart(index),
            _ => None,
        }
    }

    pub fn ImageAltText(self) -> foundation::String {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadImageAltTextForStyle(index),
            _ => Default::default(),
        }
    }

    pub fn DateTimeStyleData(self) -> Option<&'a DateTimeStyleData> {
        match self.state {
            StateSource::Live(doc, index) => doc.ReadDateTimeStyleData(index),
            _ => None,
        }
    }

    pub fn HasDisplayLockContext(self) -> bool {
        matches!(self.state, StateSource::Live(doc, index) if doc.ReadDisplayLock(index))
    }

    pub fn SelectIsMultiple(self) -> bool {
        matches!(self.state, StateSource::Live(doc, index) if doc.ReadSelectIsMultiple(index))
    }

    pub fn IsDataList(self) -> bool {
        matches!(self.state, StateSource::Live(doc, index) if doc.ReadIsDataListForStyle(index))
    }

    pub fn HasDuplicateId(self, id: &str) -> Option<bool> {
        match self.state {
            StateSource::Live(doc, index) => {
                Some(doc.ReadTreeScopeContainsMultipleElementsWithId(index, id))
            }
            _ => None,
        }
    }
}
