#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint table painter family.
//!
//! Source: third_party/blink/renderer/core/paint/table_painters.cc —
//! TablePainter and the table section, row and cell painters. They turn
//! resolved paint inputs into backend-neutral operations through the
//! `paint_painter_base` infrastructure and record into `paint_artifact`.
//!
//! Like the Layout algorithm packages, the crate exposes only
//! `registration::Register`, which the facade (`paint::CreatePainterRegistry`)
//! calls once. Other families reach these painters only through the
//! `PainterRegistry`.

// The PrePaint, painter-infrastructure and platform paint modules the
// painters name through the crate root.
use paint_artifact::{display_item_id, drawing_recorder, PaintRect};
use paint_painter_base::{
    box_painter_base, paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
};
use prepaint::{background_geometry, paint_shader_resolver};

pub mod registration;
mod table_painters;
