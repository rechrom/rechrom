#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Resolve an active producer frame against the previous aggregate.
pub mod engine;
pub mod frame;
pub use engine::{FrameResolutionEngine, IFrameResolutionEngine};
pub use frame::{ResolvedFrameData, ValidateFrame};
