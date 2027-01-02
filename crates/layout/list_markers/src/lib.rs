//! Creates list items and markers and maintains their ordinal values.
//! Block, Multicol and Inline use this object service.
//!
//! ```
//! use layout_base::layout_registry::LayoutRegistry;
//! use list_markers::{ListLayoutEngine, Register};
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! let list = Arc::new(ListLayoutEngine);
//! Register(&mut registry, list.clone());
//! assert_eq!(Arc::strong_count(&list), 2);
//! drop(registry);
//! assert_eq!(Arc::strong_count(&list), 1);
//! ```
#![allow(non_snake_case, non_camel_case_types)]

mod engine;
mod inline_item;
mod inside;
mod item;
mod marker;
mod ordinal;
mod outside;
mod placement;

pub use engine::{ListLayoutEngine, Register};
