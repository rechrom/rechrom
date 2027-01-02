// Source: third_party/blink/renderer/platform/graphics/paint/paint_artifact.cc
// (PaintArtifact::GetPaintRecord) and
// third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1240-1247
// (PaintChunksToCcLayer::Convert).
//
// PaintArtifact::GetPaintRecord(replay_state, cull_rect) converts the
// artifact's chunks, each in its own property state, into one PaintRecord in
// `replay_state` through ConversionContext. Chromium's result is a
// cc::PaintOpBuffer; Rechrom's whole-artifact records (document images:
// SVGImage::PaintRecordForCurrentFrame, its ImageBitmap and drag image) are
// replayed by raster in the artifact's own op vocabulary
// (paint_artifact::DisplayItem / PaintOpType), so this result writes the same
// state switches as those ops:
//
// | cc op ConversionContext emits      | artifact op                         |
// |------------------------------------|-------------------------------------|
// | Save / Restore                      | kSave / kRestore                    |
// | Translate / Concat                  | kConcat (4x4, column-major)         |
// | ClipRect (difference)               | kClipRect (kClipOutRect)            |
// | ClipRRect                           | kClipRoundedRect                    |
// | ClipPath (difference)               | kClipPath (inverse fill)            |
// | effect SaveLayer / SaveLayerAlpha   | kSaveLayerAlpha / kSaveLayerBlend / |
// |   (from the EffectNode itself)      | kSaveLayerDstIn (mask) /            |
// |                                     | kSaveLayerFilter (canonical filter) |
// | UpdateSaveLayerBounds               | the layer op's rect                 |
// | DrawRecord(item record)             | the item's own ops, spliced         |
//
// Not representable yet: a backdrop filter (its SaveLayerFiltersOp becomes the
// effect's plain layer and DrawColorOp(transparent, kSrc) is dropped) and a
// multi-child SVG clip path (its children's verbs are concatenated under the
// first child's fill rule, as the flat replay stream did).

use std::sync::Arc;

use crate::paint_chunks_to_cc_layer::{ConversionResult, ConversionServices, ConvertIntoResult};
use crate::property_nodes::{EffectNode, PaintChunkSubset, PropertyTreeState};
use cc_paint::{ContentDisplayItemList, CpuPaintOp as PaintOp};
use compositor_tree::geometry::{Rect, RectF};
use compositor_values::input_types::ElementId;
use paint_artifact::contoured_border_geometry::ConicRoundedRectPath;
use paint_artifact::paint_clip_path::{PaintClipPath, PaintPathGeometry};
use paint_artifact::paint_op::PaintOpType;
use paint_artifact::paint_property_tree::PaintBlendMode;
use paint_artifact::{DisplayItem as ArtifactOp, PaintRecording as PaintArtifact, PaintRect, RecordedDisplayItem};

fn Op(r#type: PaintOpType) -> ArtifactOp {
    ArtifactOp {
        r#type,
        ..ArtifactOp::default()
    }
}

fn ToPaintRect(rect: RectF) -> PaintRect {
    PaintRect {
        x: rect.x() as f64,
        y: rect.y() as f64,
        width: rect.width() as f64,
        height: rect.height() as f64,
    }
}

/// ConversionContext's result for PaintArtifact::GetPaintRecord: the
/// artifact ops of one whole-artifact record.
struct ArtifactRecordResult<'a> {
    ops: &'a mut Vec<ArtifactOp>,
}

