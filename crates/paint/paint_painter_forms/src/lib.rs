#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint forms painter family.
//!
//! Source: third_party/blink/renderer/core/paint — ThemePainter,
//! FieldsetPainter. They turn resolved paint inputs into backend-neutral
//! operations through the `paint_painter_base` infrastructure and record
//! into `paint_artifact`.
//!
//! Like the Layout algorithm packages, the crate exposes only
//! `registration::Register`, which the facade (`paint::CreatePainterRegistry`)
//! calls once. Other families reach these painters, and FieldsetPainter
//! reaches the box family's decoration steps, only through the
//! `PainterRegistry`.

// The PrePaint, painter-infrastructure and platform paint modules the
// painters name through the crate root.
use paint_artifact::{display_item_id, PaintRect};
use paint_painter_base::{
    box_decoration_data, box_painter_base, paint_context, paint_engine, paint_info, paint_object,
};
use prepaint::contoured_border_geometry;

mod fieldset_painter;
pub mod registration;
mod theme_painter;
