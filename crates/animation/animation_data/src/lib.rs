#![allow(non_snake_case)]

//! Values exchanged by Style, document animation engines and Paint.
mod batch;
mod effects;
pub mod interpolation;
mod timeline;
pub use batch::PaintBatch;
pub use effects::*;
pub use timeline::*;
