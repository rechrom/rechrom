// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSSOM and editing read the element's computed style after the caller
//! has updated style and supplied any layout facts the property needs.
#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

use style_parser::css_values;

pub mod css_computed_style_declaration;

mod computed_alignment_values;
mod computed_animation_values;
mod computed_effect_values;
mod computed_font_values;
mod computed_gradient_values;
mod computed_keyword_values;
mod computed_layout_values;
mod computed_misc_values;
mod computed_path_values;
mod computed_scalar_values;
mod computed_shorthand_values;
mod computed_style_utils;
mod css_value_from_computed_style;
