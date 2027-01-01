//! Paint replay ABI -> actual cc primitive ownership. Original authored payloads
//! remain in their immutable PaintRecord allocation. Only new cc operations and
//! scalar shader/shape values are allocated; no PaintArtifact is copied.
use super::{
    CpuClipPath, CpuPaintFlags, CpuPaintImage, CpuPaintOp, CpuPaintRecord, PaintOp, PaintRecord,
};
use crate::{
    geometry::{RRectF, RectF, Vector2dF},
    skia_region::SkPath,
};
use paint_artifact::{
    cc::paint::{blend_mode::BlendMode, color::Color4f, tile_mode::TileMode},
    paint_op::PaintOpType as N,
    PaintRect,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct PaintSource {
    record: PaintRecord,
    index: usize,
}
impl PaintSource {
    pub(crate) fn At(record: PaintRecord, index: usize) -> Self {
        assert!(index < record.len());
        Self { record, index }
    }
    pub fn op(&self) -> &PaintOp {
        &self.record.ops()[self.index]
    }
    pub fn record(&self) -> &PaintRecord {
        &self.record
    }
}
/// Actual immutable shader input. The lease resolves the original native image
/// or generated-image owner and its sampling/orientation/container properties.
/// A mask index refers to that same record's resident mask layer, never a copy.
pub enum CpuPaintShader {
    ImagePattern {
        source: PaintSource,
        mask_layer: Option<usize>,
    },
    GeneratedPattern {
        source: PaintSource,
        mask_layer: Option<usize>,
    },
    /// Source: cc/paint/paint_shader.cc:210-224. The shader owns the actual
    /// immutable cc record; neither its commands nor Paint resources are copied.
    PaintRecord {
        record: super::CpuPaintRecord,
        tile_rect: RectF,
        tile_mode_x: TileMode,
        tile_mode_y: TileMode,
        local_matrix: Option<compositor_values::transform::Transform>,
    },
}
impl CpuPaintShader {
    pub fn source(&self) -> Option<(&PaintSource, Option<usize>)> {
        match self {
            Self::ImagePattern { source, mask_layer }
            | Self::GeneratedPattern { source, mask_layer } => Some((source, *mask_layer)),
            Self::PaintRecord { .. } => None,
        }
    }
}
#[derive(Clone, Copy)]
pub enum CpuPaintColorFilter {
    Luma,
}
fn rect(r: PaintRect) -> RectF {
    RectF::FromXYWH(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}
fn rrect(r: PaintRect, radii: paint_input_types::paint_input::PaintCornerRadii) -> RRectF {
    RRectF {
        rect: rect(r),
        corner_radii: [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(|r| Vector2dF::new(r.x as f32, r.y as f32)),
    }
}
fn clip_path(
    path: Arc<paint_artifact::paint_clip_path::PaintPath>,
) -> Arc<CpuClipPath> {
    let authored = paint_artifact::paint_clip_path::PaintClipPath::from_path(path);
    Arc::new(CpuClipPath::FromPaintPath(&authored))
}
fn flags(op: &PaintOp) -> CpuPaintFlags {
    let mut f = CpuPaintFlags::default();
    f.setColor(Color4f::new(
        op.color.red,
        op.color.green,
        op.color.blue,
        op.color.alpha,
    ));
    f.setAntiAlias(op.antialias);
    f.setBlendMode(blend(op.blend_mode));
    f.setDynamicRangeLimit(
        paint_artifact::cc::paint::paint_flags::DynamicRangeLimitMixture::new(
            op.dynamic_range_limit.standard_mix,
            op.dynamic_range_limit.constrained_high_mix,
        ),
    );
    f
}
/// Lower the actual source record once, when ContentDisplayItemList receives
/// it. Native primitive leases preserve blobs, glyphs, paths and resources;
/// compound commands below become an actual cc operation sequence.
pub fn LowerPaintRecord(
    record: PaintRecord,
    values: Arc<dyn super::CpuPaintValueServices>,
) -> Vec<CpuPaintOp> {
    let mut output = Vec::with_capacity(record.len());
    let mut wavy_cache = None;
    for (index, op) in record.ops().iter().enumerate() {
        let source = PaintSource {
            record: record.clone(),
            index,
        };
        match op.r#type {
            // Source: third_party/blink/renderer/platform/graphics/image.cc:245-342.
            // Image::DrawPattern emits DrawRect with its actual image shader,
            // not DrawImageRect. Sampling/tiling remain in the shader value.
            N::kDrawTiledImage => {
                let mut f = flags(op);
                f.setColor(Color4f::new(0., 0., 0., 1.));
                f.shader = Some(Arc::new(
                    DocumentImagePattern(
                        &source,
                        op.resource_id,
                        op.document_image_container_key.as_ref(),
                        op.source_rect,
                        op.tile_rect,
                        op.repeat_x,
                        op.repeat_y,
                        op.tile_spacing.width,
                        op.tile_spacing.height,
                        values.clone(),
                    )
                    .unwrap_or(CpuPaintShader::ImagePattern {
                        source,
                        mask_layer: None,
                    }),
                ));
                output.push(CpuPaintOp::DrawRect(rect(op.rect), f));
            }
            N::kDrawImageRect => {
                if !LowerDocumentImageDraw(&source, values.clone(), &mut output) {
                    output.push(CpuPaintOp::Atom(source));
                }
            }
            N::kDrawGradientRect | N::kDrawTiledGradient => {
                output.extend(source.DrawGradient(None, &values));
            }
            N::kStrokeLine
                if op.decoration_paint_pass != paint_artifact::display_item::DecorationPaintPass::Html =>
            {
                LowerSvgDecoratedLine(source, &mut output)
            }
            N::kStrokeWavyLine => LowerWavy(source, values.clone(), &mut wavy_cache, &mut output),
            N::kDrawMask => LowerMask(source, values.clone(), &mut output),
            N::kDrawBoxShadow => LowerBoxShadow(source, &mut output),
            N::kCustomData => output.push(CpuPaintOp::CustomData(op.custom_data_id)),
            _ => output.push(CpuPaintOp::Atom(source)),
        }
    }
    output
}

// Source: decoration_line_painter.cc:55-100.  SVG stroke PaintFlags apply to
// the filled outline produced by the decoration's own StyledStrokeData.
fn LowerSvgDecoratedLine(source: PaintSource, out: &mut Vec<CpuPaintOp>) {
    use paint_artifact::{
        cc::paint::paint_flags::{Cap, Join},
        paint_clip_path::{Offset, PaintPath, PaintPathCommand, PaintPathFillType, PaintPathVerb},
    };
    let op = source.op();
    let centerline = PaintPath::from_commands(
        vec![
            PaintPathCommand {
                verb: PaintPathVerb::kMoveTo,
                point: Offset {
                    x: op.rect.x,
                    y: op.rect.y,
                },
                ..Default::default()
            },
            PaintPathCommand {
                verb: PaintPathVerb::kLineTo,
                point: Offset {
                    x: op.rect.x + op.rect.width,
                    y: op.rect.y + op.rect.height,
                },
                ..Default::default()
            },
        ],
        PaintPathFillType::Winding,
    );
    let decoration_dash: Vec<f32> = op
        .decoration_dash_intervals
        .iter()
        .map(|value| *value as f32)
        .collect();
    let Some(mut outline) = crate::skia_backend::StrokePath(
        &centerline,
        op.decoration_thickness as f32,
        if op.decoration_round_cap {
            Cap::kRound_Cap
        } else {
            Cap::kButt_Cap
        },
        Join::kMiter_Join,
        4.0,
        &decoration_dash,
        op.decoration_dash_offset as f32,
        0.3,
    ) else {
        return;
    };
    if op.decoration_paint_pass == paint_artifact::display_item::DecorationPaintPass::SvgStroke {
        let dash: Vec<f32> = op
            .dash_intervals
            .iter()
            .map(|value| *value as f32)
            .collect();
        let Some(stroked) = crate::skia_backend::StrokeBackendPath(
            &outline,
            op.stroke_width as f32,
            svg_cap(op.svg_line_cap),
            svg_join(op.svg_line_join),
            op.miter_limit as f32,
            &dash,
            op.dash_offset as f32,
            0.3,
        ) else {
            return;
        };
        outline = stroked;
    }
    out.push(CpuPaintOp::Save);
    if op.is_shadow {
        out.push(CpuPaintOp::Translate(
            op.shadow_offset.x as f32,
            op.shadow_offset.y as f32,
        ));
        if op.blur_radius > 0. {
            let mut ops = paint_artifact::cc::paint::filter_operations::FilterOperations::default();
            ops.Append(
                &paint_artifact::cc::paint::filter_operation::FilterOperation::CreateBlurFilter(
                    (op.blur_radius * 0.5) as f32,
                ),
            );
            let mut layer = CpuPaintFlags::default();
            layer.image_filter = Some(Arc::new(super::CpuOperationsFilter(ops)));
            out.push(CpuPaintOp::SaveLayer {
                bounds: None,
                flags: layer,
            });
        }
    }
    let mut f = flags(op);
    if op.paint_shader.is_some() {
        f.shader = Some(Arc::new(CpuPaintShader::GeneratedPattern {
            source: source.clone(),
            mask_layer: None,
        }));
    }
    out.push(CpuPaintOp::DrawPath {
        path: Arc::new(outline),
        flags: f,
    });
    if op.is_shadow && op.blur_radius > 0. {
        out.push(CpuPaintOp::Restore);
    }
    out.push(CpuPaintOp::Restore);
}
// Source: third_party/blink/renderer/core/paint/decoration_line_painter.cc:
// 24-38,214-238,281-289,306-324,372-387,477-525. The tile is a true
// stroked-path record;
// the decoration itself is a DrawRect with Repeat-X/Decal-Y PaintRecordShader.
#[derive(Clone, Copy, PartialEq)]
struct WavyParams {
    wave: paint_artifact::wavy_geometry::WaveDefinition,
    thickness: f32,
}

struct WavyGeometry {
    params: WavyParams,
    path: paint_artifact::paint_clip_path::PaintPath,
    bounds: [f32; 4],
    tile_record_color: Option<Color4f>,
    tile_record: CpuPaintRecord,
}

fn GetWavyGeometry(
    cache: &mut Option<WavyGeometry>,
    params: WavyParams,
) -> Option<&mut WavyGeometry> {
    if cache
        .as_ref()
        .is_none_or(|geometry| geometry.params != params)
    {
        let path = paint_artifact::wavy_geometry::WavyPath(&params.wave);
        let stroke_bounds = crate::skia_backend::StrokeBounds(&path, params.thickness, 0.3)?;
        *cache = Some(WavyGeometry {
            params,
            path,
            bounds: paint_artifact::wavy_geometry::WavyPatternRect(
                &params.wave,
                [
                    stroke_bounds.x(),
                    stroke_bounds.y(),
                    stroke_bounds.right(),
                    stroke_bounds.bottom(),
                ],
            ),
            tile_record_color: None,
            tile_record: CpuPaintRecord::default(),
        });
    }
    cache.as_mut()
}

impl WavyGeometry {
    fn TileRecord(
        &mut self,
        color: Color4f,
        values: Arc<dyn super::CpuPaintValueServices>,
    ) -> CpuPaintRecord {
        if self.tile_record_color != Some(color) || self.tile_record.is_empty() {
            let [left, top, _, _] = self.bounds;
            let mut tile = super::CpuPaintOpBuffer::new(values);
            tile.push(CpuPaintOp::Translate(-left, -top));
            let mut stroke = CpuPaintFlags::default();
            stroke.setAntiAlias(true);
            stroke.setColor(color);
            stroke.setStyle(paint_artifact::cc::paint::paint_flags::Style::kStroke_Style);
            stroke.setStrokeWidth(self.params.thickness);
            tile.push(CpuPaintOp::DrawPath {
                path: Arc::new(crate::skia_backend::FromPaintPath(&self.path)),
                flags: stroke,
            });
            self.tile_record = CpuPaintRecord::from_buffer(tile);
            self.tile_record_color = Some(color);
        }
        self.tile_record.clone()
    }
}

fn IsSimpleSolidFillPaint(op: &PaintOp) -> bool {
    op.decoration_paint_pass == paint_artifact::display_item::DecorationPaintPass::SvgFill
        && op.paint_shader.is_none()
        && op.canonical_filters.is_empty()
        && !op.is_shadow
        && blend(op.blend_mode) == BlendMode::kSrcOver
}

fn LowerWavy(
    source: PaintSource,
    values: Arc<dyn super::CpuPaintValueServices>,
    cache: &mut Option<WavyGeometry>,
    out: &mut Vec<CpuPaintOp>,
) {
    let op = source.op();
    let thickness = if op.decoration_thickness > 0.0 {
        op.decoration_thickness as f32
    } else {
        op.stroke_width as f32
    };
    let wave = ResolvedWavyDefinition(op, thickness);
    let Some(geometry) = GetWavyGeometry(cache, WavyParams { wave, thickness }) else {
        return;
    };
    if op.decoration_paint_pass == paint_artifact::display_item::DecorationPaintPass::SvgStroke
        || (op.decoration_paint_pass == paint_artifact::display_item::DecorationPaintPass::SvgFill
            && !IsSimpleSolidFillPaint(op))
    {
        LowerSvgWavy(source, &wave, thickness, geometry.bounds, out);
        return;
    }
    let [left, top, right, bottom] = geometry.bounds;
    let record = geometry.TileRecord(
        Color4f::new(op.color.red, op.color.green, op.color.blue, op.color.alpha),
        values,
    );
    let mut f = CpuPaintFlags::default();
    f.setAntiAlias(true);
    f.shader = Some(Arc::new(CpuPaintShader::PaintRecord {
        record,
        tile_rect: RectF::FromXYWH(0., 0., right - left, bottom - top),
        tile_mode_x: TileMode::kRepeat,
        tile_mode_y: TileMode::kDecal,
        local_matrix: None,
    }));
    out.push(CpuPaintOp::Save);
    if op.is_shadow {
        out.push(CpuPaintOp::Translate(
            op.shadow_offset.x as f32,
            op.shadow_offset.y as f32,
        ));
        if op.blur_radius > 0. {
            let mut ops = paint_artifact::cc::paint::filter_operations::FilterOperations::default();
            ops.Append(
                &paint_artifact::cc::paint::filter_operation::FilterOperation::CreateBlurFilter(
                    (op.blur_radius * 0.5) as f32,
                ),
            );
            let mut layer = CpuPaintFlags::default();
            layer.image_filter = Some(Arc::new(super::CpuOperationsFilter(ops)));
            out.push(CpuPaintOp::SaveLayer {
                bounds: None,
                flags: layer,
            });
        }
    }
    let vertical = op.rect.width == 0. && op.rect.height != 0.;
    if vertical {
        // The producer's vertical line is the same native local line after the
        // writing-mode rotation. Source line_relative_rect.cc:19–82 maps
        // the line-relative inline axis down and block axis left for both
        // supported vertical modes; op.rect already supplies its physical origin.
        // Express that same rotation as a real cc matrix.
        let mut matrix = [0.; 16];
        matrix[1] = 1.;
        matrix[4] = -1.;
        matrix[10] = 1.;
        matrix[15] = 1.;
        matrix[12] = op.rect.x;
        matrix[13] = op.rect.y;
        out.push(CpuPaintOp::Concat(
            compositor_values::transform::Transform::FromColMajor(&matrix),
        ));
        out.push(CpuPaintOp::Translate(left, top + op.wavy_offset as f32));
    } else {
        out.push(CpuPaintOp::Translate(
            op.rect.x as f32 + left,
            op.rect.y as f32 + top + op.wavy_offset as f32,
        ));
    }
    out.push(CpuPaintOp::DrawRect(
        RectF::FromXYWH(
            0.,
            0.,
            if vertical {
                op.rect.height as f32
            } else {
                op.rect.width as f32
            },
            bottom - top,
        ),
        f,
    ));
    if op.is_shadow && op.blur_radius > 0. {
        out.push(CpuPaintOp::Restore);
    }
    out.push(CpuPaintOp::Restore);
}

// Source: decoration_line_painter.cc:240-272,291-304,325-370,484-500.
// The first stroke creates the wavy ribbon outline.  An SVG stroke pass then
// strokes that outline a second time with the SVG paint's geometry and dash
// effect; an SVG fill pass draws the first outline directly.
fn LowerSvgWavy(
    source: PaintSource,
    wave: &paint_artifact::wavy_geometry::WaveDefinition,
    thickness: f32,
    bounds: [f32; 4],
    out: &mut Vec<CpuPaintOp>,
) {
    use paint_artifact::cc::paint::paint_flags::{Cap, Join};
    let op = source.op();
    let vertical = op.rect.width == 0. && op.rect.height != 0.;
    let width = if vertical {
        op.rect.height as f32
    } else {
        op.rect.width as f32
    };
    let centerline = paint_artifact::wavy_geometry::WavyCenterlinePath(
        wave,
        width,
        paint_artifact::paint_clip_path::Offset {
            x: 0.0,
            y: op.wavy_offset + 0.5,
        },
    );
    let Some(mut outline) = crate::skia_backend::StrokePath(
        &centerline,
        thickness,
        Cap::kButt_Cap,
        Join::kMiter_Join,
        4.0,
        &[],
        0.0,
        0.3,
    ) else {
        return;
    };
    if op.decoration_paint_pass == paint_artifact::display_item::DecorationPaintPass::SvgStroke {
        let dash: Vec<f32> = op
            .dash_intervals
            .iter()
            .map(|value| *value as f32)
            .collect();
        let Some(stroked) = crate::skia_backend::StrokeBackendPath(
            &outline,
            op.stroke_width as f32,
            svg_cap(op.svg_line_cap),
            svg_join(op.svg_line_join),
            op.miter_limit as f32,
            &dash,
            op.dash_offset as f32,
            0.3,
        ) else {
            return;
        };
        outline = stroked;
    }

    let [_, top, _, bottom] = bounds;
    let svg_outset =
        if op.decoration_paint_pass == paint_artifact::display_item::DecorationPaintPass::SvgStroke {
            op.stroke_width as f32 * 0.5
        } else {
            0.0
        };
    out.push(CpuPaintOp::Save);
    if op.is_shadow {
        out.push(CpuPaintOp::Translate(
            op.shadow_offset.x as f32,
            op.shadow_offset.y as f32,
        ));
        if op.blur_radius > 0. {
            let mut ops = paint_artifact::cc::paint::filter_operations::FilterOperations::default();
            ops.Append(
                &paint_artifact::cc::paint::filter_operation::FilterOperation::CreateBlurFilter(
                    (op.blur_radius * 0.5) as f32,
                ),
            );
            let mut layer = CpuPaintFlags::default();
            layer.image_filter = Some(Arc::new(super::CpuOperationsFilter(ops)));
            out.push(CpuPaintOp::SaveLayer {
                bounds: None,
                flags: layer,
            });
        }
    }
    if vertical {
        let mut matrix = [0.; 16];
        matrix[1] = 1.;
        matrix[4] = -1.;
        matrix[10] = 1.;
        matrix[15] = 1.;
        matrix[12] = op.rect.x;
        matrix[13] = op.rect.y;
        out.push(CpuPaintOp::Concat(
            compositor_values::transform::Transform::FromColMajor(&matrix),
        ));
    } else {
        out.push(CpuPaintOp::Translate(op.rect.x as f32, op.rect.y as f32));
    }
    out.push(CpuPaintOp::ClipRect {
        rect: RectF::FromXYWH(
            0.0,
            top + op.wavy_offset as f32 - svg_outset,
            width,
            bottom - top + 2.0 * svg_outset,
        ),
        difference: false,
        antialias: false,
    });
    let mut f = flags(op);
    if op.paint_shader.is_some() {
        f.shader = Some(Arc::new(CpuPaintShader::GeneratedPattern {
            source: source.clone(),
            mask_layer: None,
        }));
    }
    out.push(CpuPaintOp::DrawPath {
        path: Arc::new(outline),
        flags: f,
    });
    if op.is_shadow && op.blur_radius > 0. {
        out.push(CpuPaintOp::Restore);
    }
    out.push(CpuPaintOp::Restore);
}

fn svg_cap(value: paint_input_types::paint_input::SvgStrokeLineCap) -> paint_artifact::cc::paint::paint_flags::Cap {
    use paint_artifact::cc::paint::paint_flags::Cap;
    match value {
        paint_input_types::paint_input::SvgStrokeLineCap::kButt => Cap::kButt_Cap,
        paint_input_types::paint_input::SvgStrokeLineCap::kRound => Cap::kRound_Cap,
        paint_input_types::paint_input::SvgStrokeLineCap::kSquare => Cap::kSquare_Cap,
    }
}

fn svg_join(value: paint_input_types::paint_input::SvgStrokeLineJoin) -> paint_artifact::cc::paint::paint_flags::Join {
    use paint_artifact::cc::paint::paint_flags::Join;
    match value {
        paint_input_types::paint_input::SvgStrokeLineJoin::kMiter => Join::kMiter_Join,
        paint_input_types::paint_input::SvgStrokeLineJoin::kRound => Join::kRound_Join,
        paint_input_types::paint_input::SvgStrokeLineJoin::kBevel => Join::kBevel_Join,
    }
}

fn ResolvedWavyDefinition(op: &PaintOp, thickness: f32) -> paint_artifact::wavy_geometry::WaveDefinition {
    if op.wavy_wavelength > 0.
        && op.wavy_wavelength.is_finite()
        && op.wavy_control_point_distance.is_finite()
        && op.wavy_phase.is_finite()
    {
        paint_artifact::wavy_geometry::WaveDefinition {
            wavelength: op.wavy_wavelength as f32,
            control_point_distance: op.wavy_control_point_distance as f32,
            phase: op.wavy_phase as f32,
        }
    } else {
        paint_artifact::wavy_geometry::MakeWave(thickness)
    }
}

#[cfg(test)]
mod wavy_tests {
    use super::*;

    #[test]
    fn retained_custom_wave_precedes_default_wave_resolution() {
        let mut op = PaintOp::default();
        op.wavy_wavelength = 6.0;
        op.wavy_control_point_distance = 5.0;
        op.wavy_phase = -4.5;
        let wave = ResolvedWavyDefinition(&op, 2.0);
        assert_eq!(wave.wavelength, 6.0);
        assert_eq!(wave.control_point_distance, 5.0);
        assert_eq!(wave.phase, -4.5);

        op.wavy_wavelength = 0.0;
        assert_eq!(
            ResolvedWavyDefinition(&op, 2.0),
            paint_artifact::wavy_geometry::MakeWave(2.0)
        );
    }

    #[test]
    fn simple_svg_fill_excludes_effectful_paint_flags() {
        let mut op = PaintOp {
            decoration_paint_pass: paint_artifact::display_item::DecorationPaintPass::SvgFill,
            ..PaintOp::default()
        };
        assert!(IsSimpleSolidFillPaint(&op));

        op.is_shadow = true;
        assert!(!IsSimpleSolidFillPaint(&op));
        op.is_shadow = false;
        op.blend_mode = paint_artifact::paint_property_tree::PaintBlendMode::kMultiply;
        assert!(!IsSimpleSolidFillPaint(&op));
        op.blend_mode = paint_artifact::paint_property_tree::PaintBlendMode::kNormal;
        op.paint_shader = Some(Default::default());
        assert!(!IsSimpleSolidFillPaint(&op));
    }

}

/// Source: cc/paint/paint_shader.cc:210-224 and cc/paint/paint_record.h:23-34.
/// Reuse the same buffer across draws and commits while a record or shader
/// still owns it. The buffer owns its value services, so the reverse link
/// must be weak. Keep it with those services, never on the renderer thread.
#[derive(Default)]
pub struct DocumentImageRecordCache {
    entries: std::sync::Mutex<Vec<DocumentImageEntry>>,
}

struct DocumentImageEntry {
    source: PaintRecord,
    buffer: std::sync::Weak<super::CpuPaintOpBuffer, memory_allocator::MemoryAllocator>,
}

fn LoweredDocumentImageRecord(
    source: PaintRecord,
    values: Arc<dyn super::CpuPaintValueServices>,
) -> CpuPaintRecord {
    let Some(cache) = values.DocumentImageRecords() else {
        return CpuPaintRecord::from_source(source, values);
    };
    let lookup = |entries: &mut [DocumentImageEntry]| {
        let index = entries.iter().position(|entry| entry.source.SameSource(&source))?;
        let buffer = entries[index].buffer.upgrade()?;
        entries[..=index].rotate_right(1);
        Some(CpuPaintRecord::Buffer(buffer))
    };
    if let Some(record) = lookup(&mut cache.entries.lock().unwrap()) {
        return record;
    }

    // Nested SVG images can lower more records through the same services.
    // Drop the lock during conversion, then reuse any concurrent publication.
    let lowered = CpuPaintRecord::from_source(source.clone(), values.clone());
    if let CpuPaintRecord::Buffer(buffer) = &lowered {
        let mut entries = cache.entries.lock().unwrap();
        if let Some(record) = lookup(&mut entries) {
            return record;
        }
        entries.retain(|entry| entry.buffer.strong_count() != 0);
        entries.insert(0, DocumentImageEntry { source, buffer: Arc::downgrade(buffer) });
        entries.truncate(16);
    }
    lowered
}

/// Source: third_party/blink/renderer/core/svg/graphics/svg_image.cc:283-297
/// (DrawForContainer) and 513-565 (DrawInternal). An SVG image drawn by
/// Image::Draw is not rasterized into an image or a picture shader: Blink
/// clips to the enclosing destination rect, concatenates the source-to-dest
/// rect mapping and plays the document's PaintRecord with drawPicture, so the
/// vector content rasterizes directly into the destination exactly as the
/// same content inlined in the page does. Returns false while the exact
/// per-container record is not published yet (the provisional frame keeps
/// the empty Atom draw).
fn LowerDocumentImageDraw(
    source: &PaintSource,
    values: Arc<dyn super::CpuPaintValueServices>,
    out: &mut Vec<CpuPaintOp>,
) -> bool {
    let op = source.op();
    let Ok(image) = CpuPaintImage::FromPaintResourceForContainer(
        source.record(),
        op.resource_id,
        op.document_image_container_key.as_ref(),
    ) else {
        return false;
    };
    let Some(record_image) = image.0.GetPaintRecord() else {
        return false;
    };
    let source_rect = op.source_rect;
    let dst_rect = op.rect;
    if source_rect.width <= 0.
        || source_rect.height <= 0.
        || dst_rect.width <= 0.
        || dst_rect.height <= 0.
        || record_image.intrinsic_size.width() <= 0.
        || record_image.intrinsic_size.height() <= 0.
        || record_image.record_size.width() <= 0.
        || record_image.record_size.height() <= 0.
    {
        return false;
    }
    // DrawForContainer: the record is laid out at the (rounded) container
    // size; the residual scale maps the source rect into record space.
    let record_per_source_x =
        f64::from(record_image.record_size.width() / record_image.intrinsic_size.width());
    let record_per_source_y =
        f64::from(record_image.record_size.height() / record_image.intrinsic_size.height());
    let src_x = source_rect.x * record_per_source_x;
    let src_y = source_rect.y * record_per_source_y;
    let src_width = source_rect.width * record_per_source_x;
    let src_height = source_rect.height * record_per_source_y;
    // SkM44::RectToRect(unzoomed_src_rect, dst_rect).
    let scale_x = dst_rect.width / src_width;
    let scale_y = dst_rect.height / src_height;
    if !scale_x.is_finite() || !scale_y.is_finite() || scale_x == 0. || scale_y == 0. {
        return false;
    }
    let mut src_to_dst = [0.; 16];
    src_to_dst[0] = scale_x;
    src_to_dst[5] = scale_y;
    src_to_dst[10] = 1.;
    src_to_dst[15] = 1.;
    src_to_dst[12] = dst_rect.x - src_x * scale_x;
    src_to_dst[13] = dst_rect.y - src_y * scale_y;
    // DrawNeedsLayer: an image draw's flags carry no alpha or color filter
    // here; only a non-source-over blend mode needs the isolating layer.
    let needs_layer = blend(op.blend_mode) != BlendMode::kSrcOver;
    if needs_layer {
        let mut layer = CpuPaintFlags::default();
        layer.setBlendMode(blend(op.blend_mode));
        out.push(CpuPaintOp::SaveLayer {
            bounds: Some(rect(dst_rect)),
            flags: layer,
        });
    }
    out.push(CpuPaintOp::Save);
    // canvas->clipRect(gfx::RectToSkRect(gfx::ToEnclosingRect(dst_rect))):
    // SkCanvas::clipRect's default is a non-anti-aliased clip.
    let left = dst_rect.x.floor();
    let top = dst_rect.y.floor();
    let right = (dst_rect.x + dst_rect.width).ceil();
    let bottom = (dst_rect.y + dst_rect.height).ceil();
    out.push(CpuPaintOp::ClipRect {
        rect: RectF::FromXYWH(
            left as f32,
            top as f32,
            (right - left) as f32,
            (bottom - top) as f32,
        ),
        difference: false,
        antialias: false,
    });
    out.push(CpuPaintOp::Concat(
        compositor_values::transform::Transform::FromColMajor(&src_to_dst),
    ));
    out.push(CpuPaintOp::DrawRecord(LoweredDocumentImageRecord(
        record_image.record,
        values,
    )));
    out.push(CpuPaintOp::Restore);
    if needs_layer {
        out.push(CpuPaintOp::Restore);
    }
    true
}

impl PaintSource {
    /// Source: core/paint/box_painter_base.cc:719-740,803-874 and
    /// platform/graphics/gradient_generated_image.cc:33-61. The gradient
    /// is already resolved in the first tile's paint coordinates.
    fn DrawGradient(
        self,
        mask_layer: Option<usize>,
        values: &Arc<dyn super::CpuPaintValueServices>,
    ) -> Option<CpuPaintOp> {
        let op = self.op();
        let (mut dest, tile, repeat_x, repeat_y, spacing, mut fill) = match mask_layer {
            Some(index) => {
                let layer = &op.mask_layers[index];
                (
                    layer.clip_rect,
                    layer.tile_rect,
                    layer.repeat_x,
                    layer.repeat_y,
                    layer.tile_spacing,
                    CpuPaintFlags::default(),
                )
            }
            None => (
                op.rect,
                op.tile_rect,
                op.repeat_x,
                op.repeat_y,
                op.tile_spacing,
                flags(op),
            ),
        };
        // BackgroundImageGeometry::SetNoRepeatX/Y (background_image_geometry.cc:
        // 111-177). Mask and table clips can extend beyond a non-repeating axis.
        if !repeat_x {
            dest = dest.intersection(PaintRect {
                y: dest.y,
                height: dest.height,
                ..tile
            });
        }
        if !repeat_y {
            dest = dest.intersection(PaintRect {
                x: dest.x,
                width: dest.width,
                ..tile
            });
        }
        if tile.is_empty() || dest.is_empty() {
            return None;
        }

        fill.setColor(Color4f::new(0., 0., 0., 1.));
        let gradient = Arc::new(CpuPaintShader::GeneratedPattern {
            source: self,
            mask_layer,
        });
        if tile.contains(dest) {
            fill.shader = Some(gradient);
        } else {
            // GeneratedImage::DrawPattern/CreateShader (generated_image.cc:43-83).
            // Record DrawTile once in image space. The transparent remainder
            // of the record is the gap for 'space'. Only the outer draw blends
            // into the destination. Repeating the picture is independent of
            // the gradient's own spread mode.
            let mut record = super::CpuPaintOpBuffer::new(values.clone());
            let (x, y) = (tile.x as f32, tile.y as f32);
            record.push(CpuPaintOp::Translate(-x, -y));
            let mut paint = CpuPaintFlags::default();
            paint.setAntiAlias(true);
            paint.shader = Some(gradient);
            record.push(CpuPaintOp::DrawRect(rect(tile), paint));
            let mut phase = compositor_values::transform::Transform::default();
            phase.transform_mut().Translate3d(x, y, 0.);
            fill.shader = Some(Arc::new(CpuPaintShader::PaintRecord {
                record: CpuPaintRecord::from_buffer(record),
                tile_rect: RectF::FromXYWH(
                    0.,
                    0.,
                    (tile.width + spacing.width) as f32,
                    (tile.height + spacing.height) as f32,
                ),
                tile_mode_x: TileMode::kRepeat,
                tile_mode_y: TileMode::kRepeat,
                local_matrix: Some(phase),
            }));
        }
        Some(CpuPaintOp::DrawRect(rect(dest), fill))
    }
}

fn DocumentImagePattern(
    source: &PaintSource,
    resource_id: u64,
    container: Option<&image_resource::ContainerKey>,
    source_rect: PaintRect,
    tile_rect: PaintRect,
    repeat_x: bool,
    repeat_y: bool,
    spacing_width: f64,
    spacing_height: f64,
    values: Arc<dyn super::CpuPaintValueServices>,
) -> Option<CpuPaintShader> {
    // Page may publish a provisional artifact while a document image's exact
    // per-use container recording is still being produced. The frame marks
    // that state and schedules a normal repaint when the resource arrives.
    // Keep this draw empty for the provisional frame instead of turning a
    // recoverable image miss into a compositor-thread panic.
    let image =
        CpuPaintImage::FromPaintResourceForContainer(source.record(), resource_id, container)
            .ok()?;
    let record_image = image.0.GetPaintRecord()?;
    if source_rect.width <= 0.
        || source_rect.height <= 0.
        || tile_rect.width <= 0.
        || tile_rect.height <= 0.
        || record_image.intrinsic_size.width() <= 0.
        || record_image.intrinsic_size.height() <= 0.
        || record_image.record_size.width() <= 0.
        || record_image.record_size.height() <= 0.
    {
        return None;
    }
    let record_per_source_x =
        f64::from(record_image.record_size.width() / record_image.intrinsic_size.width());
    let record_per_source_y =
        f64::from(record_image.record_size.height() / record_image.intrinsic_size.height());
    let record_source_x = source_rect.x * record_per_source_x;
    let record_source_y = source_rect.y * record_per_source_y;
    let record_source_width = source_rect.width * record_per_source_x;
    let record_source_height = source_rect.height * record_per_source_y;
    let scale_x = tile_rect.width / record_source_width;
    let scale_y = tile_rect.height / record_source_height;
    if !scale_x.is_finite() || !scale_y.is_finite() || scale_x == 0. || scale_y == 0. {
        return None;
    }
    // Image::DrawPattern maps source coordinates into the first destination
    // tile, then applies repeat/decal independently. Include authored spacing in
    // the picture-shader tile bounds; the document record leaves that tail
    // transparent, matching the bitmap pattern path.
    let mut matrix = [0.; 16];
    matrix[0] = scale_x;
    matrix[5] = scale_y;
    matrix[10] = 1.;
    matrix[15] = 1.;
    matrix[12] = tile_rect.x - record_source_x * scale_x;
    matrix[13] = tile_rect.y - record_source_y * scale_y;
    let tile_width = record_source_width + spacing_width / scale_x;
    let tile_height = record_source_height + spacing_height / scale_y;
    Some(CpuPaintShader::PaintRecord {
        record: LoweredDocumentImageRecord(record_image.record, values),
        tile_rect: RectF::FromXYWH(
            record_source_x as f32,
            record_source_y as f32,
            tile_width.max(record_source_width) as f32,
            tile_height.max(record_source_height) as f32,
        ),
        tile_mode_x: if repeat_x {
            TileMode::kRepeat
        } else {
            TileMode::kDecal
        },
        tile_mode_y: if repeat_y {
            TileMode::kRepeat
        } else {
            TileMode::kDecal
        },
        local_matrix: Some(compositor_values::transform::Transform::FromColMajor(&matrix)),
    })
}

fn LowerMask(
    source: PaintSource,
    values: Arc<dyn super::CpuPaintValueServices>,
    out: &mut Vec<CpuPaintOp>,
) {
    use paint_input_types::paint_input::{PaintMaskComposite as Composite, PaintMaskMode as Mode};
    let op = source.op();
    // Source: third_party/blink/renderer/core/paint/box_painter_base.cc:1335-1425,1777-1795.
    // PaintMaskImages/PaintFillLayer: isolated mask plane, back-to-front fill
    // layers; the final owning effect's DstIn is a separate source operation.
    out.push(CpuPaintOp::SaveLayer {
        bounds: None,
        flags: CpuPaintFlags::default(),
    });
    for (index, layer) in op.mask_layers.iter().enumerate().rev() {
        if layer.resource_id == 0 && layer.paint_shader.is_none() {
            continue;
        }
        let mut f = CpuPaintFlags::default();
        f.setBlendMode(if index + 1 == op.mask_layers.len() {
            BlendMode::kSrcOver
        } else {
            match layer.composite {
                Composite::kAdd => BlendMode::kSrcOver,
                Composite::kSubtract => BlendMode::kSrcOut,
                Composite::kIntersect => BlendMode::kSrcIn,
                Composite::kExclude => BlendMode::kXor,
            }
        });
        if layer.mode == Mode::kLuminance {
            f.color_filter = Some(CpuPaintColorFilter::Luma);
        }
        out.push(CpuPaintOp::SaveLayer {
            bounds: None,
            flags: f,
        });
        if layer.clip_radii.HasRadius() {
            out.push(CpuPaintOp::ClipPath {
                path: clip_path(paint_artifact::paint_clip_path::rounded_bounds(
                    layer.clip_rect,
                    layer.clip_radii,
                )),
                difference: false,
                antialias: true,
            });
        } else {
            // Source clips rectangular mask layers with clipRect. Building an
            // equivalent zero-radius path changes the translated replay route
            // and may collapse the mask clip before its save-layer is restored.
            out.push(CpuPaintOp::ClipRect {
                rect: rect(layer.clip_rect),
                difference: false,
                antialias: false,
            });
        }
        if layer.paint_shader.as_ref().is_some_and(|shader| {
            shader.kind != paint_input_types::paint_input::PaintShaderKind::kPattern
        }) {
            out.extend(source.clone().DrawGradient(Some(index), &values));
            out.push(CpuPaintOp::Restore);
            continue;
        }
        let mut f = CpuPaintFlags::default();
        f.shader = Some(Arc::new(if layer.paint_shader.is_some() {
            CpuPaintShader::GeneratedPattern {
                source: source.clone(),
                mask_layer: Some(index),
            }
        } else if let Some(shader) = DocumentImagePattern(
            &source,
            layer.resource_id,
            layer.document_image_container_key.as_ref(),
            layer.source_rect,
            layer.tile_rect,
            layer.repeat_x,
            layer.repeat_y,
            layer.tile_spacing.width,
            layer.tile_spacing.height,
            values.clone(),
        ) {
            shader
        } else {
            CpuPaintShader::ImagePattern {
                source: source.clone(),
                mask_layer: Some(index),
            }
        }));
        out.push(CpuPaintOp::DrawRect(rect(layer.clip_rect), f));
        out.push(CpuPaintOp::Restore);
    }
    out.push(CpuPaintOp::Restore);
}
fn LowerBoxShadow(source: PaintSource, out: &mut Vec<CpuPaintOp>) {
    use paint_artifact::cc::paint::draw_looper::{kOverrideAlphaFlag, DrawLooperBuilder, Point};
    let op = source.op();
    // Source: third_party/blink/renderer/core/paint/box_painter_base.cc:276-377,502-578.
    let mut builder = DrawLooperBuilder::default();
    builder.AddShadow(
        Point {
            x: op.shadow_offset.x as f32,
            y: op.shadow_offset.y as f32,
        },
        (op.blur_radius * 0.5) as f32,
        Color4f::new(op.color.red, op.color.green, op.color.blue, op.color.alpha),
        kOverrideAlphaFlag,
        false,
    );
    let mut f = CpuPaintFlags::default();
    f.setAntiAlias(op.antialias);
    f.looper = Some(builder.Detach());
    out.push(CpuPaintOp::Save);
    if op.inset {
        let inner = rrect(op.rect, op.corner_radii);
        let mut hole = inner;
        OutsetWithCornerCorrection(&mut hole, -(op.spread as f32));
        if hole.rect.width() <= 0. || hole.rect.height() <= 0. {
            f.looper = None;
            f.setColor(Color4f::new(
                op.color.red,
                op.color.green,
                op.color.blue,
                op.color.alpha,
            ));
            out.push(CpuPaintOp::DrawRRect(inner, f));
        } else {
            out.push(CpuPaintOp::ClipPath {
                path: clip_path(paint_artifact::paint_clip_path::rounded_bounds(
                    op.rect,
                    op.corner_radii,
                )),
                difference: false,
                antialias: true,
            });
            let blur = op.blur_radius as f32;
            let extra = blur + (-(op.spread as f32)).max(0.);
            let mut outer = rect(op.rect);
            outer = RectF::FromXYWH(
                outer.x() - extra,
                outer.y() - extra,
                outer.width() + 2. * extra,
                outer.height() + 2. * extra,
            );
            let ox = op.shadow_offset.x as f32;
            let oy = op.shadow_offset.y as f32;
            let left = outer.x().min(outer.x() - ox);
            let top = outer.y().min(outer.y() - oy);
            let right = outer.right().max(outer.right() - ox);
            let bottom = outer.bottom().max(outer.bottom() - oy);
            let outer = RRectF {
                rect: RectF::FromXYWH(left, top, right - left, bottom - top),
                corner_radii: [Vector2dF::default(); 4],
            };
            f.setColor(Color4f::new(
                op.color.red,
                op.color.green,
                op.color.blue,
                1.,
            ));
            out.push(CpuPaintOp::DrawDRRect {
                outer,
                inner: hole,
                flags: f,
            });
        }
    } else {
        let mut hole = op.rect;
        let mut radii = op.inner_corner_radii;
        if op.shadow_has_opaque_background {
            hole.x += 1.;
            hole.y += 1.;
            hole.width -= 2.;
            hole.height -= 2.;
            for r in [
                &mut radii.top_left,
                &mut radii.top_right,
                &mut radii.bottom_left,
                &mut radii.bottom_right,
            ] {
                r.x = (r.x - 1.).max(0.);
                r.y = (r.y - 1.).max(0.);
            }
        }
        if hole.width > 0. && hole.height > 0. {
            out.push(CpuPaintOp::ClipPath {
                path: clip_path(paint_artifact::paint_clip_path::rounded_bounds(hole, radii)),
                difference: true,
                antialias: true,
            });
        }
        let casting = PaintRect {
            x: op.rect.x - op.spread,
            y: op.rect.y - op.spread,
            width: op.rect.width + 2. * op.spread,
            height: op.rect.height + 2. * op.spread,
        };
        if casting.width > 0. && casting.height > 0. {
            out.push(CpuPaintOp::DrawRRect(rrect(casting, op.corner_radii), f));
        }
    }
    out.push(CpuPaintOp::Restore);
}
// Source: third_party/blink/renderer/platform/geometry/float_rounded_rect.cc:133-191,209-219,289-307.
fn OutsetWithCornerCorrection(value: &mut RRectF, outset: f32) {
    if outset == 0. {
        return;
    }
    let size = value.rect.size();
    value.rect = RectF::FromXYWH(
        value.rect.x() - outset,
        value.rect.y() - outset,
        value.rect.width() + 2. * outset,
        value.rect.height() + 2. * outset,
    );
    if !size.IsEmpty() {
        for corner in &mut value.corner_radii {
            if corner.x() == 0. && corner.y() == 0. {
                continue;
            }
            let coverage = 2. * (corner.x() / size.width()).min(corner.y() / size.height());
            let adjust = |radius: f32| {
                if radius > outset || coverage > 1. {
                    radius + outset
                } else {
                    let ratio = radius / outset;
                    radius + outset * (1. - (1. - ratio).powi(3) * (1. - coverage.powi(3)))
                }
            };
            *corner = Vector2dF::new(adjust(corner.x()), adjust(corner.y()));
        }
    }
    let horizontal = (value.corner_radii[0].x() + value.corner_radii[1].x())
        .max(value.corner_radii[3].x() + value.corner_radii[2].x());
    let vertical = (value.corner_radii[0].y() + value.corner_radii[3].y())
        .max(value.corner_radii[1].y() + value.corner_radii[2].y());
    let mut factor = 1f32;
    if horizontal > value.rect.width() {
        factor = factor.min(value.rect.width() / horizontal);
    }
    if vertical > value.rect.height() {
        factor = factor.min(value.rect.height() / vertical);
    }
    for corner in &mut value.corner_radii {
        *corner = Vector2dF::new(corner.x() * factor, corner.y() * factor);
    }
}

fn blend(m: paint_artifact::paint_property_tree::PaintBlendMode) -> BlendMode {
    use paint_artifact::paint_property_tree::PaintBlendMode::*;
    match m {
        kNormal => BlendMode::kSrcOver,
        kPlusLighter => BlendMode::kPlus,
        kMultiply => BlendMode::kMultiply,
        kScreen => BlendMode::kScreen,
        kOverlay => BlendMode::kOverlay,
        kDarken => BlendMode::kDarken,
        kLighten => BlendMode::kLighten,
        kColorDodge => BlendMode::kColorDodge,
        kColorBurn => BlendMode::kColorBurn,
        kHardLight => BlendMode::kHardLight,
        kSoftLight => BlendMode::kSoftLight,
        kDifference => BlendMode::kDifference,
        kExclusion => BlendMode::kExclusion,
        kHue => BlendMode::kHue,
        kSaturation => BlendMode::kSaturation,
        kColor => BlendMode::kColor,
        kLuminosity => BlendMode::kLuminosity,
    }
}
