//! Remove overdraw in place before a display draws its aggregate.
mod engine;

pub use engine::OcclusionEngine;
pub use render_contracts::{IOcclusionEngine, OcclusionCullStats, OcclusionCullerSettings};
