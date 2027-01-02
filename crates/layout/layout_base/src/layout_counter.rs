/*
 * Copyright (C) 2004 Allan Sandfeld Jensen (kde@carewolf.com)
 * Copyright (C) 2006, 2007 Apple Inc. All rights reserved.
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

// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/layout_counter.cc:53-156.
#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use crate::internal::layout_object::LayoutObject;
use crate::internal::layout_object_factory_set::CounterCreation;
use crate::internal::layout_text::LayoutText;
use crate::internal::layout_view::LayoutView;
use crate::layout_engine::document_lease::CounterStyleForPage;
use foundation::{
    g_null_atom, keywords, AtomicString, DowncastFrom, DynamicTo, Member, String, Traceable,
    Vector, Visitor,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::content_data::CounterContentData;
use layout_style::style::forward::CounterStyle;

// cpp: layoutng_inline/layout_counter.h:38-38,83-84
#[repr(C)]
pub struct LayoutCounter {
    text_: LayoutText,
    counter_: Member<CounterContentData>,
    // Anonymous page roots have no parent chain back to the LayoutView.
    view_: Member<LayoutView>,
}

const _: () = assert!(std::mem::offset_of!(LayoutCounter, text_) == 0);

impl Deref for LayoutCounter {
    type Target = LayoutText;
    fn deref(&self) -> &Self::Target {
        &self.text_
    }
}
impl DerefMut for LayoutCounter {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.text_
    }
}

// cpp: layoutng_inline/layout_counter.h:86-91
impl DowncastFrom<LayoutObject> for LayoutCounter {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsCounter()
    }
}

impl Traceable for LayoutCounter {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.counter_);
        visitor.Trace(&self.view_);
        self.text_.Trace(visitor);
    }
}

impl LayoutCounter {
    pub fn new(input: CounterCreation<'_>) -> Self {
        let mut text = LayoutText::new(None, String::from(""));
        text.is_counter_ = true;
        input.view.AddLayoutCounter();
        Self {
            text_: text,
            counter_: Member::from_ptr(std::ptr::from_ref(input.content).cast_mut()),
            view_: Member::from_ptr(std::ptr::from_ref(input.view).cast_mut()),
        }
    }

    pub fn Identifier(&self) -> &AtomicString {
        self.CheckIsNotDestroyed();
        unsafe { &*self.counter_.Get() }.Identifier()
    }

    // counter() takes the innermost value. counters() joins the stack
    // in outermost-first order, including when the separator is empty.
    pub fn GenerateCounterText(
        values: Vector<i32>,
        style: Option<&CounterStyle>,
        separator: &AtomicString,
    ) -> String {
        let Some(style) = style else {
            return String::from("");
        };
        let mut iter = values.into_iter();
        let first = iter.next().expect("counter lookup returns at least zero");
        let mut text = style.GenerateRepresentation(first, icu_break::count_graphemes);
        if !separator.IsNull() {
            let separator = separator.Utf8();
            for value in iter {
                text = format!("{}{separator}{text}", style.GenerateRepresentation(value, icu_break::count_graphemes));
            }
        }
        String::from(text)
    }

    pub fn UpdateCounter(&mut self, values: Vector<i32>) {
        self.SetCounterText(values, |name, _| CounterStyleForPage(name));
    }

    // core/layout/layout_counter.cc:99-112. Document content and page
    // margins use different scopes, including during a single print pass.
    pub(crate) fn SetCounterText(
        &mut self,
        values: Vector<i32>,
        lookup: impl FnOnce(
            &AtomicString,
            Option<&style_values::TreeScope>,
        ) -> Option<foundation::Persistent<CounterStyle>>,
    ) -> bool {
        self.CheckIsNotDestroyed();
        let data = unsafe { &*self.counter_.Get() };
        let text = data.ResolveCounterStyle(
            |name| lookup(name, unsafe { data.GetTreeScope().as_ref() }),
            |style| Self::GenerateCounterText(values, style, data.Separator()),
        );
        let changed = self.text_.TransformedText() != &text;
        self.text_.SetTextIfNeeded(text);
        changed
    }

    // cpp: layoutng_inline/layout_counter.cc:12-17
    pub fn IsDirectionalSymbolMarker(&self) -> bool {
        self.CheckIsNotDestroyed();
        let name = unsafe { &*self.counter_.Get() }.ListStyle();
        name == &*keywords::kDisclosureOpen || name == &*keywords::kDisclosureClosed
    }

    // cpp: layoutng_inline/layout_counter.cc:19-22
    pub fn Separator(&self) -> &AtomicString {
        self.CheckIsNotDestroyed();
        unsafe { &*self.counter_.Get() }.Separator()
    }

    // cpp: layoutng_inline/layout_counter.cc:24-34
    pub fn ListStyle(object: *const LayoutObject, style: &ComputedStyle) -> AtomicString {
        let counter = DynamicTo::<LayoutCounter>(object);
        if !counter.is_null() {
            return unsafe { &*(&*counter).counter_.Get() }.ListStyle().clone();
        }
        let list_style_type = style.ListStyleType().Get();
        if !list_style_type.is_null() {
            let list_style_type = unsafe { &*list_style_type };
            if list_style_type.IsCounterStyle() {
                return list_style_type.GetCounterStyleName().clone();
            }
        }
        g_null_atom.clone()
    }

    // cpp: layoutng_inline/layout_counter.h:67-70
    pub fn GetName(&self) -> &'static str {
        self.CheckIsNotDestroyed();
        "LayoutCounter"
    }

    // cpp: layoutng_inline/layout_counter.h:73-73
    pub(crate) fn WillBeDestroyed(&mut self) {
        self.CheckIsNotDestroyed();
        unsafe { &*self.view_.Get() }.RemoveLayoutCounter();
        self.text_.WillBeDestroyed();
    }

    // cpp: layoutng_inline/layout_counter.h:76-79
    pub fn IsCounter(&self) -> bool {
        self.CheckIsNotDestroyed();
        true
    }
}
