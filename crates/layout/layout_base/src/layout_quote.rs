/*
 * Copyright (C) 2011 Nokia Inc. All rights reserved.
 * Copyright (C) 2012 Google Inc. All rights reserved.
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
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/layout/layout_quote.h:40-121 and layout_quote.cc:39-57.
#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use crate::internal::layout_inline::LayoutInline;
use foundation::{Traceable, Visitor};
pub use layout_style::style::computed_style_constants::QuoteType;

/// Page margin quotes are anonymous. Their owner is the margin block,
/// so they have neither an owning DOM pseudo nor a containment scope.
#[repr(C)]
pub struct LayoutQuote {
    inline_: LayoutInline,
    kind_: QuoteType,
    depth_: i32,
}

const _: () = assert!(std::mem::offset_of!(LayoutQuote, inline_) == 0);

impl Deref for LayoutQuote {
    type Target = LayoutInline;
    fn deref(&self) -> &Self::Target {
        &self.inline_
    }
}

impl DerefMut for LayoutQuote {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inline_
    }
}

impl Traceable for LayoutQuote {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.inline_.Trace(visitor);
    }
}

impl LayoutQuote {
    pub fn new(kind: QuoteType) -> Self {
        let mut inline = LayoutInline::new(None);
        inline.SetIsQuote();
        Self {
            inline_: inline,
            kind_: kind,
            depth_: 0,
        }
    }

    pub fn Quote(&self) -> QuoteType {
        self.kind_
    }

    pub fn GetDepth(&self) -> i32 {
        self.depth_
    }

    pub fn SetDepth(&mut self, depth: i32) {
        debug_assert!(depth >= 0);
        self.depth_ = depth;
    }

    pub fn GetNextDepth(&self) -> i32 {
        match self.kind_ {
            QuoteType::kOpen | QuoteType::kNoOpen => self.depth_ + 1,
            QuoteType::kClose | QuoteType::kNoClose => (self.depth_ - 1).max(0),
        }
    }

    pub fn UpdateText(&mut self) {
        self.CheckIsNotDestroyed();
        let factories = unsafe { &*self.FactorySet() };
        factories.Inline().UpdateQuoteText(self);
    }
}
