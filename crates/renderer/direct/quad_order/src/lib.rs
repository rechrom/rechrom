//! Visit one pass in draw order. Sorting contexts and BSP fragments live
//! only for this walk. The caller owns scissoring and backend submission.
#![allow(non_snake_case)]

mod engine;
mod polygon;
mod tree;
mod walk;

pub use engine::QuadOrderEngine;
pub use render_contracts::{IQuadOrderEngine, QuadSink};
