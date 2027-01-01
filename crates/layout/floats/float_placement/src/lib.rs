//! Place floats in an exclusion space. A host can select rectangular
//! floats alone or supply an engine for CSS shape-outside contours.
//!
//! ```
//! use float_placement::{FloatPlacementEngine, Register, ShapeOutsideEngine};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! let engine = FloatPlacementEngine::new(Some(Box::new(ShapeOutsideEngine)));
//! Register(&mut registry, Arc::new(engine));
//! assert!(registry.objects.floats.as_ref().unwrap().ShapePerformanceOwner().is_some());
//! ```
#![allow(non_snake_case)]
mod engine;
mod placement;

pub use engine::{FloatPlacementEngine, Register};
pub use layout_base::internal::floats::IFloatPlacementEngine;
pub use shape_outside::{FloatShapeUpdate, IShapeOutsideEngine, ShapeOutsideEngine};
