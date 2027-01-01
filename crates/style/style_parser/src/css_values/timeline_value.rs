// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! core/css/css_scroll_value.cc:11-37 and css_view_value.cc:11-37.
//! Missing arguments encode omitted defaults, including explicitly authored ones.
use super::*;

fn timeline_text(name: &str, first: &Option<ValueRef>, second: &Option<ValueRef>) -> String {
    let mut text = std::string::String::from(name);
    text.push('(');
    if let Some(value) = first {
        text.push_str(&value.CssText().Utf8());
    }
    if let Some(value) = second {
        if first.is_some() {
            text.push(' ');
        }
        text.push_str(&value.CssText().Utf8());
    }
    text.push(')');
    String::from(text.as_str())
}

#[derive(Clone)]
pub struct CSSScrollValue {
    pub scroller: Option<ValueRef>,
    pub axis: Option<ValueRef>,
}

impl CSSValueSubclass for CSSScrollValue {
    fn CustomCSSText(&self) -> String {
        timeline_text("scroll", &self.scroller, &self.axis)
    }
    fn Equals(&self, other: &Self) -> bool {
        self.scroller == other.scroller && self.axis == other.axis
    }
}
impl CSSValueRandom for CSSScrollValue {
    fn HasRandomFunctions(&self) -> bool {
        self.scroller.as_ref().is_some_and(|v| v.HasRandomFunctions())
            || self.axis.as_ref().is_some_and(|v| v.HasRandomFunctions())
    }
}

#[derive(Clone)]
pub struct CSSViewValue {
    pub axis: Option<ValueRef>,
    pub inset: Option<ValueRef>,
}

impl CSSValueSubclass for CSSViewValue {
    fn CustomCSSText(&self) -> String {
        timeline_text("view", &self.axis, &self.inset)
    }
    fn Equals(&self, other: &Self) -> bool {
        self.axis == other.axis && self.inset == other.inset
    }
}
impl CSSValueRandom for CSSViewValue {
    fn HasRandomFunctions(&self) -> bool {
        self.inset.as_ref().is_some_and(|v| v.HasRandomFunctions())
            || self.axis.as_ref().is_some_and(|v| v.HasRandomFunctions())
    }
}
