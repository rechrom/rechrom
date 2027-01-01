// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/css/page_margins_style.h:15-55.
//! Computed page styles for one print layout. The selected resolver borrows
//! the active rule sets and inherited style for the duration of the call.
use super::{computed_style::ComputedStyle, counter_style::CounterStyle};
use foundation::{AtomicString, Persistent};

/// Physical page positions, independent of the document's writing mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageMarginSlot {
    TopLeft,
    TopCenter,
    TopRight,
    RightTop,
    RightMiddle,
    RightBottom,
    BottomLeft,
    BottomCenter,
    BottomRight,
    LeftTop,
    LeftMiddle,
    LeftBottom,
    TopLeftCorner,
    TopRightCorner,
    BottomRightCorner,
    BottomLeftCorner,
}

#[derive(Default)]
pub struct PageMarginsStyle {
    entries: [Option<Persistent<ComputedStyle>>; 16],
}

impl PageMarginsStyle {
    pub fn Set(&mut self, slot: PageMarginSlot, style: Persistent<ComputedStyle>) {
        self.entries[slot as usize] = Some(style);
    }

    pub fn Get(&self, slot: PageMarginSlot) -> Option<&ComputedStyle> {
        self.entries[slot as usize]
            .as_ref()
            .map(|s| unsafe { &*s.Get() })
    }
}

/// Blink core/css/resolver/style_resolver.cc:2182-2270. The caller supplies
/// the zero-based page index and the name resolved from the content.
pub trait IPageStyleResolver {
    fn StyleForPage(&self, index: usize, name: &AtomicString) -> Persistent<ComputedStyle>;

    /// Author definitions in the document scope of this print pass. A host
    /// without author sheets leaves predefined numbering to CounterContentData.
    fn FindCounterStyle(&self, _name: &AtomicString) -> Option<Persistent<CounterStyle>> {
        None
    }

    /// Transfer the fetched image sources observed during this print pass.
    /// The document publishes them once the layout lease has ended.
    fn TakePageImageSources(&mut self) -> Vec<std::string::String> {
        Vec::new()
    }

    /// Resolve margin boxes only for the accepted page and inherit its style.
    fn StyleForPageMargins(
        &self,
        index: usize,
        name: &AtomicString,
        page: &Persistent<ComputedStyle>,
    ) -> PageMarginsStyle;
}
