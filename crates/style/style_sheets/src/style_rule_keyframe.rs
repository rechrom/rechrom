// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// cpp: third_party/blink/renderer/core/css/style_rule_keyframe.h
// cpp: third_party/blink/renderer/core/css/style_rule_keyframe.cc
// cpp: third_party/blink/renderer/core/animation/timeline_offset.h (NamedRange)
// Oilpan tracing/allocation is represented by Rc ownership.

#![allow(non_snake_case, non_camel_case_types)]

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineNamedRange {
    #[default]
    kNone,
    kCover,
    kContain,
    kEntry,
    kEntryCrossing,
    kExit,
    kExitCrossing,
    kScroll,
}

// cpp: style_rule_keyframe.h (KeyframeOffset)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyframeOffset {
    pub name: TimelineNamedRange,
    pub percent: f64,
}
impl KeyframeOffset {
    pub fn new(name: TimelineNamedRange, percent: f64) -> Self {
        Self { name, percent }
    }
}
impl Default for KeyframeOffset {
    fn default() -> Self {
        Self::new(TimelineNamedRange::kNone, 0.0)
    }
}

use crate::css_property_value_set::CSSPropertyValueSetRuleHandle;
use crate::parser::css_parser_context::CSSParserContext;
use crate::parser::css_parser_impl::CSSParserImpl;
use crate::production_css_value::{self as values, ProductionCSSValueDispatch};
use crate::production_style_sheet::Backend;
use foundation::String;
use std::cell::RefCell;
use std::rc::Rc;

type PropertySet = CSSPropertyValueSetRuleHandle<ProductionCSSValueDispatch>;

// cpp: style_rule_keyframe.h:20-58
pub struct StyleRuleKeyframe {
    properties_: RefCell<Rc<PropertySet>>,
    keys_: Vec<KeyframeOffset>,
}
impl StyleRuleKeyframe {
    // cpp: style_rule_keyframe.cc:15-19
    pub fn new(keys: Vec<KeyframeOffset>, properties: Rc<PropertySet>) -> Self {
        Self {
            properties_: RefCell::new(properties),
            keys_: keys,
        }
    }

    // cpp: style_rule_keyframe.cc:21-39. TimelineOffset::TimelineRangeNameToString
    // and String::Number(key.percent * 100).
    pub fn KeyText(&self) -> String {
        debug_assert!(!self.keys_.is_empty());
        let mut units = Vec::new();
        for (index, key) in self.keys_.iter().enumerate() {
            if index != 0 {
                units.extend_from_slice(&[b',' as u16, b' ' as u16]);
            }
            if key.name != TimelineNamedRange::kNone {
                let range = TimelineRangeNameToString(key.name);
                units.extend_from_slice(range.Span16().unwrap_or_default());
                units.push(b' ' as u16);
            }
            let number =
                values::numeric(key.percent * 100.0, crate::css_primitive_value::UnitType::kNumber)
                    .CssText();
            units.extend_from_slice(number.Span16().unwrap_or_default());
            units.push(b'%' as u16);
        }
        String::from_utf16(&units)
    }

    // cpp: style_rule_keyframe.cc:41-56
    pub fn SetKeyText(&mut self, context: &CSSParserContext<Backend>, key_text: &String) -> bool {
        let Some(keys) = CSSParserImpl::ParseKeyframeKeyList(Some(context), key_text) else {
            return false;
        };
        if keys.is_empty() {
            return false;
        }
        self.keys_ = keys;
        true
    }

    pub fn Keys(&self) -> &[KeyframeOffset] {
        &self.keys_
    }
    pub fn Properties(&self) -> Rc<PropertySet> {
        self.properties_.borrow().clone()
    }

    // cpp: style_rule_keyframe.cc:58-63
    pub fn MutableProperties(&self) -> Rc<PropertySet> {
        let current = self.properties_.borrow().clone();
        if !current.IsMutable() {
            *self.properties_.borrow_mut() = PropertySet::FromMutable(current.MutableCopy());
        }
        let result = self.properties_.borrow().clone();
        debug_assert!(result.IsMutable());
        result
    }

    // cpp: style_rule_keyframe.cc:65-76
    pub fn CssText(&self) -> String {
        let key_text = self.KeyText();
        let declarations = self.properties_.borrow().WithPropertySet(|set| set.AsText());
        let mut units = Vec::new();
        units.extend_from_slice(key_text.Span16().unwrap_or_default());
        units.extend_from_slice(&[b' ' as u16, b'{' as u16, b' ' as u16]);
        units.extend_from_slice(declarations.Span16().unwrap_or_default());
        if !declarations.empty() {
            units.push(b' ' as u16);
        }
        units.push(b'}' as u16);
        String::from_utf16(&units)
    }
}

// cpp: timeline_offset.cc TimelineOffset::TimelineRangeNameToString
fn TimelineRangeNameToString(name: TimelineNamedRange) -> String {
    use TimelineNamedRange as R;
    String::from(match name {
        R::kNone => "none",
        R::kCover => "cover",
        R::kContain => "contain",
        R::kEntry => "entry",
        R::kEntryCrossing => "entry-crossing",
        R::kExit => "exit",
        R::kExitCrossing => "exit-crossing",
        R::kScroll => "scroll",
    })
}
