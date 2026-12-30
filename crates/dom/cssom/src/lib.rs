#![feature(allocator_api)]
// Chromium identifiers keep their source spelling.
#![allow(non_camel_case_types)]

pub mod container_condition;
pub use container_condition::*;
pub mod css_inline_style;
pub mod css_property_value_set;
pub use css_inline_style::CSSInlineStyle;
pub mod css_style_sheet;
pub mod cssom;
pub mod editing_style;
pub use css_style_sheet::{
    CSSDeclaration, CSSFontFaceDescriptorBacking, CSSFontFaceRule, CSSKeyframeRule,
    CSSKeyframesRule, CSSStyleRule, CSSStyleSheet, CSSUserAgentStyleSheetRole, StyleSheetAllocators,
};
#[cfg(test)]
pub use css_style_sheet::{ParseCSS, ParseCSSDeclarationList};
pub use cssom::{CSSOMAdoptionError, CSSOMEvent, CSSOMMutation, CSSOM};

pub mod stylesheet_rule_effects;
pub use stylesheet_rule_effects::*;
