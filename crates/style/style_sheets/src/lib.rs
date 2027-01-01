#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Blink's style-sheet layer (core/css): StyleSheetContents and the StyleRule
//! classes, CSSParserImpl and its observers, RuleSet and the active-sheet
//! bookkeeping (ActiveStyleSheets, cascade layers), MediaQueryEvaluator and
//! MediaValues, container-query parsing, PropertyRegistry, the user-agent
//! sheets, StyleScope, @import and the CSSOM execution context.
//!
//! It consumes parsed model values (`style_model`, `style_parser`) and the
//! invalidation sets RuleSet's RuleFeatureSet carries (`style_invalidation`).
//! It does not match selectors against elements, run the cascade, recalc
//! styles or orchestrate a document lifecycle: `matching`, `resolver`,
//! `recalc` and the `style` facade sit above it. Its trace category
//! keeps the name `style_rules` so traces stay comparable.

// Lower-layer modules under the crate-root names the translated files use.
pub use style_invalidation as invalidation;
pub use style_model::media_value_change;
pub use style_model::{
    css_at_rule_id, css_markup, css_nesting_type, css_origin_clean, css_primitive_value,
    css_property_name, css_property_names, css_resource_fetch_restriction, css_selector,
    css_selector_list, css_syntax_component, kleene_value, properties,
};
pub use style_parser::{
    container_query, css_math_expression_node, css_numeric_literal_value, css_property_value,
    css_property_value_set, css_syntax_definition, css_syntax_string_parser, css_value,
    css_values,
};

pub mod active_style_sheets;
pub mod cascade_layer;
pub mod cascade_layer_map;
pub mod cascade_layered;
pub mod cssom_execution_context;
pub mod cssom_rules;
pub mod easy_selector_checker;
pub mod fixed_size_cache;
pub mod font_feature_values_registry;
pub mod if_condition;
pub mod media_queries;
pub mod media_query_result;
pub mod parser;
pub mod container_projection;
pub mod rule_effect_projection;
pub mod parsed_style_sheet;
pub mod style_sheet_projection;
pub mod property_registration;
pub mod property_registry;
pub mod responsive_image;
pub mod rule_feature_set;
pub mod rule_set;
pub mod seeker;
pub mod selector_filter;
pub mod style_resolver_utils;
pub mod style_rule;
pub mod style_rule_counter_style;
pub mod style_rule_font_feature_values;
pub mod style_rule_function_declarations;
pub mod style_rule_import;
pub mod style_rule_keyframe;
pub mod style_rule_namespace;
pub mod style_rule_nested_declarations;
pub mod style_scope;
pub mod style_sheet_contents;
pub mod user_agent_style_sheets;

pub use cssom_execution_context::{DocumentCSSOMContext, DocumentCSSOMSource};
pub use style_sheet_projection::{ParseUserAgentCSS, ParseUserAgentCSSWithRole};
