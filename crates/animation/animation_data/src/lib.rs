#![allow(non_snake_case)]

//! Values exchanged by Style, document animation engines and Paint.
mod batch;
mod effects;
pub mod individual_transforms;
pub mod interpolation;
mod timeline;
mod timeline_range;
pub use batch::PaintBatch;
pub use css_animation_update::*;
pub use effects::*;
pub use timeline::*;
