#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Style recalc: Blink's Element::RecalcStyle / RecalcOwnStyle /
//! SetComputedStyle data (element.cc:5248-5509, 5619-6056; element.h:992-994;
//! style_recalc_change.cc; Blink has no ComputeStyleRecalcChange). It holds the propagation decision
//! (`StyleRecalcChange`) and the old/new ComputedStyle comparison
//! (`style_difference`) that the recalc walk in
//! `style::document_style_engine::recalc` applies before it stores the style
//! on the element.
//!
//! Trace category names `style_walk`, `style_diff` and `style_commit` recorded
//! by that recalc outlive their former crates so traces stay comparable.

pub mod engine;
pub use engine::{
    IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal, StyleRecalcContext,
    StyleRecalcEngine,
};
pub mod style_difference;
pub mod style_recalc_change;
pub mod traversal;
