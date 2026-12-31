//! Create flex boxes, measure intrinsic sizes and lay out flex lines and items.
//! Each document keeps the same engine for object operations and both passes.
//!
//! ```
//! use flex_layout::{Register, FlexLayoutEngine};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! Register(&mut registry, Arc::new(FlexLayoutEngine));
//! assert!(Arc::ptr_eq(registry.algorithms.flex.as_ref().unwrap(),
//!                     registry.objects.flex.as_ref().unwrap()));
//! ```
#![allow(non_snake_case, non_camel_case_types)]

mod algorithm;
mod children;
mod devtools;
mod distribution;
mod engine;
mod gaps;
mod item;
mod items;
mod line;
mod object;
mod sizing;
mod token;
mod wrapping;

pub use engine::{FlexLayoutEngine, Register};
