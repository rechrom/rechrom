// Copyright 2025 The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Typed nodes used by CSS `if()` conditions.
//!
//! This is the Rust ownership translation of `if_condition.{h,cc}`.  Media
//! tests retain a real `MediaQuerySet`, style tests retain the production
//! container-query expression, and supports/else tests carry their source
//! Boolean result. StyleCascade's if() handler evaluates the nodes
//! (style_resolve::style_cascade), keeping Kleene short-circuit order.
#![allow(non_snake_case)]

use crate::{
    media_queries::media_query_set::MediaQuerySet,
    parser::container_query_parser::ContainerCondition,
    production_style_sheet::QuerySet,
};
use foundation::String;
use std::rc::Rc;

pub enum IfCondition {
    Supports(bool),
    Media(Rc<QuerySet>),
    Style(Rc<ContainerCondition>),
    Else,
    Unknown(String),
    Not(Rc<Self>),
    Nested(Rc<Self>),
    And(Rc<Self>, Rc<Self>),
    Or(Rc<Self>, Rc<Self>),
}

impl IfCondition {
    pub fn MediaFromCondition(
        condition: Rc<
            crate::media_queries::conditional_exp_node::ConditionalExpNode<
                crate::css_numeric_literal_value::CSSNumericLiteralValue,
            >,
        >,
    ) -> Self {
        use crate::media_queries::media_query::{MediaQuery, RestrictorType};
        Self::Media(Rc::new(MediaQuerySet::FromQueries(vec![Rc::new(
            MediaQuery::new(RestrictorType::kNone, String::from("all"), Some(condition)),
        )])))
    }
}
