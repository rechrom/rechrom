#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Rule collection, selector and container matching, and retained match results.
//!
//! This layer consumes rule indexes plus the live DOM (through SelectorDocument)
//! and emits match results. It does not apply the cascade or commit ComputedStyle.

pub use style_model::valid_property_filter;
pub use style_model::{css_resource_fetch_restriction, css_selector, css_selector_list};

use style_model::{css_primitive_value, kleene_value};
use style_parser::{
    css_math_expression_node, css_numeric_literal_value, css_syntax_definition, css_value,
    css_values,
};
use style_variables::{attribute_source, custom_properties};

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
    pub mod container_query_evaluation;
    pub mod media_query_container;
}

pub mod parser {
    pub use style_parser::*;
}

pub use style_model::cascade_origin;
pub mod check_pseudo_has;
pub mod container_query_evaluator;
pub mod element_rule_collector;
pub mod match_flags;
pub mod match_result;
pub use style_sheets::media_query_result;
pub mod part_names;
pub mod retained_rule_signature;
pub mod scrollbar_style;
pub mod selector_bucket;
pub mod selector_checker;
pub mod selector_document;
pub use style_sheets::selector_filter;
mod engine;
pub mod selector_query;
pub mod style_request;
pub use engine::{
    IStyleRuleMatchingEngine, RuleMatchPurpose, RuleMatchingContext, StyleRuleMatchingEngine,
};
pub mod style_scope_frame;
