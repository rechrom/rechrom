#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Accept producer frames, activate dependencies and retain live Surfaces.
pub mod allocation;
pub mod deadline;
pub mod engine;
pub mod frame_deadline;
pub mod manager;
pub mod reference;
pub mod surface;

pub use display_damage::{
    DisplayDamageEngine, IDisplayDamageEngine, SurfaceBeginFrameState, SurfaceDamageState,
};
pub use engine::{ISurfaceEngine, SurfaceEngine};
