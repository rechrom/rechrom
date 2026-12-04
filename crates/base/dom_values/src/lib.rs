#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Blink core/dom, core/html and core/editing values named by more than one
//! engine: focus and focusgroups, popups, editability, find buffer, editing
//! markers, task attribution and parser source lines.

pub mod anchor_element_utils;
pub mod editable;
pub mod editing_marker_scope;
pub mod find_buffer;
pub mod focus;
pub mod focusgroup_flags;
pub mod intersection_observation_state;
pub mod parser_source_line;
pub mod popup_types;
pub mod scrollbar_input_state;
pub mod table_focusgroup;
pub mod task_attribution;

pub use focus::{FocusOptions, FocusType};
