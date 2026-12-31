//! Create grid boxes, measure intrinsic sizes and lay out grid tracks and items.
//! Each document keeps the same engine for object operations and both passes.
//!
//! ```
//! use grid_layout::{Register, GridLayoutEngine};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! Register(&mut registry, Arc::new(GridLayoutEngine));
//! assert!(Arc::ptr_eq(registry.algorithms.grid.as_ref().unwrap(),
//!                     registry.objects.grid.as_ref().unwrap()));
//! ```
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod algorithm;
mod baselines;
mod builder;
mod cache;
mod engine;
mod gaps;
mod geometry;
mod groups;
mod item_data;
mod items;
mod lanes;
mod lines;
mod list;
mod names;
mod node;
mod object;
mod placement;
mod positioned;
mod positions;
mod sizing;
mod subtree;
mod token;
mod track_data;
mod track_sizing;
mod track_style;
mod tracks;
mod tree;

pub use engine::{GridLayoutEngine, Register};
// The browser's native grid reference test inspects the retained grid.
#[doc(hidden)]
pub use object::LayoutGrid;
