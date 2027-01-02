// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Style and layout access for the staging document (serialization.cc:783-824).
use super::selection_markup::{FragmentError, MarkupWriter};
use dom::DOM;
use std::{cell::RefCell, rc::Weak};

/// The embedding assembles the ordinary engines for this one staging Document.
/// A session is discarded after the stabilization loop, including error exits.
// Kept: upward facet, serialization.cc:783-824 builds the staging Document's LocalFrameView and runs Style and Layout on it; impl in browser.
pub trait MarkupSanitizationHost {
    fn CreateLifecycle(&self, document: Weak<RefCell<DOM>>) -> Box<dyn MarkupSanitizationLifecycle>;
}
// Kept: upward facet, the staging Document lifecycle MarkupSanitizationHost creates (serialization.cc:783-824); impl in browser.
pub trait MarkupSanitizationLifecycle {
    /// UpdateStyleAndLayout(kEditing), then lend the clean staging view.
    fn WithMarkupView(
        &mut self,
        write: &MarkupWriter<'_, FragmentError>,
    ) -> Result<Vec<u16>, FragmentError>;
    fn Shutdown(&mut self);
}
