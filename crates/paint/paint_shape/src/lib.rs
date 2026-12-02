#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Style-dependent shape geometry shared by Paint, the Skia path services
//! and hit testing.
//!
//! The values these modules produce (`ContouredRect`, `PaintPath`, path
//! commands) live in `paint_artifact` (platform/graphics, platform/geometry),
//! which names no Layout type. Building them from the canonical
//! `ComputedStyle` owner (BasicShape::GetPath, ContouredBorderGeometry,
//! BorderShapePath) needs `layout_style` / `layout_geometry`, so those
//! builders live here, a value root next to `paint_artifact`.

// The geometry values the builders produce; module paths below name them
// through the crate root as they did inside the former paint_model.
use paint_artifact::{contoured_rect, paint_clip_path};

pub mod basic_shape_commands;
pub mod basic_shape_path;
pub mod border_shape_path;
pub mod contoured_border;
pub mod path_hit_test;
pub mod style_shape_path;
