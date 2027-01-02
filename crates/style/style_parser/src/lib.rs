#![feature(allocator_api, arbitrary_self_types)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! CSS syntax primitives and parsing algorithms.
//!
//! Parsing consumes source text and produces `style_model` values. It has no
//! DOM, RuleSet index, selector walk, cascade, style commit, or lifecycle
//! ownership. Higher-level grammar modules move here as their model inputs are
//! separated from orchestration.

pub mod allowed_rules;
pub mod at_rule_descriptors;
pub mod at_rule_names;
pub mod css_at_rule_id;
pub use style_model::css_markup;
pub use style_model::css_nesting_type;
pub use style_model::css_property_name;
pub use style_model::css_property_names;
// cpp: core/css/css_value.h (the CSSValue class hierarchy) and
// css_property_value(_set).h. The hierarchy lives with its concrete subclass
// values (css_values and siblings), as in Blink's one core/css.
pub mod css_property_value;
pub mod css_property_value_set;
pub use style_model::css_resource_fetch_restriction;
pub use style_model::{css_selector, css_selector_list};
pub mod css_parser_fast_paths;
pub mod css_parser_context;
pub mod css_parser_idioms;
pub mod css_parser_local_context;
pub use style_model::css_parser_mode;
pub use style_model::css_primitive_value;
pub use style_model::css_syntax_component;
pub mod css_value;
mod numeric_value_behaviors;
pub use style_model::css_value_clamping_utils;
pub use style_model::css_value_keywords;
pub use style_model::kleene_value;
pub use style_model::properties;
pub use style_model::{
    corner_features, interaction_features, line_features,
    render_delay_features, text_box_features, typography_features,
};
pub mod conditional_exp_node;
pub mod conditional_parser;
pub mod container_query;
pub mod css_parser_token;
pub mod css_parser_token_stream;
pub mod css_property_parser;
pub mod css_selector_parser;
pub mod css_syntax_definition;
pub mod css_syntax_string_parser;
pub mod css_tokenizer;
pub mod css_tokenizer_input_stream;
pub mod media_query;
pub mod media_query_parser;
pub mod media_query_set;
pub mod number_parsing_options;
pub mod string_to_number;

pub mod css_math_expression_node;
pub mod css_math_function_value;
pub mod css_numeric_literal_value;
pub mod media_query_exp;
pub mod css_border_image_slice_value;
pub mod css_superellipse_value;
pub mod css_values;
pub mod css_dynamic_range_limit_mix_value;
pub mod css_basic_shape_values;
pub mod css_ray_value;
pub mod position_area_keywords;

// Keep the generated grammar in the same keyword domain as CSSParserToken.
// Qualify the IDs here because many consumers also import CSSPropertyID::*.
macro_rules! keywords {
    ($($id:ident),+ $(,)?) => {
        &[$(style_values::CSSValueID::$id),+]
    };
}
pub mod property_parser_metadata;
pub mod property_parser;
pub mod css_reflect_value;
pub mod css_shape_value;

pub mod svg_length_parser;


pub mod font_face_descriptors;

pub mod cssom_utils;
pub mod css_repeat_value;
mod longhand_initial_values;
pub mod style_property_serializer;

pub mod execution_context;
