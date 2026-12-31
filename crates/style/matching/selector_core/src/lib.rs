// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
#![feature(allocator_api)]
//! SelectorChecker and DOM querySelector share this live selector state.
//! Rule collection chooses the style-specific matching engines above this layer.
use style_model::{css_selector, css_selector_list};
use style_parser as parser;
use style_sheets::selector_filter;
pub mod check_pseudo_has;
pub mod match_flags;
pub mod part_names;
pub mod scrollbar_style;
pub mod selector_checker;
pub mod selector_document;
pub mod selector_query;
pub mod style_scope_frame;
