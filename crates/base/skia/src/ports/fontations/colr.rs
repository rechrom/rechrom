// Mapped from Skia src/ports/fontations/src/colr.rs (Skia cacf77bdba7b).
// Changes: crate paths (crate:: -> super::), read_fonts/font_types reached
// through skrifa::raw, the cxx `Pin<&mut ColorPainterWrapper>` as
// `&mut dyn ColorPainterWrapper` (the extern "C++" class is a Rust trait);
// tests omitted.
// Copyright 2023 Google LLC
// Use of this source code is governed by a BSD-style license that can be found
// in the LICENSE file.

use super::{
    base::{BridgeFontRef, BridgeNormalizedCoords},
    ffi::{
        ClipBox, ColorPainterWrapper, ColorStop, FillLinearParams, FillRadialParams,
        FillSweepParams, PaletteOverride,
    },
};

use skrifa::raw::{
    tables::{colr::CompositeMode, cpal::Cpal},
    types::{BoundingBox, GlyphId},
    TableProvider,
};
use skrifa::{
    color::{Brush, ColorGlyphFormat, ColorPainter, Transform},
    prelude::Size,
    MetadataProvider,
};

// Source: src/ports/fontations/src/colr.rs:26-29
pub struct BridgeColorStops<'a> {
    pub stops_iterator: Box<dyn Iterator<Item = &'a skrifa::color::ColorStop> + 'a>,
    pub num_stops: usize,
}

// Source: src/ports/fontations/src/colr.rs:31-34
struct ColorPainterImpl<'a> {
    color_painter_wrapper: &'a mut dyn ColorPainterWrapper,
    clip_level: usize,
}

fn to_ffi_transform(transform: &Transform) -> super::ffi::Transform {
    super::ffi::Transform {
        xx: transform.xx,
        xy: transform.xy,
        yx: transform.yx,
        yy: transform.yy,
        dx: transform.dx,
        dy: transform.dy,
    }
}

// Source: src/ports/fontations/src/colr.rs:36-315
impl<'a> ColorPainter for ColorPainterImpl<'a> {
    fn push_transform(&mut self, transform: Transform) {
        if self.clip_level > 0 {
            return;
        }
        self.color_painter_wrapper
            .push_transform(&to_ffi_transform(&transform));
    }

    fn pop_transform(&mut self) {
        if self.clip_level > 0 {
            return;
        }
        self.color_painter_wrapper.pop_transform();
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        if self.clip_level == 0 {
            // TODO(drott): Handle large glyph ids in clip operation.
            self.color_painter_wrapper
                .push_clip_glyph(glyph.to_u32().try_into().ok().unwrap_or_default());
        }
        if self.color_painter_wrapper.is_bounds_mode() {
            self.clip_level += 1;
        }
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        if self.clip_level == 0 {
            self.color_painter_wrapper.push_clip_rectangle(
                clip_box.x_min,
                clip_box.y_min,
                clip_box.x_max,
                clip_box.y_max,
            );
        }
        if self.color_painter_wrapper.is_bounds_mode() {
            self.clip_level += 1;
        }
    }

    fn pop_clip(&mut self) {
        if self.color_painter_wrapper.is_bounds_mode() {
            self.clip_level -= 1;
        }
        if self.clip_level == 0 {
            self.color_painter_wrapper.pop_clip();
        }
    }

