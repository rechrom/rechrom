#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Rule collection, selector and container matching, and retained match results.
//!
//! This layer consumes rule indexes plus the live DOM (through SelectorDocument)
//! and emits match results. It does not apply the cascade or commit ComputedStyle.

pub use style_model::valid_property_filter;
pub use style_model::{css_resource_fetch_restriction, css_selector, css_selector_list};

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
    pub use container_query::media_queries::{container_query_evaluation, media_query_container};
}

pub mod parser {
    pub use style_parser::*;
}

pub use selector_core::check_pseudo_has;
pub use style_model::cascade_origin;
pub mod container_query_evaluator;
pub mod element_rule_collector;
pub use selector_core::match_flags;
pub mod match_result;
pub use selector_core::part_names;
pub use style_sheets::media_query_result;
pub mod retained_rule_signature;
pub use selector_core::scrollbar_style;
pub mod selector_bucket;
pub mod selector_checker {
    pub use crate::engine::{
        IStyleRuleMatchingEngine, RuleMatchPurpose, RuleMatchingContext, StyleRuleMatchingEngine,
    };
    pub use selector_core::selector_checker::*;
}
pub use easy_selector::{EasySelectorContext, EasySelectorEngine, IEasySelectorEngine};
pub use selector_checking::{
    ISelectorCheckingEngine, SelectorCheckContext, SelectorCheckingEngine,
};
pub use selector_core::selector_document;
pub use style_sheets::selector_filter;
mod engine;
pub use selector_core::selector_query;
pub mod style_request;
pub use engine::{
    IStyleRuleMatchingEngine, RuleMatchPurpose, RuleMatchingContext, StyleRuleMatchingEngine,
};
pub use selector_core::style_scope_frame;
