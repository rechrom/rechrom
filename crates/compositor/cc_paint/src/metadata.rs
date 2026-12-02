//! Actual Paint value projections consumed by the canonical metadata owner.
//! No traversal summary is rebuilt when a getter is called: analysis happens
//! once at insertion, and nested queries borrow their resident buffer metadata.
use super::*;
use crate::{geometry::Path as _, skia_backend::RecordSkiaBackend};
use compositor_values::surface_id::ContentColorUsage;
use paint_artifact::cc::paint::{
    paint_flags::{Cap, Style},
    paint_op::{MetadataFlags, PaintOpMetadata, PaintOpMetadataFields},
    paint_op_buffer::PaintOpBufferMetadata,
    paint_op_buffer_iterator::{PaintOpType, PaintOpView},
};

pub fn visit_shader_images(
    shader: &paint_input_types::paint_input::PaintShader,
    visit: &mut dyn FnMut(u64),
) {
    if let Some(pattern) = &shader.pattern {
        visit_pattern_images(&pattern.commands, visit);
    } else if shader.kind == paint_input_types::paint_input::PaintShaderKind::kPattern
        && shader.resource_id != 0
    {
        // cc/paint/paint_shader.cc:319-349.  kImage directly owns one
        // PaintImage, whereas kPaintRecord recursively reports images in its
        // record.  A vector SVG pattern's resource_id is only its paint-server
        // identity and must not be looked up in PaintResources.
        visit(shader.resource_id);
    }
}
fn visit_pattern_images(
    commands: &[paint_input_types::paint_input::SvgPatternCommand],
    visit: &mut dyn FnMut(u64),
) {
    use paint_input_types::paint_input::SvgPatternCommand::*;
    for command in commands {
        match command {
            DrawImage(image) => {
                if image.resource_id != 0 {
                    visit(image.resource_id);
                }
            }
            DrawShape(shape) | DrawGlyph(shape) => {
                if let Some(shader) = &shape.fill_server {
                    visit_shader_images(shader, visit);
                }
                if let Some(shader) = &shape.stroke_server {
                    visit_shader_images(shader, visit);
                }
            }
            DrawText(text) => {
                if let Some(shader) = &text.paint.fill_server {
                    visit_shader_images(shader, visit);
                }
                if let Some(shader) = &text.paint.stroke_server {
                    visit_shader_images(shader, visit);
                }
            }
            SaveLayerMask(mask) => visit_pattern_images(&mask.commands, visit),
            _ => {}
        }
    }
}
pub fn shader_image_id<R: RecordSkiaBackend>(
    shader: &CpuPaintShader<R>,
) -> Option<(&PaintRecord, u64)> {
    let (source, mask) = shader.source()?;
    let resource = mask.map_or(source.op().resource_id, |i| {
        source.op().mask_layers[i].resource_id
    });
    match shader {
        CpuPaintShader::ImagePattern { .. } => Some((source.record(), resource)),
        _ => None,
    }
}
pub fn shader_has_images<R: RecordSkiaBackend>(shader: &CpuPaintShader<R>) -> bool {
    if shader_image_id(shader).is_some() {
        return true;
    }
    if let CpuPaintShader::PaintRecord { record, .. } = shader {
        return record
            .buffer()
            .is_some_and(|b| b.canonical_metadata().has_discardable_images());
    }
    let (source, mask) = shader.source().expect("native shader variant");
    let shader = mask.map_or(source.op().paint_shader.as_ref(), |i| {
        source.op().mask_layers[i].paint_shader.as_ref()
    });
    let mut result = false;
    if let Some(shader) = shader {
        visit_shader_images(shader, &mut |_| result = true);
    }
    result
}
pub fn flags<R: RecordSkiaBackend>(op: CpuPaintOpRef<'_, R>) -> Option<&CpuPaintFlags<R>> {
    match op {
        CpuPaintOpRef::Converted(
            CpuPaintOp::DrawPath { flags: f, .. }
            | CpuPaintOp::DrawRect(_, f)
            | CpuPaintOp::DrawRRect(_, f)
            | CpuPaintOp::DrawDRRect { flags: f, .. }
            | CpuPaintOp::SaveLayer { flags: f, .. }
            | CpuPaintOp::SaveLayerFilters { flags: f, .. },
        ) => Some(f),
        _ => None,
    }
}
pub fn image_usage(
    record: &PaintRecord,
    resource: u64,
    usage: &mut ContentColorUsage,
) -> bool {
    // Canvas snapshots are eager StaticBitmapImage-style resources. Chromium's
    // PaintOpBuffer metadata only marks lazy PaintImages as discardable; the
    // canvas pixels remain in the artifact's canvas catalog for raster replay.
    if record
        .resources()
        .is_some_and(|resources| {
            resources
                .canvases
                .iter()
                .any(|canvas| canvas.resource_id == resource)
        })
    {
        return false;
    }
    let image = CpuPaintImage::FromPaintResource(record, resource)
        .expect("PaintInput validates the actual resource and its native facts");
    *usage = (*usage).max(image.0.ContentColorUsage());
    // The actual CPU bitmap owner is not texture-backed. Source cc counts an
    // eager bitmap too; lazy generation controls decoding hints, not this bit.
    true
}
pub fn flag_images<R: RecordSkiaBackend>(
    op: CpuPaintOpRef<'_, R>,
    usage: &mut ContentColorUsage,
) -> bool {
    if let Some(f) = flags(op) {
        return f.shader.as_deref().is_some_and(shader_has_images)
            || f.image_filter
                .as_ref()
                .is_some_and(|f| filter_has_images(f.as_ref()));
    }
    if let CpuPaintOpRef::PaintRecord { op, record } = op {
        let mut any = false;
        if let Some(shader) = &op.paint_shader {
            visit_shader_images(shader, &mut |id| {
                any |= image_usage(record, id, usage);
            });
        }
        // Scalar CSS filters contain no image inputs. Reference/reflection
        // graphs remain typed producer blockers until their replay owner exists.
        any
    } else {
        false
    }
}
pub fn filter_has_images(
    filter: &dyn paint_artifact::cc::paint::filter_operation::PaintFilter,
) -> bool {
    use paint_artifact::cc::paint::filter_operation::PaintFilterReplay::*;
    match filter.ReplayGraph() {
        Operations(ops) => ops
            .operations()
            .iter()
            .filter_map(|o| {
                (o.r#type() == paint_artifact::cc::paint::filter_operation::FilterType::REFERENCE)
                    .then(|| o.image_filter().as_deref())
                    .flatten()
            })
            .any(filter_has_images),
        // SVG feImage inputs are resolved by PrePaint into immutable eager
        // pixels owned by the reference graph. They are not CpuPaintImage
        // decode/cache entries and therefore do not belong in cc's discardable
        // image map. Reflection masks retain their exact record-image resources
        // on the executable reference filter and PaintArtifact dependency map.
        Reference { .. } | Canvas { .. } => false,
        Reflection(operation) => operation
            .reflection_mask_layers
            .iter()
            .any(|layer| layer.image.is_some()),
    }
}
pub struct MetadataFields<'a, R: RecordSkiaBackend> {
    op: CpuPaintOpRef<'a, R>,
    path: R::Path,
}

