#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Property conversion and application on the borrowed builder.
//! Independent of selector matching, rule sets and cascade selection.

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

mod media_queries {
    pub use style_model::media_values_cached_data::{
        self as media_values_cached, MediaValuesCachedData,
    };
    pub use style_model::preferred_color_scheme::PreferredColorScheme;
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

pub mod css_to_style_map;
pub mod element_style_resources;
pub mod longhand_dispatch;
pub mod position_repeat_application;
pub mod style_builder;
pub mod style_builder_converter;
