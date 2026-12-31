#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Track undrawn pass damage until the originating submission is drawn.
pub mod engine;
pub use engine::{
    DisplayDamageEngine, IDisplayDamageEngine, SurfaceBeginFrameState, SurfaceDamageState,
};
