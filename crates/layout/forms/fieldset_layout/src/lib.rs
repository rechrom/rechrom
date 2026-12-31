//! Create a fieldset and lay out its legend and anonymous content box.
//! The same instance measures the fieldset and handles changes to the box.
//!
//! ```
//! use fieldset_layout::{FieldsetLayoutEngine, Register};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! Register(&mut registry, Arc::new(FieldsetLayoutEngine));
//! assert!(registry.objects.forms.is_none());
//! assert!(Arc::ptr_eq(registry.objects.fieldset.as_ref().unwrap(),
//!                     registry.algorithms.fieldset.as_ref().unwrap()));
//! ```

// LegendBlockAlignment retains the Chromium enumerator names.
#[allow(non_camel_case_types)]
mod algorithm;
mod break_token;
mod engine;
mod object;

pub use engine::{FieldsetLayoutEngine, Register};
