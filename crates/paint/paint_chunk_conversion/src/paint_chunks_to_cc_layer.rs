// Translation status: complete
// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.h:1-28,45-81.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1-39.
// Includes, namespace and static-only declarations map to this Rust module.
//
// The drawing half of PaintChunksToCcLayer (paint_chunks_to_cc_layer.cc:
// 41-1247): ConversionContext switches a PaintChunkSubset's chunk property
// states into the target PropertyTreeState (Save/Restore, clips, transforms,
// effects with their bounds) and draws each DrawingDisplayItem's record.
// Paint (PaintArtifact::GetPaintRecord) and Layerize (ConvertInto for its
// cc layers, PaintChunksToCcLayer::Convert for drag images) call it. The
// cc-layer half (UpdateLayerProperties, the under-invalidation check of
// ConvertInto) stays in layerize_compositing.
use crate::chunk_to_layer_mapper::ChunkToLayerMapper;
use crate::property_nodes::{
    ClipNode as ClipNodeHandle, EffectNode as EffectNodeHandle, GeometryMapperContext,
    PaintChunkSubset, PropertyTreeState as PropertyTreeStateHandle,
    TransformNode as TransformNodeHandle,
};
use cc_paint::{
    ContentDisplayItemList, CpuClipPath, CpuOperationsFilter, CpuPaintFilter as PaintFilter,
    CpuPaintFlags, CpuPaintOp, CpuPaintOpBuffer, CpuPaintRecord, CpuPaintValueServices,
};
use compositor_tree::geometry::{RRectF, Rect, RectF, ToEnclosingRect, Vector2dF};
use compositor_tree::property_types::BlendMode;
use compositor_values::input_types::ElementId;
use paint_artifact::geometry_mapper_source::geometry_mapper::GeometryMapper;
use paint_artifact::paint_clip_path::PaintClipPath;
use paint_artifact::{
    ArtifactAccess, PaintChunk, PaintRecording as PaintArtifact, PaintRect,
    RecordedDisplayItem as DisplayItem, RecordedDisplayItemKind,
};
use std::sync::Arc;
const K_NOT_FOUND: usize = usize::MAX;

// The live Paint values the conversion reads and the cc values it writes.
type TransformNode = TransformNodeHandle;
type GfxTransform = compositor_values::transform::Transform;
type ClipNode = ClipNodeHandle;
type EffectNode = EffectNodeHandle;
type PropertyTreeState = PropertyTreeStateHandle;
type Mapper = GeometryMapperContext;
type PaintRecord = CpuPaintRecord;
type PaintOpBuffer = CpuPaintOpBuffer;
type PaintOp = CpuPaintOp;
type PaintFlags = CpuPaintFlags;
// The SkPath(s) of cc::ClipPathOp.
type ClipPath = CpuClipPath;
type DisplayItemList = ContentDisplayItemList;
type FilterOperations = paint_artifact::cc::paint::filter_operations::FilterOperations;

/// The services the conversion reaches as globals or through cc in
/// Chromium: the GeometryMapper context, the cc/paint value capability that
/// builds PaintOpBuffers, DisplayItemLists and PaintRecords, and the
/// RuntimeEnabledFeatures switch it reads (RasterInducingScroll,
/// runtime_enabled_features.json5:4964). Layerize lends its main paint
/// services' values; Paint's PaintArtifact::GetPaintRecord writes the
/// artifact's own op vocabulary and needs no cc/paint value capability
/// ([`ConversionServices::WithoutPaintValues`]).
pub struct ConversionServices<'a> {
    mapper: &'a GeometryMapperContext,
    values: Option<Arc<dyn CpuPaintValueServices>>,
    pub features: ConversionFeatures,
}
/// RuntimeEnabledFeatures the conversion reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct ConversionFeatures {
    pub raster_inducing_scroll: bool,
}
impl<'a> ConversionServices<'a> {
    pub fn new(
        mapper: &'a GeometryMapperContext,
        values: Arc<dyn CpuPaintValueServices>,
        features: ConversionFeatures,
    ) -> Self {
        Self {
            mapper,
            values: Some(values),
            features,
        }
    }
    /// The services of a conversion that never builds a cc::PaintOpBuffer
    /// or lowers a record: PaintArtifact::GetPaintRecord's
    /// (crate::artifact_record).
    pub fn WithoutPaintValues(mapper: &'a GeometryMapperContext, features: ConversionFeatures) -> Self {
        Self {
            mapper,
            values: None,
            features,
        }
    }
    pub fn GeometryMapper(&self) -> &'a GeometryMapperContext {
        self.mapper
    }
    pub fn PaintValues(&self) -> Arc<dyn CpuPaintValueServices> {
        self.values
            .clone()
            .expect("a cc/paint conversion needs the cc paint value services")
    }
    pub fn CreatePaintOpBuffer(&self) -> PaintOpBuffer {
        PaintOpBuffer::new(self.PaintValues())
    }
    pub fn CreateDisplayItemList(&self) -> DisplayItemList {
        DisplayItemList::new_with_buffer(self.CreatePaintOpBuffer())
    }
}

pub fn rect(p: PaintRect) -> Rect {
    ToEnclosingRect(RectF::FromXYWH(
        p.x as f32,
        p.y as f32,
        p.width as f32,
        p.height as f32,
    ))
}
fn rect_f(p: PaintRect) -> RectF {
    RectF::FromXYWH(p.x as f32, p.y as f32, p.width as f32, p.height as f32)
}

// PaintChunk accessors (paint_chunk.h:39-206).
pub fn drawable_bounds(chunk: &PaintChunk) -> Rect {
    rect(chunk.drawable_bounds)
}
/// PaintChunk::properties.Unalias() (paint_chunk.h:144), retaining the live nodes.
pub fn properties_unalias(chunk: &PaintChunk) -> PropertyTreeState {
    PropertyTreeState::from_source(&chunk.properties)
}
/// PaintChunk::raster_effect_outset (paint_chunk.h:176).
pub fn raster_effect_outset(chunk: &PaintChunk) -> paint_artifact::RasterEffectOutset {
    use paint_artifact::RasterEffectOutset as O;
    match chunk.raster_effect_outset {
        O::kNone => O::kNone,
        O::kHalfPixel => O::kHalfPixel,
        O::kWholePixel => O::kWholePixel,
    }
}
// PaintChunkIterator::DisplayItems (paint_chunk_subset.h:80-85): the chunk's
// source index range of the artifact's resident items, never copied.
pub fn DisplayItemsForChunk<'a>(
    artifact: &'a PaintArtifact,
    access: &'a ArtifactAccess,
    chunk: &PaintChunk,
) -> &'a [DisplayItem] {
    &artifact.display_items.get(access)[chunk.begin_index as usize..chunk.end_index as usize]
}

