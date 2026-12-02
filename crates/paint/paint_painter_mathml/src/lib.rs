#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint MathML painter family.
//!
//! Source: third_party/blink/renderer/core/paint/mathml_painter.cc —
//! MathMLPainter. It turns resolved paint inputs into backend-neutral
//! operations through the `paint_painter_base` infrastructure and records
//! into `paint_artifact`.
//!
//! Like the Layout algorithm packages, the crate exposes only
//! `registration::Register`, which the facade (`paint::CreatePainterRegistry`)
//! calls once. BoxFragmentPainter reaches the painter only through the
//! `PainterRegistry`.

// The painter-infrastructure and platform paint modules the painter names
// through the crate root.
use paint_artifact::{display_item_id, drawing_recorder, PaintRect};
use paint_painter_base::{
    box_painter_base, paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
};

mod mathml_painter;
pub mod registration;
