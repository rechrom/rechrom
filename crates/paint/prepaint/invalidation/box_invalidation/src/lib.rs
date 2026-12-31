#![allow(non_snake_case)]

//! Box geometry, view backgrounds and gap decoration invalidation.
mod engine;
pub use engine::{
    BackgroundInvalidation, BackgroundInvalidationType, BoxPaintInvalidator,
    IBoxInvalidationEngine, ViewBackgroundRects,
};
