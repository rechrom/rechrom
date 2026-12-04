//! Fragment-owned retained paint boundary schema.
//!
//! The plain schema values live in `paint_input_types::paint_input` so Paint,
//! Raster and Style name them without depending on Layout; they are
//! re-exported here at their established path. Fragments carry no style
//! projection: Paint borrows the fragment's live ComputedStyle and converts
//! it with `layout_style_paint::style_paint_values` when it reads it.

#![allow(non_camel_case_types)]

pub use paint_input_types::paint_input::*;
