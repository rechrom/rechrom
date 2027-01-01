/**
 * Copyright (C) 2011 Nokia Inc.  All rights reserved.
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
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// core/layout/layout_quote.cc:91-156.
use foundation::{DynamicTo, String};
use layout_base::{
    layout_quote::{LayoutQuote, QuoteType},
    layout_text_fragment::LayoutTextFragment,
};

fn ComputeText(quote: &LayoutQuote) -> String {
    let depth = quote.GetDepth();
    let open = match quote.Quote() {
        QuoteType::kNoOpen | QuoteType::kNoClose => return String::from(""),
        QuoteType::kOpen => true,
        QuoteType::kClose => false,
    };
    let style = quote.StyleRef();
    let custom = style.Quotes();
    if !custom.IsNull() {
        return if open {
            custom.GetOpenQuote(depth)
        } else {
            custom.GetCloseQuote(depth - 1)
        };
    }
    if !open && depth == 0 {
        return String::from("");
    }
    // The ICU pairs contain one UTF-16 unit per delimiter. Use the
    // alternate pair for every nesting level after the first.
    let pairs = style
        .GetFontDescription()
        .LocaleOrDefault()
        .QuoteDelimiters();
    let level = if open { depth } else { depth - 1 };
    let index = 2 * usize::from(level > 0) + usize::from(!open);
    String::from_utf16(&pairs[index..=index])
}

// The selected inline package owns the fragment. Reuse its content string
// when the initial style and the assigned depth yield the same text.
pub(super) fn UpdateText(quote: &mut LayoutQuote) {
    let text = ComputeText(quote);
    let style = quote.Style();
    let mut child = quote.SlowLastChild();
    if let Some(object) = unsafe { child.as_ref() } {
        let mut fragment_style = style;
        if object.IsLayoutTextCombine() {
            fragment_style = object.Style();
            child = object.SlowFirstChild();
        }
        let fragment = DynamicTo::<LayoutTextFragment>(child) as *mut LayoutTextFragment;
        let fragment = unsafe { fragment.as_mut() }.expect("quote owns an anonymous text fragment");
        if *fragment.ContentString() != text {
            fragment.SetStyle(fragment_style);
            fragment.SetContentString(&text);
        }
        return;
    }
    let fragment = LayoutTextFragment::Create(None, &text, 0, text.length() as i32);
    unsafe {
        (*fragment).SetInputOwnerForAnonymous(quote);
        (*fragment).SetStyle(style);
    }
    quote.AddChildDefault(fragment.cast());
}