    fn fill(&mut self, fill_type: Brush) {
        if self.clip_level > 0 {
            return;
        }
        let color_painter = &mut *self.color_painter_wrapper;
        match fill_type {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                color_painter.fill_solid(palette_index, alpha);
            }

            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let mut bridge_color_stops = BridgeColorStops {
                    stops_iterator: Box::new(color_stops.iter()),
                    num_stops: color_stops.len(),
                };
                color_painter.fill_linear(
                    &FillLinearParams {
                        x0: p0.x,
                        y0: p0.y,
                        x1: p1.x,
                        y1: p1.y,
                    },
                    &mut bridge_color_stops,
                    extend as u8,
                );
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let mut bridge_color_stops = BridgeColorStops {
                    stops_iterator: Box::new(color_stops.iter()),
                    num_stops: color_stops.len(),
                };
                color_painter.fill_radial(
                    &FillRadialParams {
                        x0: c0.x,
                        y0: c0.y,
                        r0,
                        x1: c1.x,
                        y1: c1.y,
                        r1,
                    },
                    &mut bridge_color_stops,
                    extend as u8,
                );
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                let mut bridge_color_stops = BridgeColorStops {
                    stops_iterator: Box::new(color_stops.iter()),
                    num_stops: color_stops.len(),
                };
                color_painter.fill_sweep(
                    &FillSweepParams {
                        x0: c0.x,
                        y0: c0.y,
                        start_angle,
                        end_angle,
                    },
                    &mut bridge_color_stops,
                    extend as u8,
                );
            }
        }
    }

    fn fill_glyph(&mut self, glyph: GlyphId, brush_transform: Option<Transform>, brush: Brush) {
        if self.color_painter_wrapper.is_bounds_mode() {
            self.push_clip_glyph(glyph);
            self.pop_clip();
            return;
        }

        let color_painter = &mut *self.color_painter_wrapper;
        let brush_transform = to_ffi_transform(&brush_transform.unwrap_or_default());
        // TODO(drott): Handle large glyph ids in fill glyph operation.
        let glyph_id: u16 = glyph.to_u32().try_into().ok().unwrap_or_default();
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                color_painter.fill_glyph_solid(glyph_id, palette_index, alpha);
            }
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let mut bridge_color_stops = BridgeColorStops {
                    stops_iterator: Box::new(color_stops.iter()),
                    num_stops: color_stops.len(),
                };
                color_painter.fill_glyph_linear(
                    glyph_id,
                    &brush_transform,
                    &FillLinearParams {
                        x0: p0.x,
                        y0: p0.y,
                        x1: p1.x,
                        y1: p1.y,
                    },
                    &mut bridge_color_stops,
                    extend as u8,
                );
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let mut bridge_color_stops = BridgeColorStops {
                    stops_iterator: Box::new(color_stops.iter()),
                    num_stops: color_stops.len(),
                };
                color_painter.fill_glyph_radial(
                    glyph_id,
                    &brush_transform,
                    &FillRadialParams {
                        x0: c0.x,
                        y0: c0.y,
                        r0,
                        x1: c1.x,
                        y1: c1.y,
                        r1,
                    },
                    &mut bridge_color_stops,
                    extend as u8,
                );
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                let mut bridge_color_stops = BridgeColorStops {
                    stops_iterator: Box::new(color_stops.iter()),
                    num_stops: color_stops.len(),
                };
                color_painter.fill_glyph_sweep(
                    glyph_id,
                    &brush_transform,
                    &FillSweepParams {
                        x0: c0.x,
                        y0: c0.y,
                        start_angle,
                        end_angle,
                    },
                    &mut bridge_color_stops,
                    extend as u8,
                );
            }
        }
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        if self.clip_level > 0 {
            return;
        }
        self.color_painter_wrapper.push_layer(composite_mode as u8);
    }
    fn pop_layer(&mut self) {
        if self.clip_level > 0 {
            return;
        }
        self.color_painter_wrapper.pop_layer();
    }
}