#[cfg(test)]
mod tests {
    use super::{image_usage, visit_shader_images};
    use crate::PaintRecord;
    use compositor_values::surface_id::ContentColorUsage;
    use canvas_resource::CanvasPaintResource;
    use paint_input_types::PaintResources;
    use paint_input_types::paint_input::{
        PaintShader, PaintShaderKind, SvgPatternCommand, SvgPatternData, SvgPatternImage,
    };
    use std::sync::Arc;

    #[test]
    fn vector_pattern_visits_record_images_not_paint_server_identity() {
        let shader = PaintShader {
            kind: PaintShaderKind::kPattern,
            resource_id: 3160,
            pattern: Some(Arc::new(SvgPatternData {
                commands: vec![SvgPatternCommand::DrawImage(SvgPatternImage {
                    resource_id: 7,
                    ..Default::default()
                })],
                ..Default::default()
            })),
            ..Default::default()
        };
        let mut ids = Vec::new();
        visit_shader_images(&shader, &mut |id| ids.push(id));
        assert_eq!(ids, vec![7]);

        let bitmap = PaintShader {
            kind: PaintShaderKind::kPattern,
            resource_id: 8,
            ..Default::default()
        };
        visit_shader_images(&bitmap, &mut |id| ids.push(id));
        assert_eq!(ids, vec![7, 8]);
    }