// DisplayItem accessors (display_item.h:215-258, drawing_display_item.h:21-76,
// scrollbar_display_item.h:32-107).
pub fn visual_rect(item: &DisplayItem) -> Rect {
    rect(item.visual_rect)
}
fn IsDrawing(item: &DisplayItem) -> bool {
    matches!(
        item.kind,
        RecordedDisplayItemKind::Drawing | RecordedDisplayItemKind::Scrollbar
    )
}
pub fn IsScrollbar(item: &DisplayItem) -> bool {
    matches!(item.kind, RecordedDisplayItemKind::Scrollbar) && item.scrollbar.is_some()
}
/// The cc::PaintRecord of one DrawingDisplayItem: its op range of the shared
/// recording (or of the cached record it was moved from). None when the
/// item's range is outside the recording.
/// Source: drawing_display_item.h:21-76 GetPaintRecord.
pub fn PaintRecordForItem(
    artifact: &Arc<PaintArtifact>,
    item: &DisplayItem,
) -> Option<cc_paint::PaintRecord> {
    let (ops, range) = item.RecordOwner(artifact);
    cc_paint::PaintRecord::new(
        Arc::clone(ops),
        artifact.resources.clone(),
        Arc::clone(&artifact.image_content_revisions),
        range,
    )
}
/// DrawingDisplayItem::GetPaintRecord / ScrollbarDisplayItem::Paint: retains
/// the artifact's native record range with the shared value services.
fn GetPaintRecord(
    artifact: &Arc<PaintArtifact>,
    item: &DisplayItem,
    services: &ConversionServices<'_>,
) -> PaintRecord {
    PaintRecord::from_source(
        PaintRecordForItem(artifact, item).expect("validated native record range"),
        services.PaintValues(),
    )
}

