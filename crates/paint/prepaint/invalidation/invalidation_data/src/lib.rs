#![allow(non_snake_case)]

//! Borrowed inputs and per-visit context shared by invalidation engines.
mod context;
pub use context::{PaintInvalidationInput, PaintInvalidatorContext};