    #[test]
    fn eager_canvas_snapshot_is_not_a_discardable_image() {
        let resource_id = 1 << 63;
        let record = PaintRecord::new(
            Arc::new(Vec::new()),
            Some(Arc::new(PaintResources {
                canvases: vec![CanvasPaintResource {
                    dom_node_id: 1,
                    resource_id,
                    revision: 1,
                    width: 1,
                    height: 1,
                    origin_clean: true,
                    is_clear: false,
                    pixels: Arc::new(vec![0, 0, 0, 0]),
                }].into(),
                ..Default::default()
            })),
            Arc::new(Vec::new()),
            0..0,
        )
        .unwrap();
        let mut usage = ContentColorUsage::kSRGB;
        assert!(!image_usage(&record, resource_id, &mut usage));
        assert_eq!(usage, ContentColorUsage::kSRGB);
    }
}
impl<'a, R: RecordSkiaBackend> MetadataFields<'a, R> {
    pub fn new(op: CpuPaintOpRef<'a, R>) -> Self {
        let path = match op {
            CpuPaintOpRef::PaintRecord { op, .. } if !op.path.is_empty() => {
                let authored = paint_artifact::paint_clip_path::PaintClipPath::from_authored(
                    &op.path,
                    &[],
                    op.even_odd,
                    Default::default(),
                );
                let path = authored.single_path().expect("one native path").as_ref();
                R::FromPaintPath(path)
            }
            CpuPaintOpRef::Converted(CpuPaintOp::DrawPath { path, .. }) => path.as_ref().clone(),
            CpuPaintOpRef::Converted(CpuPaintOp::ClipPath { path, .. }) => path
                .single_path()
                .expect("PaintInput validates native union path capability")
                .as_ref()
                .clone(),
            _ => R::Path::default(),
        };
        Self { op, path }
    }
}
pub struct MetadataFlagView<'a, R: RecordSkiaBackend>(CpuPaintOpRef<'a, R>);
impl<R: RecordSkiaBackend> MetadataFlags<ContentColorUsage> for MetadataFlagView<'_, R> {
    fn IsValid(&self) -> bool {
        flags(self.0).is_none_or(|f| f.IsValid())
    }
    fn isAntiAlias(&self) -> bool {
        match self.0 {
            CpuPaintOpRef::PaintRecord { op, .. } => op.antialias,
            _ => flags(self.0).is_some_and(|f| f.isAntiAlias()),
        }
    }
    fn HasPathEffect(&self) -> bool {
        matches!(self.0,CpuPaintOpRef::PaintRecord{op,..} if !op.dash_intervals.is_empty())
    }
    fn DashIntervalCount(&self) -> i32 {
        match self.0 {
            CpuPaintOpRef::PaintRecord { op, .. } => op.dash_intervals.len() as i32,
            _ => 0,
        }
    }
    fn StrokeCapIsRound(&self) -> bool {
        match self.0 {
            CpuPaintOpRef::PaintRecord { op, .. } => op.round_cap,
            _ => flags(self.0).is_some_and(|f| f.getStrokeCap() == Cap::kRound_Cap),
        }
    }
    fn IsStroke(&self) -> bool {
        match self.0 {
            CpuPaintOpRef::PaintRecord { op, .. } => matches!(
                op.r#type,
                paint_artifact::paint_op::PaintOpType::kStrokePath
                    | paint_artifact::paint_op::PaintOpType::kStrokeRect
                    | paint_artifact::paint_op::PaintOpType::kStrokeEllipse
                    | paint_artifact::paint_op::PaintOpType::kStrokeLine
                    | paint_artifact::paint_op::PaintOpType::kStrokeWavyLine
            ),
            _ => flags(self.0).is_some_and(|f| f.getStyle() == Style::kStroke_Style),
        }
    }
    fn StrokeWidth(&self) -> f32 {
        match self.0 {
            CpuPaintOpRef::PaintRecord { op, .. } => op.stroke_width as f32,
            _ => flags(self.0).map_or(0., |f| f.getStrokeWidth()),
        }
    }
    fn HasDiscardableImages(&self, usage: &mut ContentColorUsage) -> bool {
        flag_images(self.0, usage)
    }
}
impl<R: RecordSkiaBackend> PaintOpMetadataFields<ContentColorUsage> for MetadataFields<'_, R> {
    type Flags<'a>
        = MetadataFlagView<'a, R>
    where
        Self: 'a;
    fn GetType(&self) -> PaintOpType {
        self.op.GetType()
    }
    fn Flags(&self) -> Option<Self::Flags<'_>> {
        self.op
            .IsPaintOpWithFlags()
            .then_some(MetadataFlagView(self.op))
    }
    fn IsValidGeometry(&self) -> bool {
        self.path.is_finite()
    }
    fn ClipAntialias(&self) -> bool {
        match self.op {
            CpuPaintOpRef::PaintRecord { op, .. } => op.antialias,
            CpuPaintOpRef::Converted(
                CpuPaintOp::ClipPath { antialias, .. } | CpuPaintOp::ClipRect { antialias, .. },
            ) => *antialias,
            _ => false,
        }
    }
    fn NestedBytesUsed(&self) -> usize {
        match self.op {
            CpuPaintOpRef::Converted(CpuPaintOp::DrawRecord(r)) => r.buffer().map_or(0, |b| {
                b.canonical_metadata()
                    .bytes_used(std::mem::size_of_val(b), b.allocation_capacity())
            }),
            CpuPaintOpRef::Converted(CpuPaintOp::DrawScrollingContents { list, .. }) => {
                let b = list.paint_op_buffer();
                b.canonical_metadata()
                    .bytes_used(std::mem::size_of_val(b), b.allocation_capacity())
            }
            _ => 0,
        }
    }
    fn PathIsConvex(&self) -> bool {
        self.path.is_convex()
    }
    fn PathBounds(&self) -> [f32; 4] {
        let bounds = self.path.bounds();
        [bounds.x(), bounds.y(), bounds.right(), bounds.bottom()]
    }
    fn PathIsVolatile(&self) -> bool {
        self.path.is_volatile()
    }
    fn NestedMetadata(&self) -> &PaintOpBufferMetadata<ContentColorUsage> {
        match self.op {
            CpuPaintOpRef::Converted(CpuPaintOp::DrawRecord(CpuPaintRecord::Buffer(b))) => {
                b.canonical_metadata()
            }
            CpuPaintOpRef::Converted(CpuPaintOp::DrawRecord(CpuPaintRecord::Empty)) => {
                static EMPTY: std::sync::LazyLock<PaintOpBufferMetadata<ContentColorUsage>> =
                    std::sync::LazyLock::new(|| {
                        PaintOpBufferMetadata::new(ContentColorUsage::kSRGB)
                    });
                &EMPTY
            }
            CpuPaintOpRef::Converted(CpuPaintOp::DrawScrollingContents { list, .. }) => {
                list.paint_op_buffer().canonical_metadata()
            }
            _ => unreachable!("native nested metadata requires a nonempty record"),
        }
    }
    fn IsDrawOp(&self) -> bool {
        self.op.IsDrawOp()
    }
    fn IsDiscardableImage(&self, usage: &mut ContentColorUsage) -> bool {
        match self.op {
            CpuPaintOpRef::PaintRecord { op, record }
                if op.r#type == paint_artifact::paint_op::PaintOpType::kDrawImageRect =>
            {
                image_usage(record, op.resource_id, usage)
            }
            _ => false,
        }
    }
}
pub fn analyze<R: RecordSkiaBackend>(
    op: CpuPaintOpRef<'_, R>,
    metadata: &mut PaintOpBufferMetadata<ContentColorUsage>,
) {
    metadata.AnalyzeAddedOp(&PaintOpMetadata(&MetadataFields::new(op)));
}
pub fn project<R: RecordSkiaBackend>(buffer: &CpuPaintOpBuffer<R>) -> CpuBufferMetadata {
    let m = buffer.canonical_metadata();
    CpuBufferMetadata {
        num_slow_paths_up_to_min_for_MSAA: m.num_slow_paths_up_to_min_for_MSAA(),
        has_non_aa_paint: m.has_non_aa_paint(),
        total_op_count: m.total_op_count(),
        bytes_used: m.bytes_used(std::mem::size_of_val(buffer), buffer.allocation_capacity()),
        paint_ops_size: m.paint_ops_size(),
        has_draw_ops: m.has_draw_ops(),
        has_draw_text_ops: m.has_draw_text_ops(),
        has_save_layer_ops: m.has_save_layer_ops(),
        has_save_layer_alpha_ops: m.has_save_layer_alpha_ops(),
        has_effects_preventing_lcd_text_for_save_layer_alpha: m
            .has_effects_preventing_lcd_text_for_save_layer_alpha(),
        has_discardable_images: m.has_discardable_images(),
        content_color_usage: m.content_color_usage(),
    }
}
