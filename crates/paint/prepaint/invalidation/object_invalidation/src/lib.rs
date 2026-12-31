#![allow(non_snake_case)]

//! Compute object reasons and invalidate the matching display item clients.
mod engine;
pub use engine::{IObjectInvalidationEngine, ObjectPaintInvalidator};
