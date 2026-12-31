//! Create and size replaced boxes and update their resident image or video resources.
//! One engine owns both views of the box for the lifetime of the tree.
//!
//! ```
//! use layout_base::layout_registry::LayoutRegistry;
//! use replaced_layout::{Register, ReplacedLayoutEngine};
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! Register(&mut registry, Arc::new(ReplacedLayoutEngine));
//! assert!(Arc::ptr_eq(registry.algorithms.replaced.as_ref().unwrap(),
//!                     registry.objects.replaced.as_ref().unwrap()));
//! ```

mod algorithm;
mod engine;

pub use engine::{Register, ReplacedLayoutEngine};