impl ConversionResult for ArtifactRecordResult<'_> {
    const DISPLAY_LIST: bool = false;
    /// The item's own op range (DrawingDisplayItem::GetPaintRecord), never
    /// lowered.
    type ItemRecord = cc_paint::PaintRecord;
    fn ItemRecord(
        artifact: &Arc<PaintArtifact>,
        item: &RecordedDisplayItem,
        _services: &ConversionServices<'_>,
    ) -> cc_paint::PaintRecord {
        crate::paint_chunks_to_cc_layer::PaintRecordForItem(artifact, item)
            .expect("validated native record range")
    }
    fn ItemRecordIsEmpty(record: &cc_paint::PaintRecord) -> bool {
        record.is_empty()
    }
    fn PushItemRecord(&mut self, record: cc_paint::PaintRecord) {
        self.ops.extend_from_slice(record.ops());
    }
    fn PushClipPath(
        &mut self,
        path: &Arc<PaintClipPath>,
        difference: bool,
        antialias: bool,
    ) -> usize {
        let id = self.ops.len();
        let mut op = Op(PaintOpType::kClipPath);
        op.antialias = antialias;
        for (index, child) in path.paths().iter().enumerate() {
            match child.geometry() {
                PaintPathGeometry::Commands(commands) => op.path.extend_from_slice(commands),
                PaintPathGeometry::RoundedRect { rect, radii } => {
                    op.path.extend(ConicRoundedRectPath(rect, radii))
                }
            }
            if index == 0 {
                op.even_odd = child.is_even_odd();
                // SkClipOp::kDifference with a path is the intersection
                // with its inverse fill.
                op.inverse_winding = child.is_inverse() != difference;
            }
        }
        self.ops.push(op);
        id
    }
    fn PushEffectLayer(&mut self, effect: &EffectNode, _op: PaintOp) -> usize {
        // StartEffect's choice (paint_chunks_to_cc_layer.cc:744-779) read
        // from the node: a filter layer, a blend layer (kDstIn for a mask,
        // effect_paint_property_node.h BlendMode) or an alpha layer.
        let id = self.ops.len();
        let has_filter = effect.Filter().is_some();
        let op = paint_artifact::property_cell::with_access(|access| {
            let state = effect.node().state(access);
            if has_filter {
                let mut op = Op(PaintOpType::kSaveLayerFilter);
                op.canonical_filters = state.filters.clone();
                op
            } else if state.is_mask {
                let mut op = Op(PaintOpType::kSaveLayerDstIn);
                op.opacity = state.opacity;
                op
            } else if state.blend_mode != PaintBlendMode::kNormal {
                let mut op = Op(PaintOpType::kSaveLayerBlend);
                op.blend_mode = state.blend_mode;
                op.opacity = state.opacity;
                op
            } else {
                let mut op = Op(PaintOpType::kSaveLayerAlpha);
                op.opacity = state.opacity;
                op
            }
        });
        self.ops.push(op);
        id
    }
    fn StartPaint(&mut self) {}
    fn EndPaintOfUnpaired(&mut self, _: Rect) {}
    fn EndPaintOfPairedBegin(&mut self) {}
    fn EndPaintOfPairedEnd(&mut self) {}
    fn push(&mut self, op: PaintOp) -> usize {
        let id = self.ops.len();
        let op = match op {
            PaintOp::Save => Op(PaintOpType::kSave),
            PaintOp::Restore => Op(PaintOpType::kRestore),
            PaintOp::Translate(x, y) => {
                let mut op = Op(PaintOpType::kConcat);
                op.transform.values[12] = x as f64;
                op.transform.values[13] = y as f64;
                op
            }
            PaintOp::Concat(transform) => {
                let mut op = Op(PaintOpType::kConcat);
                let source = transform.as_source();
                for column in 0..4 {
                    for row in 0..4 {
                        op.transform.values[column * 4 + row] = source.rc(row, column);
                    }
                }
                op
            }
            PaintOp::ClipRect {
                rect,
                difference,
                antialias,
            } => {
                let mut op = Op(if difference {
                    PaintOpType::kClipOutRect
                } else {
                    PaintOpType::kClipRect
                });
                op.rect = ToPaintRect(rect);
                op.antialias = antialias;
                op
            }
            PaintOp::ClipRRect(rrect, antialias) => {
                let mut op = Op(PaintOpType::kClipRoundedRect);
                op.rect = ToPaintRect(rrect.rect);
                let [top_left, top_right, bottom_right, bottom_left] = rrect.corner_radii;
                op.corner_radii.top_left.x = top_left.x() as f64;
                op.corner_radii.top_left.y = top_left.y() as f64;
                op.corner_radii.top_right.x = top_right.x() as f64;
                op.corner_radii.top_right.y = top_right.y() as f64;
                op.corner_radii.bottom_right.x = bottom_right.x() as f64;
                op.corner_radii.bottom_right.y = bottom_right.y() as f64;
                op.corner_radii.bottom_left.x = bottom_left.x() as f64;
                op.corner_radii.bottom_left.y = bottom_left.y() as f64;
                op.antialias = antialias;
                op
            }
            // The backdrop filter's contents layer (cc:837-841).
            PaintOp::SaveLayerAlpha { bounds, alpha } => {
                let mut op = Op(PaintOpType::kSaveLayerAlpha);
                op.opacity = alpha;
                if let Some(bounds) = bounds {
                    op.rect = ToPaintRect(bounds);
                }
                op
            }
            // DrawColorOp(transparent, kSrc) clears the backdrop-filter
            // region; the artifact vocabulary has no source-mode clear.
            PaintOp::DrawTransparentColorSrc => return id,
            _ => unreachable!(
                "GetPaintRecord's ConversionContext emits only state ops; \
                 records, paths and effect layers have their own hooks"
            ),
        };
        self.ops.push(op);
        id
    }
    fn UpdateSaveLayerBounds(&mut self, id: usize, bounds: RectF) {
        if let Some(op) = self.ops.get_mut(id) {
            op.rect = ToPaintRect(bounds);
        }
    }
    fn PushDrawScrollingContentsOp(
        &mut self,
        _: ElementId,
        _: Arc<ContentDisplayItemList>,
        _: Rect,
    ) {
        unreachable!("source PaintOpBuffer specialization never records scrolling contents");
    }
}

