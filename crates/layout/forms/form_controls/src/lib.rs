//! Create text controls and editors, update their children and measure control sizes.
//! Fieldsets have a separate layout engine.
//!
//! ```
//! use form_controls::{FormLayoutEngine, Register};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! Register(&mut registry, Arc::new(FormLayoutEngine));
//! assert!(registry.objects.forms.is_some());
//! assert!(registry.algorithms.fieldset.is_none());
//! ```

mod editor;
mod editor_tree;
mod engine;
mod file_upload;
mod metrics;
mod multi_line;
mod single_line;
mod sizing;
mod theme;

pub use engine::{FormLayoutEngine, Register};
