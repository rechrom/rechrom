#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! The document's resolution branch. Match rules, coordinate the cascade
//! and both adjustment passes, and publish a single complete result.

pub use matching::cascade_origin;
pub use matching::match_result;
pub use style_model::{
    corner_features, css_primitive_value, css_property_name, css_property_names,
    css_value_clamping_utils, css_value_keywords, interaction_features, kleene_value,
    line_features, render_delay_features, text_box_features, typography_features,
    valid_property_filter,
};
pub use style_parser::{
    css_math_expression_node, css_math_function_value, css_numeric_literal_value,
    css_syntax_definition, css_values, position_area_keywords,
};
pub use style_parser::{css_property_value, css_value};

pub use ::cascade::{
    cascade_expansion, cascade_filter, cascade_map, cascade_priority, style_cascade,
    style_resolver_state,
};
pub use ::style_builder::{
    css_to_style_map, element_style_resources, longhand_dispatch, position_repeat_application,
    properties, resolver, style_builder, style_builder_converter,
};
pub use matching::{container_query_evaluator, element_rule_collector, media_queries};
pub use style_parser as parser;
pub use style_variables::{attribute_source, custom_properties};

pub use style_computed::layout_theme;
pub mod matched_properties_cache;
pub mod selector_filter_parent_scope;
pub use adjuster as style_adjuster;
pub mod engine;
pub mod style_resolver;
pub use engine::{
    IStyleResolverEngine, SampledStyle, InterpolationResult, StyleResolution, StyleResolutionResult, StyleResolveRequest,
    StyleResolverEngine, StyleValueRequest,
};
mod svg_presentation_attributes;
mod svg_lengths;
pub use svg_lengths::{SVGLengthRequest, SVGLengthResult};
pub mod vtt_style;