// Source: src/ports/fontations/src/colr.rs:317-356
pub fn resolve_palette(
    font_ref: &BridgeFontRef,
    base_palette: u16,
    palette_overrides: &[PaletteOverride],
) -> Vec<u32> {
    let cpal_to_vector = |cpal: &Cpal, palette_index| -> Option<Vec<u32>> {
        let start_index: usize = cpal
            .color_record_indices()
            .get(usize::from(palette_index))?
            .get()
            .into();
        let num_entries: usize = cpal.num_palette_entries().into();
        let color_records = cpal.color_records_array()?.ok()?;
        Some(
            color_records
                .get(start_index..start_index + num_entries)?
                .iter()
                .map(|record| {
                    u32::from_be_bytes([record.alpha, record.red, record.green, record.blue])
                })
                .collect(),
        )
    };

    font_ref
        .with_font(|f| {
            let cpal = f.cpal().ok()?;

            let mut palette = cpal_to_vector(&cpal, base_palette).or(cpal_to_vector(&cpal, 0))?;

            for override_entry in palette_overrides {
                let index = override_entry.index as usize;
                if index < palette.len() {
                    palette[index] = override_entry.color_8888;
                }
            }
            Some(palette)
        })
        .unwrap_or_default()
}

// Source: src/ports/fontations/src/colr.rs:358-367
pub fn has_colr_glyph(font_ref: &BridgeFontRef, format: ColorGlyphFormat, glyph_id: u16) -> bool {
    font_ref
        .with_font(|f| {
            let colrv1_paintable = f
                .color_glyphs()
                .get_with_format(GlyphId::from(glyph_id), format);
            Some(colrv1_paintable.is_some())
        })
        .unwrap_or_default()
}

// Source: src/ports/fontations/src/colr.rs:369-375
pub fn has_colrv1_glyph(font_ref: &BridgeFontRef, glyph_id: u16) -> bool {
    has_colr_glyph(font_ref, ColorGlyphFormat::ColrV1, glyph_id)
}

pub fn has_colrv0_glyph(font_ref: &BridgeFontRef, glyph_id: u16) -> bool {
    has_colr_glyph(font_ref, ColorGlyphFormat::ColrV0, glyph_id)
}

// Source: src/ports/fontations/src/colr.rs:377-410
pub fn get_colrv1_clip_box(
    font_ref: &BridgeFontRef,
    coords: &BridgeNormalizedCoords,
    glyph_id: u16,
    size: f32,
    clip_box: &mut ClipBox,
) -> bool {
    let size = match size {
        x if x == 0.0 => {
            return false;
        }
        _ => Size::new(size),
    };
    font_ref
        .with_font(|f| {
            match f
                .color_glyphs()
                .get_with_format(GlyphId::from(glyph_id), ColorGlyphFormat::ColrV1)?
                .bounding_box(coords.normalized_coords.coords(), size)
            {
                Some(bounding_box) => {
                    *clip_box = ClipBox {
                        x_min: bounding_box.x_min,
                        y_min: bounding_box.y_min,
                        x_max: bounding_box.x_max,
                        y_max: bounding_box.y_max,
                    };
                    Some(true)
                }
                _ => None,
            }
        })
        .unwrap_or_default()
}

// Source: src/ports/fontations/src/colr.rs:412-432
pub fn draw_colr_glyph(
    font_ref: &BridgeFontRef,
    coords: &BridgeNormalizedCoords,
    glyph_id: u16,
    color_painter: &mut dyn ColorPainterWrapper,
) -> bool {
    let mut color_painter_impl = ColorPainterImpl {
        color_painter_wrapper: color_painter,
        // In bounds mode, we do not need to track or forward to the client anything below the
        // first clip layer, as the bounds cannot grow after that.
        clip_level: 0,
    };
    font_ref
        .with_font(|f| {
            let paintable = f.color_glyphs().get(GlyphId::from(glyph_id))?;
            paintable
                .paint(coords.normalized_coords.coords(), &mut color_painter_impl)
                .ok()
        })
        .is_some()
}

// Source: src/ports/fontations/src/colr.rs:434-447
pub fn next_color_stop(color_stops: &mut BridgeColorStops, out_stop: &mut ColorStop) -> bool {
    if let Some(color_stop) = color_stops.stops_iterator.next() {
        out_stop.alpha = color_stop.alpha;
        out_stop.stop = color_stop.offset;
        out_stop.palette_index = color_stop.palette_index;
        true
    } else {
        false
    }
}

pub fn num_color_stops(color_stops: &BridgeColorStops) -> usize {
    color_stops.num_stops
}
