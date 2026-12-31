#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! One declaration cascade. The state, property lookup and substitution
//! algorithm share one temporary builder, including on fallback.

use ::style_builder::{longhand_dispatch, style_builder};
use matching::{cascade_origin, container_query_evaluator, match_result, media_queries};
use style_computed::layout_theme;
use style_model::{
    css_primitive_value, css_property_name, css_property_names, css_value_clamping_utils,
    kleene_value, properties, valid_property_filter,
};
use style_parser::{
    self as parser, css_math_expression_node, css_math_function_value, css_numeric_literal_value,
    css_property_value, css_syntax_definition, css_value, css_values,
};
use style_variables::custom_properties;

pub mod cascade_expansion;
pub mod cascade_filter;
pub mod cascade_map;
pub mod cascade_priority;
pub mod engine;
pub mod style_cascade;
pub use engine::{
    CascadeEffects, CascadeTarget, IStyleCascadeEngine, InlineStyleContext, StyleCascadeContext,
    StyleCascadeEngine, StyleValueRequest,
};
pub mod style_resolver_state;