/// PaintArtifact::GetPaintRecord(replay_state) (paint_artifact.cc): every
/// chunk of `artifact` converted from its own property state into
/// `replay_state`, with the shared value services a whole-artifact record
/// needs (RasterInducingScroll only selects DisplayItemList scrolling
/// contents, which a PaintRecord never records). Paint's
/// PaintRecordForArtifact and core/paint's PaintRecordBuilder::EndRecording
/// both build their ops here.
pub fn GetPaintRecordOps(
    artifact: &Arc<PaintArtifact>,
    replay_state: &paint_artifact::paint_property_tree::PropertyTreeState,
) -> Vec<ArtifactOp> {
    let mut ops = Vec::new();
    AppendPaintRecordOps(artifact, replay_state, &mut ops);
    ops
}

/// Append at the current canvas state. A caller can place the entire
/// picture under a clip and transform without moving all its ops again.
pub fn AppendPaintRecordOps(
    artifact: &Arc<PaintArtifact>,
    replay_state: &paint_artifact::paint_property_tree::PropertyTreeState,
    ops: &mut Vec<ArtifactOp>,
) {
    use crate::paint_chunks_to_cc_layer::ConversionFeatures;
    use crate::property_nodes::GeometryMapperContext;
    let mapper = GeometryMapperContext::new(
        foundation::RuntimeEnabledFeatures::GeometryMapperSingularTransformFixEnabled(),
    );
    let services = ConversionServices::WithoutPaintValues(&mapper, ConversionFeatures::default());
    ConvertIntoResult(
        &PaintChunkSubset::from_artifact(Arc::clone(artifact)),
        &PropertyTreeState::from_source(replay_state),
        None,
        &mut ArtifactRecordResult { ops },
        &services,
    )
}

/// PaintArtifact::GetPaintRecord(replay_state, cull_rect): the artifact ops
/// of `chunks` converted from their chunk states into `replay_state`.
pub fn ConvertIntoArtifactOps(
    chunks: &PaintChunkSubset,
    replay_state: &PropertyTreeState,
    cull: Option<&Rect>,
    services: &ConversionServices<'_>,
) -> Vec<ArtifactOp> {
    let mut ops = Vec::new();
    let mut result = ArtifactRecordResult { ops: &mut ops };
    ConvertIntoResult(chunks, replay_state, cull, &mut result, services);
    ops
}
