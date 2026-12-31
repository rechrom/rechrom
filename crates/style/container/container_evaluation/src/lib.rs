// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
#![feature(allocator_api)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
use style_model::{css_primitive_value, kleene_value};
use style_parser::{
    self as parser, css_math_expression_node, css_numeric_literal_value, css_syntax_definition,
    css_value, css_values,
};
use style_sheets::media_query_result;
use style_variables::custom_properties;
pub mod media_queries {
    pub mod container_query_evaluation;
    pub mod media_query_container;
}
mod engine;
pub use engine::{
    ContainerEvaluationContext, ContainerEvaluationEngine, ContainerQueryResult,
    IContainerEvaluationEngine,
};