// Value operations on gfx::RRectF, gfx::Transform, gfx::Rect and the paint
// path/filter values (ui/gfx/geometry, cc/paint).
fn IsRounded(r: &RRectF) -> bool {
    r.corner_radii.iter().any(|v| v.x() != 0. || v.y() != 0.)
}
pub fn InfiniteIntRect() -> Rect {
    let r = foundation::infinite_int_rect::InfiniteIntRect();
    Rect::FromXYWH(r.x(), r.y(), r.width(), r.height())
}
fn PathBounds(p: &Arc<PaintClipPath>) -> RectF {
    let mut bounds = RectF::default();
    for p in p.paths() {
        bounds.Union(rect_f(p.bounds()));
    }
    bounds
}
fn PathIsRect(p: &Arc<PaintClipPath>) -> Option<RectF> {
    Some(rect_f(p.single_path()?.is_rect()?))
}
fn ClipPathOp(path: &PaintClipPath) -> Arc<ClipPath> {
    Arc::new(ClipPath::FromPaintPath(path))
}
// cc::RenderSurfaceFilters::BuildImageFilter over the compositor filter list.
fn BuildImageFilter(ops: FilterOperations) -> PaintFilter {
    Arc::new(CpuOperationsFilter(ops))
}
fn IsIdentityOr2dTranslation(t: &GfxTransform) -> bool {
    t.as_source().IsIdentityOrTranslation() && t.as_source().rc(2, 3) == 0.
}
fn To2dTranslation(t: &GfxTransform) -> Vector2dF {
    let p = t.as_source().To2dTranslation();
    Vector2dF::new(p.x(), p.y())
}
// The embedder diagnostic stream (the Skia paint platform's Diagnostic).
#[cfg(debug_assertions)]
fn LogClipHierarchyIssue(_services: &ConversionServices<'_>, target: &ClipNode, current: &ClipNode) {
    eprintln!("Paint: {}", format!("clip hierarchy target={target:?} current={current:?}"))
}
#[cfg(debug_assertions)]
fn LogEffectHierarchyIssue(
    _services: &ConversionServices<'_>,
    target: &EffectNode,
    current: &EffectNode,
) {
    eprintln!("Paint: {}", format!("effect hierarchy target={target:?} current={current:?}"))
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:41-51.
pub fn IsInCanvasChild(starting: &EffectNode) -> bool {
    let mut effect = Some(starting.clone());
    while let Some(node) = effect {
        if node.HasDirectCompositingReasons() {
            return node.RequiresCompositingForCanvasChild();
        }
        effect = node.UnaliasedParent();
    }
    false
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:53-67,371-374.
// Result is the C++ template concept: the two implementations below write the
// actual resident list/buffer and specialize only source-defined bookkeeping.
// Kept: ConversionContext<Result> is a C++ template with two real
// instantiations (cc::DisplayItemList and cc::PaintOpBuffer), plus the
// PaintRecord PaintArtifact::GetPaintRecord builds, which Rechrom writes in
// the artifact's own op vocabulary (crate::artifact_record) because raster
// replays document-image records in it.
pub(crate) trait ConversionResult {
    const DISPLAY_LIST: bool;
    /// DrawingDisplayItem::GetPaintRecord (drawing_display_item.h) as this
    /// result draws it: a lowered cc record for the cc results, the item's
    /// own op range for the artifact record.
    type ItemRecord;
    fn ItemRecord(
        artifact: &Arc<PaintArtifact>,
        item: &DisplayItem,
        services: &ConversionServices<'_>,
    ) -> Self::ItemRecord;
    fn ItemRecordIsEmpty(record: &Self::ItemRecord) -> bool;
    /// cc::DrawRecordOp of the item's record.
    fn PushItemRecord(&mut self, record: Self::ItemRecord);
    /// cc::ClipPathOp over a clip node's (or backdrop filter's) path.
    fn PushClipPath(&mut self, path: &Arc<PaintClipPath>, difference: bool, antialias: bool) -> usize {
        self.push(PaintOp::ClipPath {
            path: ClipPathOp(path),
            difference,
            antialias,
        })
    }
    /// The SaveLayer(Alpha|Filters)Op StartEffect / EmitBackdropFilter emit
    /// for `effect`; `op` is the cc op the source builds.
    fn PushEffectLayer(&mut self, _effect: &EffectNode, op: PaintOp) -> usize {
        self.push(op)
    }
    fn StartPaint(&mut self);
    fn EndPaintOfUnpaired(&mut self, rect: Rect);
    fn EndPaintOfPairedBegin(&mut self);
    fn EndPaintOfPairedEnd(&mut self);
    fn push(&mut self, op: PaintOp) -> usize;
    fn UpdateSaveLayerBounds(&mut self, id: usize, bounds: RectF);
    fn PushDrawScrollingContentsOp(
        &mut self,
        element: ElementId,
        list: Arc<DisplayItemList>,
        rect: Rect,
    );
}
struct DisplayItemListResult<'a>(&'a mut DisplayItemList);
impl ConversionResult for DisplayItemListResult<'_> {
    const DISPLAY_LIST: bool = true;
    type ItemRecord = PaintRecord;
    fn ItemRecord(
        artifact: &Arc<PaintArtifact>,
        item: &DisplayItem,
        services: &ConversionServices<'_>,
    ) -> PaintRecord {
        GetPaintRecord(artifact, item, services)
    }
    fn ItemRecordIsEmpty(record: &PaintRecord) -> bool {
        record.is_empty()
    }
    fn PushItemRecord(&mut self, record: PaintRecord) {
        self.push(PaintOp::DrawRecord(record));
    }
    fn StartPaint(&mut self) {
        self.0.StartPaint();
    }
    fn EndPaintOfUnpaired(&mut self, r: Rect) {
        self.0.EndPaintOfUnpaired(r);
    }
    fn EndPaintOfPairedBegin(&mut self) {
        self.0.EndPaintOfPairedBegin();
    }
    fn EndPaintOfPairedEnd(&mut self) {
        self.0.EndPaintOfPairedEnd();
    }
    fn push(&mut self, op: PaintOp) -> usize {
        self.0.push(op)
    }
    fn UpdateSaveLayerBounds(&mut self, id: usize, r: RectF) {
        self.0.UpdateSaveLayerBounds(id, r);
    }
    fn PushDrawScrollingContentsOp(
        &mut self,
        id: ElementId,
        list: Arc<DisplayItemList>,
        r: Rect,
    ) {
        self.0.PushDrawScrollingContentsOp(id, list, r);
    }
}
struct PaintOpBufferExt<'a>(&'a mut PaintOpBuffer);
impl ConversionResult for PaintOpBufferExt<'_> {
    const DISPLAY_LIST: bool = false;
    type ItemRecord = PaintRecord;
    fn ItemRecord(
        artifact: &Arc<PaintArtifact>,
        item: &DisplayItem,
        services: &ConversionServices<'_>,
    ) -> PaintRecord {
        GetPaintRecord(artifact, item, services)
    }
    fn ItemRecordIsEmpty(record: &PaintRecord) -> bool {
        record.is_empty()
    }
    fn PushItemRecord(&mut self, record: PaintRecord) {
        self.push(PaintOp::DrawRecord(record));
    }
    fn StartPaint(&mut self) {}
    fn EndPaintOfUnpaired(&mut self, _: Rect) {}
    fn EndPaintOfPairedBegin(&mut self) {}
    fn EndPaintOfPairedEnd(&mut self) {}
    fn push(&mut self, op: PaintOp) -> usize {
        let offset = self.0.next_op_offset();
        self.0.push(op);
        offset
    }
    fn UpdateSaveLayerBounds(&mut self, id: usize, bounds: RectF) {
        self.0.UpdateSaveLayerBounds(id, bounds);
    }
    fn PushDrawScrollingContentsOp(
        &mut self,
        _: ElementId,
        _: Arc<DisplayItemList>,
        _: Rect,
    ) {
        unreachable!("source PaintOpBuffer specialization never records scrolling contents");
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:69-86.
enum ScrollTranslationAction<T> {
    None,
    Start(T),
    End,
}
impl<T> ScrollTranslationAction<T> {
    fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:88-134.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PairedType {
    Clip,
    ClipOmitted,
    Effect,
    EffectContents,
}
struct StateEntry {
    transform: TransformNode,
    clip: ClipNode,
    effect: EffectNode,
    previous_transform: Option<TransformNode>,
    #[cfg(debug_assertions)]
    has_effect_hierarchy_issue: bool,
    type_: PairedType,
}
impl StateEntry {
    fn IsClip(&self) -> bool {
        self.type_ != PairedType::Effect && self.type_ != PairedType::EffectContents
    }
    fn IsEffect(&self) -> bool {
        !self.IsClip()
    }
    fn IsEffectContents(&self) -> bool {
        self.type_ == PairedType::EffectContents
    }
    fn NeedsRestore(&self) -> bool {
        self.type_ != PairedType::ClipOmitted
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:135-156.
struct EffectBoundsInfo {
    save_layer_id: usize,
    transform: TransformNode,
    bounds: RectF,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:158-180,235-289,322-335,344-370,376-395.
// The stored node values are native Paint node handles, not node field copies.
// Outer state stack is the current calling context's resident borrowed slice.
struct ConversionContext<'a, R: ConversionResult> {
    state_stack_: Vec<StateEntry>,
    effect_bounds_stack_: Vec<EffectBoundsInfo>,
    chunk_to_layer_mapper_: ChunkToLayerMapper<'a>,
    translated_for_layer_offset_: bool,
    current_transform_: TransformNode,
    current_clip_: ClipNode,
    current_effect_: EffectNode,
    current_scroll_translation_: TransformNode,
    previous_transform_: Option<TransformNode>,
    result_: &'a mut R,
    outer_state_stack_: Option<&'a [StateEntry]>,
    services: &'a ConversionServices<'a>,
}
impl<'a, R: ConversionResult> ConversionContext<'a, R> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:163-176.
    fn new(
        state: &PropertyTreeState,
        offset: Vector2dF,
        result: &'a mut R,
        outer: Option<&'a [StateEntry]>,
        services: &'a ConversionServices<'a>,
    ) -> Self {
        let transform = state.transform();
        let scroll = transform.NearestScrollTranslationNode();
        Self {
            state_stack_: Vec::new(),
            effect_bounds_stack_: Vec::new(),
            chunk_to_layer_mapper_: ChunkToLayerMapper::new(services.GeometryMapper(), state, offset),
            translated_for_layer_offset_: false,
            current_transform_: transform,
            current_clip_: state.clip(),
            current_effect_: state.effect(),
            current_scroll_translation_: scroll,
            previous_transform_: None,
            result_: result,
            outer_state_stack_: outer,
            services,
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:182-234.
    fn Convert(&mut self, chunks: &PaintChunkSubset, cull: Option<&Rect>) {
        let mut index = 0;
        self.ConvertRange(chunks, &mut index, chunks.len(), cull);
        assert!(index == chunks.len());
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:291-310.
    fn ApplyTransform(&mut self, target: &TransformNode) {
        if target == &self.current_transform_ {
            return;
        }
        let mut projection = GfxTransform::default();
        let valid = self.TargetToCurrentProjection(target, &mut projection);
        if !valid {
            self.result_.push(PaintOp::ClipRect {
                rect: RectF::default(),
                difference: false,
                antialias: false,
            });
        } else if IsIdentityOr2dTranslation(&projection) {
            let translation = To2dTranslation(&projection);
            if translation != Vector2dF::default() {
                self.result_
                    .push(PaintOp::Translate(translation.x(), translation.y()));
            }
        } else {
            self.result_.push(PaintOp::Concat(projection));
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:311-316.
    fn TargetToCurrentProjection(
        &self,
        target: &TransformNode,
        projection: &mut GfxTransform,
    ) -> bool {
        GeometryMapper::<Mapper>::SourceToDestinationProjectionTo(
            self.services.GeometryMapper(),
            target,
            &self.current_transform_,
            projection,
        )
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:318-322.
    fn AppendRestore(&mut self) {
        self.result_.StartPaint();
        self.result_.push(PaintOp::Restore);
        self.result_.EndPaintOfPairedEnd();
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:336-344.
    fn MostRecentEffectIsChildOfBackdropFilter(&self) -> bool {
        for state in self.state_stack_.iter().rev() {
            if state.IsEffect() {
                return state.IsEffectContents();
            }
        }
        false
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:412-424.
    fn TranslateForLayerOffsetOnce(&mut self) {
        let offset = self.chunk_to_layer_mapper_.LayerOffset();
        if self.translated_for_layer_offset_ || offset == Vector2dF::default() {
            return;
        }
        self.result_.StartPaint();
        self.result_.push(PaintOp::Save);
        self.result_
            .push(PaintOp::Translate(-offset.x(), -offset.y()));
        self.result_.EndPaintOfPairedBegin();
        self.translated_for_layer_offset_ = true;
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:397-410.
impl<R: ConversionResult> Drop for ConversionContext<'_, R> {
    fn drop(&mut self) {
        while !self.state_stack_.is_empty() {
            if self.state_stack_.last().unwrap().IsEffect() {
                self.EndEffect();
            } else {
                self.EndClip();
            }
        }
        self.EndTransform();
        if self.translated_for_layer_offset_ {
            self.AppendRestore();
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:426-479.
fn CombineClip(
    clip: &ClipNode,
    combined: &mut RRectF,
    services: &ConversionServices<'_>,
) -> bool {
    if clip.PixelMovingFilter().is_some() {
        return true;
    }
    let parent = clip.UnaliasedParent().expect("source CHECK parent");
    if parent.ClipPath().is_some() {
        return false;
    }
    let transform = clip.LocalTransformSpaceUnalias();
    let parent_transform = parent.LocalTransformSpaceUnalias();
    if transform != parent_transform {
        if !transform.ParentIs(&parent_transform) || !transform.IsIdentity() {
            return false;
        }
        if services.features.raster_inducing_scroll && transform.ScrollNode().is_some() {
            return false;
        }
    }
    let clip_rect = clip.PaintClipRect();
    let clip_rounded = IsRounded(&clip_rect);
    let combined_rounded = IsRounded(combined);
    if clip_rounded && combined_rounded {
        return false;
    }
    if combined_rounded {
        return clip_rect.rect.Contains(&combined.rect);
    }
    if clip_rounded {
        if combined.rect.Contains(&clip_rect.rect) {
            *combined = clip_rect;
            return true;
        }
        return false;
    }
    debug_assert!(!combined_rounded && !clip_rounded);
    let mut intersection = combined.rect;
    intersection.Intersect(clip_rect.rect);
    *combined = RRectF {
        rect: intersection,
        corner_radii: [Vector2dF::default(); 4],
    };
    true
}
impl<R: ConversionResult> ConversionContext<'_, R> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:481-569.
    fn SwitchToClip(&mut self, target: &ClipNode) -> ScrollTranslationAction<TransformNode> {
        if target == &self.current_clip_ {
            return ScrollTranslationAction::None;
        }
        {
            let mut lca = target.LowestCommonAncestor(&self.current_clip_);
            let mut clip = self.current_clip_.clone();
            while clip != lca {
                if self.state_stack_.is_empty()
                    && self
                        .outer_state_stack_
                        .is_some_and(|outer| outer.last().is_some_and(StateEntry::IsClip))
                {
                    return ScrollTranslationAction::End;
                }
                if self.state_stack_.last().is_none_or(|s| !s.IsClip()) {
                    #[cfg(debug_assertions)]
                    LogClipHierarchyIssue(self.services, target, &clip);
                    break;
                }
                clip = clip.UnaliasedParent().expect("source clip parent DCHECK");
                let previous_clip = self.state_stack_.last().unwrap().clip.clone();
                if clip == lca {
                    clip = previous_clip.clone();
                    lca = previous_clip.clone();
                }
                if clip == previous_clip {
                    self.EndClip();
                    debug_assert!(self.current_clip_ == clip);
                }
            }
        }
        if target == &self.current_clip_ {
            return ScrollTranslationAction::None;
        }
        let mut pending = Vec::new();
        let mut clip = Some(target.clone());
        while clip.as_ref() != Some(&self.current_clip_) {
            let Some(node) = clip else {
                break;
            };
            clip = node.UnaliasedParent();
            pending.push(node);
        }
        debug_assert!(!pending.is_empty());
        let mut combined = pending.last().unwrap().PaintClipRect();
        let mut lowest = pending.last().unwrap().clone();
        for sub in pending[..pending.len() - 1].iter().rev() {
            if CombineClip(sub, &mut combined, self.services) {
                lowest = sub.clone();
            } else {
                let action = self.StartClip(&combined, &lowest);
                if action.is_some() {
                    return action;
                }
                combined = sub.PaintClipRect();
                lowest = sub.clone();
            }
        }
        let action = self.StartClip(&combined, &lowest);
        if action.is_some() {
            return action;
        }
        debug_assert!(&self.current_clip_ == target);
        ScrollTranslationAction::None
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:571-609.
    fn StartClip(
        &mut self,
        combined: &RRectF,
        lowest: &ClipNode,
    ) -> ScrollTranslationAction<TransformNode> {
        if combined.rect == RectF::from(InfiniteIntRect()) {
            self.PushState(PairedType::ClipOmitted);
        } else {
            let local = lowest.LocalTransformSpaceUnalias();
            if local != self.current_transform_ {
                self.EndTransform();
                let action = self.ComputeScrollTranslationAction(&local);
                if action.is_some() {
                    return action;
                }
            }
            self.result_.StartPaint();
            self.result_.push(PaintOp::Save);
            self.ApplyTransform(&local);
            let antialias = true;
            if IsRounded(combined) {
                self.result_
                    .push(PaintOp::ClipRRect(combined.clone(), antialias));
            } else {
                self.result_.push(PaintOp::ClipRect {
                    rect: combined.rect,
                    difference: false,
                    antialias,
                });
            }
            if let Some(path) = lowest.ClipPath() {
                self.result_.PushClipPath(&path, false, antialias);
            }
            self.result_.EndPaintOfPairedBegin();
            self.PushState(PairedType::Clip);
            self.current_transform_ = local;
        }
        self.current_clip_ = lowest.clone();
        ScrollTranslationAction::None
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:620-687.
    fn SwitchToEffect(
        &mut self,
        target: &EffectNode,
    ) -> ScrollTranslationAction<TransformNode> {
        if target == &self.current_effect_ {
            return ScrollTranslationAction::None;
        }
        let lca = target.LowestCommonAncestor(&self.current_effect_);
        #[cfg(debug_assertions)]
        let mut hierarchy_issue = false;
        while self.current_effect_ != lca {
            let action = self.EndClips();
            if action.is_some() {
                return action;
            }
            if self.state_stack_.is_empty() {
                #[cfg(debug_assertions)]
                {
                    LogEffectHierarchyIssue(self.services, target, &self.current_effect_);
                    hierarchy_issue = true;
                }
                if !HasRealEffects(&self.current_effect_, &lca) {
                    break;
                }
                return ScrollTranslationAction::None;
            }
            self.EndEffect();
        }
        let mut pending = Vec::new();
        let mut effect = Some(target.clone());
        while effect.as_ref() != Some(&lca) {
            let Some(node) = effect else {
                break;
            };
            effect = node.UnaliasedParent();
            pending.push(node);
        }
        for sub in pending.iter().rev() {
            #[cfg(debug_assertions)]
            if !hierarchy_issue {
                debug_assert!(Some(&self.current_effect_) == sub.UnaliasedParent().as_ref());
            }
            let action = self.StartEffect(sub);
            if action.is_some() {
                return action;
            }
            #[cfg(debug_assertions)]
            {
                self.state_stack_
                    .last_mut()
                    .unwrap()
                    .has_effect_hierarchy_issue = hierarchy_issue;
                hierarchy_issue = false;
            }
        }
        ScrollTranslationAction::None
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:689-715.
    fn EmitBackdropFilter(&mut self, effect: &EffectNode, flags: PaintFlags) -> usize {
        let filter = effect
            .BackdropFilter()
            .expect("source DCHECK backdrop filter");
        let path = effect.BackdropFilterBounds();
        let id = self.result_.PushEffectLayer(
            effect,
            PaintOp::SaveLayerFilters {
                bounds: Some(PathBounds(&path)),
                filters: Vec::new(),
                backdrop_filter: BuildImageFilter(filter),
                flags,
            },
        );
        self.result_.push(PaintOp::Save);
        if let Some(rect) = PathIsRect(&path) {
            self.result_.push(PaintOp::ClipRect {
                rect,
                difference: true,
                antialias: false,
            });
        } else {
            self.result_.PushClipPath(&path, true, true);
        }
        self.result_.push(PaintOp::DrawTransparentColorSrc);
        self.result_.push(PaintOp::Restore);
        id
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:717-836.
    fn StartEffect(&mut self, effect: &EffectNode) -> ScrollTranslationAction<TransformNode> {
        if let Some(output_clip) = effect.OutputClip() {
            if !self.state_stack_.is_empty()
                && effect.BlendMode() == BlendMode::kDstIn
                && self.MostRecentEffectIsChildOfBackdropFilter()
            {
                let action = self.EndClips();
                if action.is_some() {
                    return action;
                }
                self.EndEffect();
            }
            let action = self.SwitchToClip(&output_clip);
            if action.is_some() {
                return action;
            }
            let action = self.SwitchToTransform(&effect.LocalTransformSpaceUnalias());
            if action.is_some() {
                return action;
            }
        } else {
            let action = self.EndClips();
            if action.is_some() {
                return action;
            }
        }
        let filter = effect.Filter();
        let has_filter = filter.is_some();
        let has_backdrop = effect.BackdropFilter().is_some();
        let has_opacity = effect.Opacity() != 1.0;
        let has_other = effect.BlendMode() != BlendMode::kSrcOver;
        debug_assert!(!has_filter || !(has_opacity || has_other || has_backdrop));
        let mut save_layer_id = K_NOT_FOUND;
        self.result_.StartPaint();
        if !has_filter {
            if has_other {
                let mut flags = PaintFlags::default();
                flags.setBlendMode(effect.BlendMode());
                flags.setAlphaf(effect.Opacity());
                if has_backdrop {
                    save_layer_id = self.EmitBackdropFilter(effect, flags);
                } else {
                    save_layer_id = self.result_.PushEffectLayer(
                        effect,
                        PaintOp::SaveLayer {
                            bounds: None,
                            flags,
                        },
                    );
                }
            } else if has_backdrop {
                let mut flags = PaintFlags::default();
                flags.setAlphaf(effect.Opacity());
                save_layer_id = self.EmitBackdropFilter(effect, flags);
            } else {
                save_layer_id = self.result_.PushEffectLayer(
                    effect,
                    PaintOp::SaveLayerAlpha {
                        bounds: None,
                        alpha: effect.Opacity(),
                    },
                );
            }
        } else {
            let mut flags = PaintFlags::default();
            flags.image_filter = Some(BuildImageFilter(filter.unwrap()));
            save_layer_id = self.result_.PushEffectLayer(
                effect,
                PaintOp::SaveLayer {
                    bounds: None,
                    flags,
                },
            );
        }
        self.result_.EndPaintOfPairedBegin();
        debug_assert!(save_layer_id != K_NOT_FOUND);
        let input_clip = self.current_clip_.clone();
        self.PushState(PairedType::Effect);
        self.effect_bounds_stack_.push(EffectBoundsInfo {
            save_layer_id,
            transform: self.current_transform_.clone(),
            bounds: RectF::default(),
        });
        self.current_clip_ = input_clip;
        self.current_effect_ = effect.clone();
        if effect.HasReferenceFilter() && effect.Filter().is_some() {
            let bounds = effect.FilterOutputBounds();
            self.effect_bounds_stack_.last_mut().unwrap().bounds = bounds.into();
            self.result_.StartPaint();
            self.result_
                .EndPaintOfUnpaired(self.chunk_to_layer_mapper_.MapVisualRect(bounds));
        }
        if effect.BackdropFilter().is_some() {
            let bounds = ToEnclosingRect(PathBounds(&effect.BackdropFilterBounds()));
            self.effect_bounds_stack_.last_mut().unwrap().bounds = bounds.into();
            self.result_.StartPaint();
            self.result_
                .EndPaintOfUnpaired(self.chunk_to_layer_mapper_.MapVisualRect(bounds));
            self.PushState(PairedType::EffectContents);
            self.effect_bounds_stack_.push(EffectBoundsInfo {
                save_layer_id,
                transform: self.current_transform_.clone(),
                bounds: RectF::default(),
            });
            self.result_.StartPaint();
            save_layer_id = self.result_.push(PaintOp::SaveLayerAlpha {
                bounds: None,
                alpha: 1.0,
            });
            self.result_.EndPaintOfPairedBegin();
        }
        let _ = save_layer_id;
        ScrollTranslationAction::None
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:838-850.
    fn UpdateEffectBounds(&mut self, bounds: RectF, transform: &TransformNode) {
        if self.effect_bounds_stack_.is_empty() || bounds.IsEmpty() {
            return;
        }
        let info = self.effect_bounds_stack_.last_mut().unwrap();
        let mut mapped = bounds;
        GeometryMapper::<Mapper>::SourceToDestinationRect(transform, &info.transform, &mut mapped);
        info.bounds.Union(mapped);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:852-886.
    fn EndEffect(&mut self) {
        #[cfg(debug_assertions)]
        {
            let state = self.state_stack_.last().unwrap();
            debug_assert!(state.IsEffect());
            if !state.IsEffectContents() && !state.has_effect_hierarchy_issue {
                debug_assert!(
                    self.current_effect_.UnaliasedParent().as_ref() == Some(&state.effect)
                );
            }
            debug_assert!(self.current_clip_ == state.clip);
        }
        debug_assert!(!self.effect_bounds_stack_.is_empty());
        let info = self.effect_bounds_stack_.last().unwrap();
        let mut bounds = info.bounds;
        if self.current_effect_.Filter().is_none() {
            if !bounds.IsEmpty() {
                self.result_
                    .UpdateSaveLayerBounds(info.save_layer_id, bounds);
            }
        } else {
            self.result_
                .UpdateSaveLayerBounds(info.save_layer_id, bounds);
            bounds = self.current_effect_.MapRect(ToEnclosingRect(bounds)).into();
        }
        self.effect_bounds_stack_.pop();
        self.EndTransform();
        let transform = self.current_transform_.clone();
        self.UpdateEffectBounds(bounds, &transform);
        self.PopState();
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:888-899.
    fn EndClips(&mut self) -> ScrollTranslationAction<TransformNode> {
        while self.state_stack_.last().is_some_and(StateEntry::IsClip) {
            self.EndClip();
        }
        if self.state_stack_.is_empty()
            && self
                .outer_state_stack_
                .is_some_and(|stack| stack.last().is_some_and(StateEntry::IsClip))
        {
            return ScrollTranslationAction::End;
        }
        ScrollTranslationAction::None
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:901-907.
    fn EndClip(&mut self) {
        debug_assert!(self.state_stack_.last().unwrap().IsClip());
        debug_assert!(self.state_stack_.last().unwrap().effect == self.current_effect_);
        self.EndTransform();
        self.PopState();
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:909-915.
    fn PushState(&mut self, kind: PairedType) {
        self.state_stack_.push(StateEntry {
            transform: self.current_transform_.clone(),
            clip: self.current_clip_.clone(),
            effect: self.current_effect_.clone(),
            previous_transform: self.previous_transform_.clone(),
            type_: kind,
            #[cfg(debug_assertions)]
            has_effect_hierarchy_issue: false,
        });
        self.previous_transform_ = None;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:917-929.
    fn PopState(&mut self) {
        debug_assert!(self.previous_transform_.is_none());
        if self.state_stack_.last().unwrap().NeedsRestore() {
            self.AppendRestore();
        }
        let state = self.state_stack_.pop().unwrap();
        self.current_transform_ = state.transform;
        self.previous_transform_ = state.previous_transform;
        self.current_clip_ = state.clip;
        self.current_effect_ = state.effect;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:931-969.
    fn SwitchToTransform(
        &mut self,
        target: &TransformNode,
    ) -> ScrollTranslationAction<TransformNode> {
        if target == &self.current_transform_ {
            return ScrollTranslationAction::None;
        }
        self.EndTransform();
        if target == &self.current_transform_ {
            return ScrollTranslationAction::None;
        }
        let action = self.ComputeScrollTranslationAction(target);
        if action.is_some() {
            return action;
        }
        let mut projection = GfxTransform::default();
        let valid = self.TargetToCurrentProjection(target, &mut projection);
        if valid && projection.as_source().IsIdentity() {
            return ScrollTranslationAction::None;
        }
        self.result_.StartPaint();
        self.result_.push(PaintOp::Save);
        if !valid {
            self.result_.push(PaintOp::ClipRect {
                rect: RectF::default(),
                difference: false,
                antialias: false,
            });
        } else if IsIdentityOr2dTranslation(&projection) {
            let delta = To2dTranslation(&projection);
            self.result_
                .push(PaintOp::Translate(delta.x(), delta.y()));
        } else {
            self.result_.push(PaintOp::Concat(projection));
        }
        self.result_.EndPaintOfPairedBegin();
        self.previous_transform_ = Some(self.current_transform_.clone());
        self.current_transform_ = target.clone();
        ScrollTranslationAction::None
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:971-981.
    fn EndTransform(&mut self) {
        let Some(previous) = self.previous_transform_.as_ref() else {
            return;
        };
        self.result_.StartPaint();
        self.result_.push(PaintOp::Restore);
        self.result_.EndPaintOfPairedEnd();
        self.current_transform_ = previous.clone();
        self.previous_transform_ = None;
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:610-618.
fn HasRealEffects(current: &EffectNode, ancestor: &EffectNode) -> bool {
    let mut node = current.clone();
    while &node != ancestor {
        if node.HasRealEffects() {
            return true;
        }
        node = node.UnaliasedParent().expect("source effect ancestor");
    }
    false
}
impl<R: ConversionResult> ConversionContext<'_, R> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:982-1030.
    fn EmitDrawScrollingContentsOp(
        &mut self,
        chunks: &PaintChunkSubset,
        index: &mut usize,
        end: usize,
        scroll_translation: &TransformNode,
    ) {
        assert!(R::DISPLAY_LIST, "source unspecialized NOTREACHED");
        assert!(self.services.features.raster_inducing_scroll);
        assert!(scroll_translation.ScrollNode().is_some());
        debug_assert!(self.previous_transform_.is_none());
        let container_transform = scroll_translation
            .UnaliasedParent()
            .expect("source scroll translation parent");
        let action = self.SwitchToTransform(&container_transform);
        assert!(!action.is_some());
        let mut scrolling_list = self.services.CreateDisplayItemList();
        let state = PropertyTreeState::new(
            scroll_translation.clone(),
            self.current_clip_.clone(),
            self.current_effect_.clone(),
        );
        {
            let mut result = DisplayItemListResult(&mut scrolling_list);
            ConversionContext::new(
                &state,
                Vector2dF::default(),
                &mut result,
                Some(&self.state_stack_),
                self.services,
            )
            .ConvertRange(chunks, index, end, None);
        }
        self.EndTransform();
        scrolling_list.Finalize();
        let overflow = scroll_translation.ScrollNode().unwrap().OverflowClipNode();
        let (clip, rect) = if let Some(clip) = overflow {
            let rect = clip.PaintClipRect().rect;
            (clip, rect)
        } else {
            (
                self.chunk_to_layer_mapper_.ChunkState().clip(),
                InfiniteIntRect().into(),
            )
        };
        let state = PropertyTreeState::new(
            container_transform.clone(),
            clip,
            self.chunk_to_layer_mapper_.LayerState().effect(),
        );
        let visual_rect = self
            .chunk_to_layer_mapper_
            .MapVisualRectFromState(ToEnclosingRect(rect), &state);
        self.result_.PushDrawScrollingContentsOp(
            scroll_translation
                .ScrollNode()
                .unwrap()
                .GetCompositorElementId(),
            Arc::new(scrolling_list),
            visual_rect,
        );
        self.UpdateEffectBounds(rect, &container_transform);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:282-289,1032-1082.
    fn ComputeScrollTranslationAction(
        &self,
        target: &TransformNode,
    ) -> ScrollTranslationAction<TransformNode> {
        // Native primary template returns {}, DisplayItemList specialization
        // runs the exact decision tree below. No runtime adapter policy.
        if !R::DISPLAY_LIST {
            return ScrollTranslationAction::None;
        }
        if !self.services.features.raster_inducing_scroll {
            return ScrollTranslationAction::None;
        }
        let target_scroll = target.NearestScrollTranslationNode();
        if target_scroll == self.current_scroll_translation_ {
            return ScrollTranslationAction::None;
        }
        if IsInCanvasChild(&self.chunk_to_layer_mapper_.ChunkState().effect())
            && target_scroll
                .ScrollNode()
                .is_some_and(|scroll| scroll.CompositedScrollingNotPreferred())
        {
            return ScrollTranslationAction::None;
        }
        let chunk_scroll = self
            .chunk_to_layer_mapper_
            .ChunkState()
            .transform()
            .NearestScrollTranslationNode();
        if !target_scroll.IsAncestorOf(&chunk_scroll) {
            return ScrollTranslationAction::None;
        }
        if target_scroll.ParentScrollTranslationNode().as_ref()
            == Some(&self.current_scroll_translation_)
        {
            return ScrollTranslationAction::Start(target_scroll);
        }
        debug_assert!(target_scroll.IsAncestorOf(&self.current_scroll_translation_));
        ScrollTranslationAction::End
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1084-1110.
    // Blink reads `drawing->GetPaintRecord()` here and again in ConvertRange's
    // item loop; both are the DrawingDisplayItem's one retained PaintRecord.
    // Rechrom's GetPaintRecord lowers a record lease on each call, so the
    // single drawing item's record produced here is handed back through
    // `single_record` and reused by ConvertRange for that same item instead
    // of being lowered twice per converted chunk.
    fn HasDrawing(
        &self,
        artifact: &Arc<PaintArtifact>,
        chunk: &PaintChunk,
        state: &PropertyTreeState,
        single_record: &mut Option<R::ItemRecord>,
    ) -> bool {
        let access = paint_artifact::artifact_access();
        if state.effect() != self.current_effect_ {
            return true;
        }
        let items = DisplayItemsForChunk(artifact, &access, chunk);
        if items.len() == 0 {
            return false;
        }
        if items.len() > 1 {
            return true;
        }
        let item = &items[0];
        if IsDrawing(item) {
            let record = R::ItemRecord(artifact, item, self.services);
            let empty = R::ItemRecordIsEmpty(&record);
            if empty && state.effect().IsRoot() {
                return false;
            }
            // ConvertRange paints a scrollbar item through PaintScrollbar.
            if !IsScrollbar(item) {
                *single_record = Some(record);
            }
        }
        true
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1112-1208.
    fn ConvertRange(
        &mut self,
        chunks: &PaintChunkSubset,
        index: &mut usize,
        end: usize,
        cull: Option<&Rect>,
    ) {
        let access = paint_artifact::artifact_access();
        // index is the native resident subset iterator position. The Start
        // branch deliberately leaves it unchanged after nested return, exactly
        // canceling native --chunk_it/for-loop ++chunk_it without unsigned wrap.
        while *index != end {
            let chunk = chunks.chunk(&access, *index);
            if chunk.effectively_invisible {
                *index += 1;
                continue;
            }
            let state = properties_unalias(chunk);
            // The single drawing item's record, when HasDrawing produced it.
            let mut single_record: Option<R::ItemRecord> = None;
            if !self.HasDrawing(chunks.artifact(), chunk, &state, &mut single_record) {
                *index += 1;
                continue;
            }
            self.TranslateForLayerOffsetOnce();
            self.chunk_to_layer_mapper_
                .SwitchToChunkWithState(
                    &properties_unalias(chunk),
                    raster_effect_outset(chunk),
                    &state,
                );
            if let Some(cull) = cull {
                let visual = self
                    .chunk_to_layer_mapper_
                    .MapVisualRect(drawable_bounds(chunk));
                if !cull.Intersects(visual) {
                    *index += 1;
                    continue;
                }
            }
            let mut action = self.SwitchToEffect(&state.effect());
            if !action.is_some() {
                action = self.SwitchToClip(&state.clip());
            }
            if !action.is_some() {
                action = self.SwitchToTransform(&state.transform());
            }
            match action {
                ScrollTranslationAction::Start(scroll) => {
                    self.EmitDrawScrollingContentsOp(chunks, index, end, &scroll);
                    continue;
                }
                ScrollTranslationAction::End if self.outer_state_stack_.is_some() => return,
                _ => {}
            }
            for item in DisplayItemsForChunk(chunks.artifact(), &access, chunk) {
                // ScrollbarDisplayItem::Paint and DrawingDisplayItem::GetPaintRecord
                // both read the item's retained record range.
                let record = if IsScrollbar(item) {
                    R::ItemRecord(chunks.artifact(), item, self.services)
                } else if IsDrawing(item) {
                    match single_record.take() {
                        Some(record) => record,
                        None => R::ItemRecord(chunks.artifact(), item, self.services),
                    }
                } else {
                    continue;
                };
                let can_ignore_record = state.effect().IsRoot();
                let empty = R::ItemRecordIsEmpty(&record);
                if empty && can_ignore_record {
                    continue;
                }
                let rect = self.chunk_to_layer_mapper_.MapVisualRect(visual_rect(item));
                if cull.is_some_and(|c| can_ignore_record && !c.Intersects(rect)) {
                    continue;
                }
                self.result_.StartPaint();
                if !empty {
                    self.result_.PushItemRecord(record);
                }
                self.result_.EndPaintOfUnpaired(rect);
            }
            self.UpdateEffectBounds(drawable_bounds(chunk).into(), &state.transform());
            *index += 1;
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1210-1222.
// The DisplayItemList conversion of PaintChunksToCcLayer::ConvertInto; its
// under-invalidation check (cc:1223-1238) is layerize_compositing's
// ConvertInto, which calls this and ConvertIntoPaintOpBuffer.
pub fn ConvertIntoDisplayItemList(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    offset: Vector2dF,
    list: &mut DisplayItemList,
    services: &ConversionServices<'_>,
) {
    let mut result = DisplayItemListResult(list);
    ConversionContext::new(state, offset, &mut result, None, services).Convert(chunks, None);
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1226-1231,1240-1247.
// ConversionContext<cc::PaintOpBuffer>(...).Convert(chunks, cull) into
// `buffer`, as Convert and ConvertInto's under-invalidation check run it.
pub fn ConvertIntoPaintOpBuffer(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    offset: Vector2dF,
    cull: Option<&Rect>,
    buffer: &mut PaintOpBuffer,
    services: &ConversionServices<'_>,
) {
    let mut result = PaintOpBufferExt(buffer);
    ConversionContext::new(state, offset, &mut result, None, services).Convert(chunks, cull);
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1240-1247.
pub fn Convert(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    cull: Option<&Rect>,
    services: &ConversionServices<'_>,
) -> PaintRecord {
    let mut buffer = services.CreatePaintOpBuffer();
    ConvertIntoPaintOpBuffer(chunks, state, Vector2dF::default(), cull, &mut buffer, services);
    buffer.ReleaseAsRecord()
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1240-1247.
// Convert's ConversionContext(state, gfx::Vector2dF(), result).Convert(chunks,
// cull) into another result: PaintArtifact::GetPaintRecord's
// (crate::artifact_record).
pub(crate) fn ConvertIntoResult<R: ConversionResult>(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    cull: Option<&Rect>,
    result: &mut R,
    services: &ConversionServices<'_>,
) {
    ConversionContext::new(state, Vector2dF::default(), result, None, services).Convert(chunks, cull);
}