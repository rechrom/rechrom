// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The Style lifecycle's typed failure value. It sits below the engine
//! because `crate::serialization_style_query::SerializationValueError`, the
//! error of StyleResolver::ComputeValue, carries it.
use crate::{
    properties::longhand_dispatch::LonghandApplicationError,
    selector_document::SelectorQueryError,
};
use style_values::CSSPropertyID;
use std::fmt;

#[derive(Debug)]
pub enum DocumentStyleError {
    FontPending,
    DetachedDocument,
    WrongDocument,
    Selector(SelectorQueryError),
    Property {
        node: usize,
        property: CSSPropertyID,
        offset: u32,
        operation: &'static str,
        source_file: &'static str,
        source_line: u32,
    },
    Application {
        node: usize,
        error: LonghandApplicationError,
    },
    CascadeIndexOverflow,
    PropertyRegistration(crate::property_registry::PropertyRegistryError),
    Unsupported(&'static str),
}

impl fmt::Display for DocumentStyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "style update: {self:?}")
    }
}

impl std::error::Error for DocumentStyleError {}

impl From<style_sheet_engine::StyleSheetError> for DocumentStyleError {
    fn from(error: style_sheet_engine::StyleSheetError) -> Self {
        use style_sheet_engine::StyleSheetError;
        match error {
            StyleSheetError::WrongDocument => Self::WrongDocument,
            StyleSheetError::Unsupported(reason) => Self::Unsupported(reason),
        }
    }
}
