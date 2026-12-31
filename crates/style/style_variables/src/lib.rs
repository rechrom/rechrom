// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Computed custom property values, their shared storage and typed
//! substitution. Both container matching and the cascade borrow this data.
#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

use style_model::{css_primitive_value, css_property_names, css_value_clamping_utils};
use style_parser::{
    self as parser, css_numeric_literal_value, css_syntax_definition, css_value, css_values,
};

pub mod attribute_source;
mod attribute_variable_resolver;
pub mod custom_properties;
mod environment_variable_resolver;
pub mod persistent_hash_trie;
