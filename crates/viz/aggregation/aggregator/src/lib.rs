#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Aggregate active Surfaces for display or an isolated copy.
// Keep the translated overlay, secure-output and readback controls local
// even on builds whose display never requests those Chromium capabilities.
#[allow(dead_code)]
mod aggregate;
pub mod engine;
pub mod frame;
mod output;
pub mod pass;

pub use engine::{AggregationRequest, ISurfaceAggregationEngine, SurfaceAggregationEngine};
pub use frame_resolution::{
    FrameResolutionEngine, IFrameResolutionEngine, ResolvedFrameData, ValidateFrame,
};
pub use output::*;
