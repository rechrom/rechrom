#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Cascade and computed-style resolution.
//!
//! Resolve consumes retained match results and produces canonical computed style
//! ComputedStyle values. It does not own parser, RuleSet, DOM traversal,
//! invalidation, commit, or document lifecycle state.

pub use style_match::cascade_origin;
pub use style_match::match_result;
pub use style_parser::{css_property_value, css_value};
pub use style_model::{
    css_primitive_value, css_property_name, css_property_names, css_value_clamping_utils, css_value_keywords, kleene_value, corner_features,
    interaction_features, line_features, render_delay_features,
    text_box_features, typography_features, valid_property_filter,
};
pub use style_parser::{
    css_math_expression_node, css_math_function_value, css_numeric_literal_value,
    css_syntax_definition, css_values, position_area_keywords,
};

/// Compatibility namespaces for translated Chromium files while their
/// package-local imports are normalized. These only point down the dependency
/// graph; they do not reintroduce the facade or document lifecycle.
pub mod media_queries {
    pub use style_model::color_space_gamut;
    pub use style_model::container_state;
    pub use style_model::forced_colors;
    pub use style_model::media_values_cached_data::MediaValuesCachedData;
    pub use style_model::navigation_controls;
    pub use style_model::preferred_color_scheme;
    pub use style_model::preferred_color_scheme::PreferredColorScheme;
    pub use style_model::preferred_contrast;
    pub use style_model::web_preferences;
    pub use style_parser::conditional_exp_node;
    pub use style_parser::media_query;

    pub mod media_values_cached {
        pub use style_model::media_values_cached_data::*;
    }

    pub mod media_query_exp {
        pub use style_parser::media_query_exp::*;
    }

    pub use style_parser::media_query_set;

    // Container branches of MediaQueryEvaluator / ContainerQueryEvaluator,
    // which read computed custom properties.
    pub mod media_query_container;
    pub mod container_query_evaluation;
}

pub mod parser {
    pub use style_parser::*;
}

pub mod properties {
    pub use style_model::properties::*;

    pub mod longhand_dispatch {
        pub use crate::longhand_dispatch::*;
    }
}

pub mod resolver {
    pub use crate::css_to_style_map;
    pub use crate::position_repeat_application;
    pub use crate::style_builder_converter;
}

mod attribute_variable_resolver;
pub mod cascade_expansion;
pub mod cascade_filter;
pub mod cascade_map;
pub mod cascade_priority;
pub mod css_to_style_map;
pub mod custom_properties;
pub mod element_rule_collector;
pub mod element_style_resources;
pub mod layout_theme;
mod environment_variable_resolver;
pub mod longhand_dispatch;
pub mod matched_properties_cache;
pub mod persistent_hash_trie;
pub mod position_repeat_application;
pub mod attribute_source;
pub mod container_query_evaluator;
pub mod style_builder;
pub mod selector_filter_parent_scope;
pub mod style_adjuster;
pub mod style_builder_converter;
pub mod style_cascade;
pub mod style_resolver;
pub mod style_resolver_state;
mod svg_presentation_attributes;
pub mod vtt_style;

pub mod computed_style_utils;
pub mod css_value_from_computed_style;

mod computed_alignment_values;

mod computed_keyword_values;

mod computed_scalar_values;

mod computed_font_values;
mod computed_shorthand_values;

mod computed_animation_values;
mod computed_misc_values;
mod computed_effect_values;
mod computed_gradient_values;
mod computed_layout_values;
mod computed_path_values;
