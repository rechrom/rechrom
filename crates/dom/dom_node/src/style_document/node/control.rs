// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink Element::CustomStyleForLayoutObject and display-lock adjustment.
//! These are operations on the element already selected by Query.
use super::{StateSource, StyleNodeView};
use crate::persistent_document::{DateTimeCustomStyleError, DateTimeCustomStyleTextMetrics};
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use style_parser::{css_value::ValueRef, property_parser::PropertyParseError};

impl<'a> StyleNodeView<'a> {
    pub fn TextUTF16(self) -> &'a [u16] {
        match self.state {
            StateSource::Live(doc, index) => doc.CharacterDataUTF16Slice(index),
            StateSource::Stored(_, text, _) => text,
            StateSource::Document(..) => &[],
        }
    }

    pub fn BackgroundAttributeImage(self) -> Result<Option<ValueRef>, PropertyParseError> {
        match self.state {
            StateSource::Live(doc, index) => doc.BackgroundAttributeImage(index),
            StateSource::Stored(..) | StateSource::Document(..) => Ok(None),
        }
    }

    pub fn SelectPickerShouldStoreComputedStyle(self, style: &ComputedStyle) -> bool {
        matches!(self.state, StateSource::Live(doc, index) if doc.SelectPickerShouldStoreComputedStyle(index,style) == Some(true))
    }

    pub fn AdjustControlStyle(
        self,
        style: Persistent<ComputedStyle>,
        metrics: Option<&dyn DateTimeCustomStyleTextMetrics>,
        device_pixel_ratio: f32,
    ) -> Result<Persistent<ComputedStyle>, DateTimeCustomStyleError> {
        let StateSource::Live(doc, index) = self.state else {
            return Ok(style);
        };
        let style = doc.AdjustInputImageStyle(index, style);
        if let Some(metrics) = metrics {
            if let Some(custom) = doc.DateTimeEditCustomStyle(
                index,
                unsafe { &*style.Get() },
                metrics,
                device_pixel_ratio,
            )? {
                return Ok(custom);
            }
        }
        Ok(style)
    }

    pub fn AdjustStyleForDisplayLock(
        self,
        style: Persistent<ComputedStyle>,
        has_scroller_ancestor: bool,
    ) -> Persistent<ComputedStyle> {
        match self.state {
            StateSource::Live(doc, index) => {
                doc.AdjustStyleForDisplayLock(index, style, has_scroller_ancestor)
            }
            StateSource::Stored(..) | StateSource::Document(..) => style,
        }
    }
}

impl<'a> StyleNodeView<'a> {
    pub fn FocusedElements(self) -> impl Iterator<Item = usize> + 'a {
        let doc = match self.state {
            StateSource::Live(doc, index) if index == doc.Root() => Some(doc),
            _ => None,
        };
        doc.into_iter()
            .flat_map(crate::Document::FocusedUserActionElements)
    }

    pub fn SVGInstances(self) -> impl Iterator<Item = usize> + 'a {
        let doc = match self.state {
            StateSource::Live(doc, index) if index == doc.Root() => Some(doc),
            _ => None,
        };
        doc.into_iter()
            .flat_map(crate::Document::SVGInstanceElements)
    }

    pub fn HasDuplicateId(self, id: &str) -> Option<bool> {
        match self.state {
            StateSource::Live(doc, index) => {
                Some(doc.TreeScopeContainsMultipleElementsWithId(index, id))
            }
            _ => None,
        }
    }
}
