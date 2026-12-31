//! Resolve CSS shape-outside contours for a floating box. The engine
//! updates the box's reference size after layout and builds the shape when
//! a line needs it. The owning box keeps the result until invalidation.
//!
//! ```
//! use shape_outside::{IShapeOutsideEngine, ShapeOutsideEngine};
//!
//! let contours: Box<dyn IShapeOutsideEngine> = Box::new(ShapeOutsideEngine);
//! assert_eq!(contours.PerformanceOwner(), "shape_outside");
//! ```
#![allow(non_snake_case)]
mod ellipse;
mod engine;
mod geometry;
mod image;
mod inset;
mod raster;

pub use engine::ShapeOutsideEngine;
pub use layout_base::internal::floats::{FloatShapeUpdate, IShapeOutsideEngine};
