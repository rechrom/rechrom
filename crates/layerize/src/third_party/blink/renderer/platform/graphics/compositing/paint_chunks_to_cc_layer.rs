// Translation status: complete
// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.h:1-28,45-81.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1-39.
// Includes, namespace and static-only declarations map to this Rust module.
use super::chunk_to_layer_mapper::ChunkToLayerMapper;
use crate::{
    adapter::{
        display_item_list::DisplayPaintOpBuffer,
        geometry::{Point, PointF, RRectF, Rect, RectF, ToEnclosingRect, Vector2dF},
        input_types::ElementId,
        layer_tree_impl::SelectionBoundType,
        main_layer::LayerContext,
        paint_geometry::RasterEffectOutset,
        pending_layer::{
            PendingClipNode, PendingEffectNode, PendingPropertyTreeState,
            PendingTransformNode,
        },
        property_types::BlendMode,
    },
    cc::{
        base::region::Region,
        input::{
            hit_test_opaqueness::HitTestOpaqueness,
            layer_selection_bound::{LayerSelection, LayerSelectionBound},
            touch_action::TouchAction,
        },
        layers::{
            layer::LayerRef, scroll_hit_test_rect::ScrollHitTestRect,
            touch_action_region::TouchActionRegion,
        },
    },
    commit::{skia_region::SkRegion, MainFamily},
    runtime::{
        metadata,
        paint::{
            self as paint_values, CpuClipPath, CpuGeometryMapper, CpuOperationsFilter,
            CpuPaintFilter, DisplayItem, PaintArtifact, PaintChunk, PaintChunkSubset,
            RecordedDisplayItemKind,
        },
        paint_services::CpuMainPaintServices,
    },
    third_party::blink::renderer::platform::graphics::paint::raster_invalidation_tracking::RasterInvalidationTracking,
};
use ::paint::artifact::{
    paint_clip_path::PaintClipPath, ArtifactAccess, PaintHitTestData, PaintLayerSelectionData,
    PaintRect, PaintTrackedElementRect,
};
use crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper::GeometryMapper;
use std::sync::Arc;
const K_NOT_FOUND: usize = usize::MAX;

// The live Paint values the conversion reads and the cc values it writes.
type TransformNode = paint_values::TransformNode<SkRegion>;
type GfxTransform = crate::runtime::geometry::Transform<SkRegion>;
type ClipNode = paint_values::ClipNode<SkRegion>;
type EffectNode = paint_values::EffectNode<SkRegion>;
type ScrollNode = paint_values::ScrollNode<SkRegion>;
type PropertyTreeState = paint_values::PropertyTreeState<SkRegion>;
type Mapper = CpuGeometryMapper<SkRegion>;
type PaintServices = CpuMainPaintServices<SkRegion>;
type PaintRecord = paint_values::CpuPaintRecord<SkRegion>;
type PaintOpBuffer = paint_values::CpuPaintOpBuffer<SkRegion>;
type PaintOp = paint_values::CpuPaintOp<SkRegion>;
type PaintFlags = paint_values::CpuPaintFlags<SkRegion>;
type DisplayItemList = paint_values::ContentDisplayItemList<SkRegion>;
type FilterOperations = ::paint::artifact::cc::paint::filter_operations::FilterOperations;
type RegionCaptureData = Vec<([u64; 2], PaintRect)>;
type TrackedData = Vec<PaintTrackedElementRect>;

fn rect(p: PaintRect) -> Rect {
    ToEnclosingRect(RectF::new(
        p.x as f32,
        p.y as f32,
        p.width as f32,
        p.height as f32,
    ))
}
fn rect_f(p: PaintRect) -> RectF {
    RectF::new(p.x as f32, p.y as f32, p.width as f32, p.height as f32)
}

// PaintChunk accessors (paint_chunk.h).
fn drawable_bounds(chunk: &PaintChunk) -> Rect {
    rect(chunk.drawable_bounds)
}
fn bounds_rect(chunk: &PaintChunk) -> Rect {
    rect(chunk.bounds)
}
fn IsScrollHitTest(chunk: &PaintChunk) -> bool {
    chunk.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kScrollHitTest
}
fn IsScrollbarHitTest(chunk: &PaintChunk) -> bool {
    chunk.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kScrollbarHitTest
}
fn IsResizerScrollHitTest(chunk: &PaintChunk) -> bool {
    chunk.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kResizerScrollHitTest
}
fn metadata_of(chunk: &PaintChunk) -> &::paint::artifact::PaintChunkCompositorData {
    chunk
        .compositor
        .as_deref()
        .expect("validated native derived data")
}
fn hit_test_data(chunk: &PaintChunk) -> Option<&PaintHitTestData> {
    metadata_of(chunk).hit_test_data.as_deref()
}
fn region_capture_data(chunk: &PaintChunk) -> Option<&RegionCaptureData> {
    metadata_of(chunk).region_capture_data.as_deref()
}
fn tracked_element_rects(chunk: &PaintChunk) -> Option<&TrackedData> {
    metadata_of(chunk).tracked_element_rects.as_deref()
}
fn layer_selection_data(chunk: &PaintChunk) -> Option<&PaintLayerSelectionData> {
    metadata_of(chunk).layer_selection_data.as_deref()
}
fn hit_test_opaqueness(chunk: &PaintChunk) -> HitTestOpaqueness {
    use ::paint::artifact::PaintHitTestOpaqueness::*;
    match metadata_of(chunk).hit_test_opaqueness {
        Transparent => HitTestOpaqueness::kTransparent,
        Mixed => HitTestOpaqueness::kMixed,
        Opaque => HitTestOpaqueness::kOpaque,
    }
}
fn display_item_count(chunk: &PaintChunk) -> usize {
    (chunk.end_index - chunk.begin_index) as usize
}
/// PaintChunk::properties.Unalias() (paint_chunk.h:144), retaining the live nodes.
pub(crate) fn properties_unalias(chunk: &PaintChunk) -> PropertyTreeState {
    PropertyTreeState::from_source(&chunk.properties)
}
/// PaintChunk::raster_effect_outset (paint_chunk.h:176).
pub(crate) fn raster_effect_outset(chunk: &PaintChunk) -> RasterEffectOutset {
    match chunk.raster_effect_outset {
        ::paint::artifact::RasterEffectOutset::kNone => RasterEffectOutset::kNone,
        ::paint::artifact::RasterEffectOutset::kHalfPixel => RasterEffectOutset::kHalfPixel,
        ::paint::artifact::RasterEffectOutset::kWholePixel => RasterEffectOutset::kWholePixel,
    }
}
// PaintChunkIterator::DisplayItems (paint_chunk_subset.h): the chunk's
// source index range of the artifact's resident items, never copied.
fn DisplayItemsForChunk<'a>(
    artifact: &'a PaintArtifact,
    access: &'a ArtifactAccess,
    chunk: &PaintChunk,
) -> &'a [DisplayItem] {
    &artifact.display_items.get(access)[chunk.begin_index as usize..chunk.end_index as usize]
}

// DisplayItem accessors (display_item.h, drawing_display_item.h,
// scrollbar_display_item.h).
fn visual_rect(item: &DisplayItem) -> Rect {
    rect(item.visual_rect)
}
fn IsDrawing(item: &DisplayItem) -> bool {
    matches!(
        item.kind,
        RecordedDisplayItemKind::Drawing | RecordedDisplayItemKind::Scrollbar
    )
}
fn IsScrollbar(item: &DisplayItem) -> bool {
    matches!(item.kind, RecordedDisplayItemKind::Scrollbar) && item.scrollbar.is_some()
}
fn ScrollbarElementId(item: &DisplayItem) -> ElementId {
    ElementId::new(
        item.scrollbar
            .as_ref()
            .expect("ScrollbarDisplayItem retains its compositor identity")
            .element_id
            .GetInternalValue(),
    )
}
/// DrawingDisplayItem::GetPaintRecord / ScrollbarDisplayItem::Paint: retains
/// the artifact's native record range with the shared value services.
fn GetPaintRecord(
    artifact: &Arc<PaintArtifact>,
    item: &DisplayItem,
    services: &PaintServices,
) -> PaintRecord {
    PaintRecord::from_source(
        ::paint::artifact::PaintRecordForItem(artifact, item)
            .expect("validated native record range"),
        services.PaintValues(),
    )
}

// HitTestData accessors (hit_test_data.h).
fn touch_action_rects(data: &PaintHitTestData) -> impl Iterator<Item = (Rect, TouchAction)> + '_ {
    data.touch_action_rects.iter().map(|(r, bits)| {
        use TouchAction as T;
        let flags = [
            T::kPanLeft,
            T::kPanRight,
            T::kPanUp,
            T::kPanDown,
            T::kPinchZoom,
            T::kDoubleTapZoom,
            T::kInternalPanXScrolls,
            T::kInternalNotWritable,
        ];
        let mut value = T::kNone;
        for (i, flag) in flags.into_iter().enumerate() {
            if bits & (1 << i) != 0 {
                value |= flag;
            }
        }
        (rect(*r), value)
    })
}
fn wheel_event_rects(data: &PaintHitTestData) -> impl Iterator<Item = Rect> + '_ {
    data.wheel_event_rects.iter().copied().map(rect)
}
#[cfg(target_os = "android")]
fn xr_regions(data: &PaintHitTestData) -> impl Iterator<Item = ElementId> + '_ {
    data.xr_regions
        .iter()
        .map(|id| ElementId::new(id.GetInternalValue()))
}
fn scroll_hit_test_rect(data: &PaintHitTestData) -> Rect {
    rect(data.scroll_hit_test_rect)
}
fn scroll_translation(data: &PaintHitTestData) -> Option<TransformNode> {
    data.scroll_translation
        .as_ref()
        .map(|t| TransformNode::from_arc(t.clone()))
}
fn scrolling_contents_cull_rect(data: &PaintHitTestData) -> Rect {
    rect(data.scrolling_contents_cull_rect)
}

// Value operations on gfx::RRectF, gfx::Transform, gfx::Rect and the paint
// path/filter values (ui/gfx/geometry, cc/paint).
fn IsRounded(r: &RRectF) -> bool {
    r.corner_radii.iter().any(|v| v.x() != 0. || v.y() != 0.)
}
fn InfiniteIntRect() -> Rect {
    let r = foundation::infinite_int_rect::InfiniteIntRect();
    Rect::new(r.x(), r.y(), r.width(), r.height())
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
fn ClipPathOp(path: &PaintClipPath) -> Arc<CpuClipPath<SkRegion>> {
    Arc::new(CpuClipPath::<SkRegion>::FromPaintPath(path))
}
// cc::RenderSurfaceFilters::BuildImageFilter over the compositor filter list.
fn BuildImageFilter(ops: FilterOperations) -> CpuPaintFilter {
    Arc::new(CpuOperationsFilter(ops))
}
fn IsIdentityOr2dTranslation(t: &GfxTransform) -> bool {
    t.as_source().IsIdentityOrTranslation() && t.as_source().rc(2, 3) == 0.
}
fn To2dTranslation(t: &GfxTransform) -> Vector2dF {
    let p = t.as_source().To2dTranslation();
    Vector2dF::new(p.x(), p.y())
}
fn ToRoundedPoint(p: PointF) -> Point {
    Point::new(p.x().round() as i32, p.y().round() as i32)
}
fn BoundingRect(a: Point, b: Point) -> Rect {
    Rect::FromBounds(
        a.x().min(b.x()),
        a.y().min(b.y()),
        a.x().max(b.x()),
        a.y().max(b.y()),
    )
}
fn OffsetRect(r: &mut Rect, x: i32, y: i32) {
    r.x = r.x.saturating_add(x);
    r.y = r.y.saturating_add(y)
}
fn OutsetRect(r: &mut Rect, n: i32) {
    *r = Rect::FromBounds(
        r.x.saturating_sub(n),
        r.y.saturating_sub(n),
        r.right().saturating_add(n),
        r.bottom().saturating_add(n),
    );
}
#[cfg(debug_assertions)]
fn LogClipHierarchyIssue(services: &PaintServices, target: &ClipNode, current: &ClipNode) {
    services
        .Platform()
        .Diagnostic(&format!("clip hierarchy target={target:?} current={current:?}"))
}
#[cfg(debug_assertions)]
fn LogEffectHierarchyIssue(services: &PaintServices, target: &EffectNode, current: &EffectNode) {
    services
        .Platform()
        .Diagnostic(&format!("effect hierarchy target={target:?} current={current:?}"))
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.h:29-43.
pub struct RasterUnderInvalidationCheckingParams<'a> {
    pub tracking: &'a mut RasterInvalidationTracking,
    pub interest_rect: Rect,
    pub debug_name: String,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:41-51.
fn IsInCanvasChild(starting: &EffectNode) -> bool {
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
// instantiations (cc::DisplayItemList and cc::PaintOpBuffer).
trait ConversionResult {
    const DISPLAY_LIST: bool;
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
    chunk_to_layer_mapper_: ChunkToLayerMapper<'a, Mapper>,
    translated_for_layer_offset_: bool,
    current_transform_: TransformNode,
    current_clip_: ClipNode,
    current_effect_: EffectNode,
    current_scroll_translation_: TransformNode,
    previous_transform_: Option<TransformNode>,
    result_: &'a mut R,
    outer_state_stack_: Option<&'a [StateEntry]>,
    services: &'a PaintServices,
}
impl<'a, R: ConversionResult> ConversionContext<'a, R> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:163-176.
    fn new(
        state: &PropertyTreeState,
        offset: Vector2dF,
        result: &'a mut R,
        outer: Option<&'a [StateEntry]>,
        services: &'a PaintServices,
    ) -> Self {
        let transform = state.transform();
        let scroll = transform.NearestScrollTranslationNode();
        Self {
            state_stack_: Vec::new(),
            effect_bounds_stack_: Vec::new(),
            chunk_to_layer_mapper_: ChunkToLayerMapper::new(services.GeometryMapper().as_ref(), state, offset),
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
            self.services.GeometryMapper().as_ref(),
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
    services: &PaintServices,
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
        return clip_rect.rect.Contains(combined.rect);
    }
    if clip_rounded {
        if combined.rect.Contains(clip_rect.rect) {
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
                self.result_.push(PaintOp::ClipPath {
                    path: ClipPathOp(&path),
                    difference: false,
                    antialias,
                });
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
        let id = self.result_.push(PaintOp::SaveLayerFilters {
            bounds: Some(PathBounds(&path)),
            filters: Vec::new(),
            backdrop_filter: BuildImageFilter(filter),
            flags,
        });
        self.result_.push(PaintOp::Save);
        if let Some(rect) = PathIsRect(&path) {
            self.result_.push(PaintOp::ClipRect {
                rect,
                difference: true,
                antialias: false,
            });
        } else {
            self.result_.push(PaintOp::ClipPath {
                path: ClipPathOp(&path),
                difference: true,
                antialias: true,
            });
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
                    save_layer_id = self.result_.push(PaintOp::SaveLayer {
                        bounds: None,
                        flags,
                    });
                }
            } else if has_backdrop {
                let mut flags = PaintFlags::default();
                flags.setAlphaf(effect.Opacity());
                save_layer_id = self.EmitBackdropFilter(effect, flags);
            } else {
                save_layer_id = self
                    .result_
                    .push(PaintOp::SaveLayerAlpha {
                        bounds: None,
                        alpha: effect.Opacity(),
                    });
            }
        } else {
            let mut flags = PaintFlags::default();
            flags.image_filter = Some(BuildImageFilter(filter.unwrap()));
            save_layer_id = self.result_.push(PaintOp::SaveLayer {
                        bounds: None,
                        flags,
                    });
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
        single_record: &mut Option<PaintRecord>,
    ) -> bool {
        let access = ::paint::artifact::artifact_access();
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
            let record = GetPaintRecord(artifact, item, self.services);
            let empty = record.is_empty();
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
        let access = ::paint::artifact::artifact_access();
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
            let mut single_record = None;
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
                    GetPaintRecord(chunks.artifact(), item, self.services)
                } else if IsDrawing(item) {
                    match single_record.take() {
                        Some(record) => record,
                        None => GetPaintRecord(chunks.artifact(), item, self.services),
                    }
                } else {
                    continue;
                };
                let can_ignore_record = state.effect().IsRoot();
                if record.is_empty() && can_ignore_record {
                    continue;
                }
                let rect = self.chunk_to_layer_mapper_.MapVisualRect(visual_rect(item));
                if cull.is_some_and(|c| can_ignore_record && !c.Intersects(rect)) {
                    continue;
                }
                self.result_.StartPaint();
                if !record.is_empty() {
                    self.result_.push(PaintOp::DrawRecord(record));
                }
                self.result_.EndPaintOfUnpaired(rect);
            }
            self.UpdateEffectBounds(drawable_bounds(chunk).into(), &state.transform());
            *index += 1;
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1210-1238.
pub fn ConvertInto(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    offset: Vector2dF,
    checking: Option<RasterUnderInvalidationCheckingParams<'_>>,
    list: &mut DisplayItemList,
    services: &PaintServices,
) {
    {
        let mut result = DisplayItemListResult(list);
        ConversionContext::new(state, offset, &mut result, None, services).Convert(chunks, None);
    }
    if let Some(params) = checking {
        // PaintRecorder::beginRecording / DrawPicture /
        // finishRecordingAsPicture over a fresh op buffer.
        let mut recorder = services.CreatePaintOpBuffer();
        let mut buffer = services.CreatePaintOpBuffer();
        {
            let mut result = PaintOpBufferExt(&mut buffer);
            ConversionContext::new(state, offset, &mut result, None, services)
                .Convert(chunks, None);
        }
        recorder.push(PaintOp::DrawRecord(buffer.ReleaseAsRecord()));
        params.tracking.CheckUnderInvalidations(
            &params.debug_name,
            recorder.ReleaseAsRecord(),
            params.interest_rect,
        );
        let record = params.tracking.UnderInvalidationRecord();
        if !record.is_empty() {
            list.StartPaint();
            list.push(PaintOp::DrawRecord(record));
            list.EndPaintOfUnpaired(params.interest_rect);
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1240-1247.
pub fn Convert(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    cull: Option<&Rect>,
    services: &PaintServices,
) -> PaintRecord {
    let mut buffer = services.CreatePaintOpBuffer();
    {
        let mut result = PaintOpBufferExt(&mut buffer);
        ConversionContext::new(state, Vector2dF::default(), &mut result, None, services)
            .Convert(chunks, cull);
    }
    buffer.ReleaseAsRecord()
}
// PaintedSelectionBound (painted_selection_bound.h) in the layer's
// SelectionBoundType.
#[derive(Clone, Copy)]
struct PaintedSelectionBound {
    r#type: SelectionBoundType,
    edge_start: Point,
    edge_end: Point,
}
impl From<::paint::artifact::PaintSelectionBound> for PaintedSelectionBound {
    fn from(s: ::paint::artifact::PaintSelectionBound) -> Self {
        use ::paint::artifact::PaintSelectionBoundType::*;
        Self {
            r#type: match s.bound_type {
                Left => SelectionBoundType::LEFT,
                Right => SelectionBoundType::RIGHT,
                Center => SelectionBoundType::CENTER,
                Empty => SelectionBoundType::EMPTY,
                Hidden => SelectionBoundType::HIDDEN,
            },
            edge_start: Point::new(s.edge_start[0], s.edge_start[1]),
            edge_end: Point::new(s.edge_end[0], s.edge_end[1]),
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1249-1265.
struct NonCompositedScroll {
    scroll_translation: TransformNode,
    layer_hit_test_rect: Rect,
    hit_test_opaqueness: HitTestOpaqueness,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1267-1334.
struct LayerPropertiesUpdater<'a, 'c> {
    chunk_to_layer_mapper_: ChunkToLayerMapper<'a, Mapper>,
    layer_: &'a LayerRef<MainFamily>,
    chunks_: &'a PaintChunkSubset,
    layer_selection_: &'a mut LayerSelection,
    selection_only_: bool,
    layer_scroll_translation_: TransformNode,
    touch_action_region_: TouchActionRegion<SkRegion>,
    last_disable_cursor_control_: TouchAction,
    last_disable_cursor_control_scroll_: Option<ScrollNode>,
    wheel_event_region_: Region<SkRegion>,
    #[cfg(target_os = "android")]
    xr_hit_test_order_: Vec<ElementId>,
    main_thread_scroll_hit_test_region_: Region<SkRegion>,
    capture_bounds_: metadata::RegionCaptureBounds,
    tracked_element_rects_: metadata::TrackedElementRects,
    top_non_composited_scrolls_: Vec<NonCompositedScroll>,
    c: &'a mut LayerContext<'c, MainFamily>,
    services: &'a PaintServices,
}
impl<'a, 'c> LayerPropertiesUpdater<'a, 'c> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1271-1282.
    fn new(
        layer: &'a LayerRef<MainFamily>,
        state: &PropertyTreeState,
        chunks: &'a PaintChunkSubset,
        selection: &'a mut LayerSelection,
        selection_only: bool,
        c: &'a mut LayerContext<'c, MainFamily>,
        services: &'a PaintServices,
    ) -> Self {
        Self {
            chunk_to_layer_mapper_: ChunkToLayerMapper::new(
                services.GeometryMapper().as_ref(),
                state,
                layer.offset_to_transform_parent(c),
            ),
            layer_: layer,
            chunks_: chunks,
            layer_selection_: selection,
            selection_only_: selection_only,
            layer_scroll_translation_: state.transform().NearestScrollTranslationNode(),
            touch_action_region_: TouchActionRegion::new(),
            last_disable_cursor_control_: TouchAction::kNone,
            last_disable_cursor_control_scroll_: None,
            wheel_event_region_: Region::default(),
            #[cfg(target_os = "android")]
            xr_hit_test_order_: Vec::new(),
            main_thread_scroll_hit_test_region_: Region::default(),
            capture_bounds_: Default::default(),
            tracked_element_rects_: Default::default(),
            top_non_composited_scrolls_: Vec::new(),
            c,
            services,
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1336-1364.
    fn ShouldDisableCursorControl(&mut self) -> TouchAction {
        let mut scroll = self
            .chunk_to_layer_mapper_
            .ChunkState()
            .transform()
            .NearestScrollTranslationNode()
            .ScrollNode();
        if scroll == self.last_disable_cursor_control_scroll_ {
            return self.last_disable_cursor_control_;
        }
        self.last_disable_cursor_control_scroll_ = scroll.clone();
        self.last_disable_cursor_control_ = TouchAction::kNone;
        while let Some(node) = scroll {
            if node.UserScrollableHorizontal()
                && node.ContainerRect().width < node.ContentsRect().width
            {
                self.last_disable_cursor_control_ = TouchAction::kInternalPanXScrolls;
                break;
            }
            if !node.PropagatesXScroll() {
                break;
            }
            scroll = node.Parent();
        }
        self.last_disable_cursor_control_
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1366-1384.
    fn UpdateTouchActionRegion(&mut self, data: &PaintHitTestData) {
        let mut rects = touch_action_rects(data).peekable();
        if rects.peek().is_none() {
            return;
        }
        for (rect, mut action) in rects {
            let rect = self.chunk_to_layer_mapper_.MapVisualRect(rect);
            if rect.IsEmpty() {
                continue;
            }
            if action & TouchAction::kPanX != TouchAction::kNone {
                action |= self.ShouldDisableCursorControl();
            }
            self.touch_action_region_.Union(action, &rect);
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1386-1392.
    fn UpdateWheelEventRegion(&mut self, data: &PaintHitTestData) {
        for rect in wheel_event_rects(data) {
            self.wheel_event_region_
                .Union(&self.chunk_to_layer_mapper_.MapVisualRect(rect));
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1394-1399.
    #[cfg(target_os = "android")]
    fn UpdateXrTargetRegion(&mut self, data: &PaintHitTestData) {
        self.xr_hit_test_order_.extend(xr_regions(data));
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1401-1468.
    fn UpdateScrollHitTestData(&mut self, chunk: &PaintChunk) {
        let data = hit_test_data(chunk).unwrap();
        if scroll_hit_test_rect(data).IsEmpty() {
            return;
        }
        if let Some(translation) = scroll_translation(data) {
            let node = translation.ScrollNode();
            if self.services.features.remove_scroll_node_workaround {
                assert!(node.is_some());
            } else {
                debug_assert!(node.is_some());
                if node.is_none() {
                    return;
                }
            }
            let node = node.unwrap();
            let element = node.GetCompositorElementId();
            if !self.services.features.scrolling_contents_cull_rect {
                let tree = self
                    .c
                    .HostMut(self.layer_.host_id().expect("source layer host"))
                    .property_trees_mut()
                    .scroll_tree_mutable();
                if scrolling_contents_cull_rect(data) == InfiniteIntRect()
                    || data
                        .scrolling_contents_cull_rect()
                        .Contains(node.ContentsRect())
                {
                    tree.ClearScrollingContentsCullRect(element);
                } else {
                    tree.SetScrollingContentsCullRect(
                        element,
                        &scrolling_contents_cull_rect(data),
                    );
                }
            }
            if self.layer_.element_id(self.c) == element {
                return;
            }
        }
        if self.services.features.raster_inducing_scroll && scroll_translation(data).is_some() {
            if !IsInCanvasChild(&properties_unalias(chunk).effect())
                || !scroll_translation(data)
                    .unwrap()
                    .ScrollNode()
                    .expect("source scroll node")
                    .CompositedScrollingNotPreferred()
            {
                assert!(IsScrollHitTest(chunk));
                self.AddNonCompositedScroll(chunk);
                return;
            }
        }
        let rect = self
            .chunk_to_layer_mapper_
            .MapVisualRect(scroll_hit_test_rect(data));
        if rect.IsEmpty() {
            return;
        }
        self.main_thread_scroll_hit_test_region_.Union(&rect);
        if IsScrollbarHitTest(chunk) || IsResizerScrollHitTest(chunk) {
            self.touch_action_region_.Union(TouchAction::kNone, &rect);
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1470-1483.
    fn TopNonCompositedScroll(&self, translation: &TransformNode) -> TransformNode {
        let mut node = Some(translation.clone());
        while let Some(current) = node {
            let parent = current.ParentScrollTranslationNode();
            if parent.as_ref() == Some(&self.layer_scroll_translation_) {
                return current;
            }
            node = parent;
        }
        translation.clone()
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1485-1510.
    fn AddNonCompositedScroll(&mut self, chunk: &PaintChunk) {
        debug_assert!(self.services.features.raster_inducing_scroll);
        let translation = scroll_translation(hit_test_data(chunk).unwrap())
            .expect("source scroll translation");
        let top = self.TopNonCompositedScroll(&translation);
        if top == translation {
            let mut opaque = hit_test_opaqueness(chunk);
            if opaque == HitTestOpaqueness::kOpaque
                && !self.chunk_to_layer_mapper_.ClipRect().IsTight()
            {
                opaque = HitTestOpaqueness::kMixed;
            }
            self.top_non_composited_scrolls_.push(NonCompositedScroll {
                scroll_translation: translation,
                layer_hit_test_rect: self
                    .chunk_to_layer_mapper_
                    .MapVisualRect(scroll_hit_test_rect(hit_test_data(chunk).unwrap())),
                hit_test_opaqueness: opaque,
            });
        } else {
            for scroll in &mut self.top_non_composited_scrolls_ {
                if scroll.scroll_translation == top {
                    scroll.hit_test_opaqueness = HitTestOpaqueness::kMixed;
                    break;
                }
            }
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1511-1604.
    fn UpdatePreviousNonCompositedScrolls(&mut self, chunk: &PaintChunk) {
        if self.top_non_composited_scrolls_.is_empty() {
            return;
        }
        debug_assert!(self.services.features.raster_inducing_scroll);
        if hit_test_data(chunk)
            .is_some_and(|data| scroll_translation(data).is_some())
        {
            return;
        }
        if hit_test_opaqueness(chunk) == HitTestOpaqueness::kTransparent {
            return;
        }
        let translation = properties_unalias(chunk)
            .transform()
            .NearestScrollTranslationNode();
        if translation == self.layer_scroll_translation_ {
            let rect = self
                .chunk_to_layer_mapper_
                .MapVisualRect(bounds_rect(chunk));
            for previous in self.top_non_composited_scrolls_.iter_mut().rev() {
                if previous.layer_hit_test_rect.Intersects(rect) {
                    previous.hit_test_opaqueness = HitTestOpaqueness::kMixed;
                }
                if previous.layer_hit_test_rect.Contains(rect) {
                    break;
                }
            }
            return;
        }
        let top = self.TopNonCompositedScroll(&translation);
        if top != translation {
            return;
        }
        let Some(scroll) = self
            .top_non_composited_scrolls_
            .iter_mut()
            .rev()
            .find(|p| p.scroll_translation == translation)
        else {
            return;
        };
        if scroll.hit_test_opaqueness == HitTestOpaqueness::kTransparent {
            scroll.hit_test_opaqueness = HitTestOpaqueness::kMixed;
        }
        if scroll.hit_test_opaqueness == HitTestOpaqueness::kMixed {
            return;
        }
        let rect = scroll.layer_hit_test_rect;
        for previous in self.top_non_composited_scrolls_.iter_mut().rev() {
            if previous.scroll_translation == translation {
                break;
            }
            if previous.layer_hit_test_rect.Intersects(rect) {
                previous.hit_test_opaqueness = HitTestOpaqueness::kMixed;
            }
            if previous.layer_hit_test_rect.Contains(rect) {
                break;
            }
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1624-1634.
    fn UpdateForNonCompositedScrollbar(&mut self, scrollbar: &DisplayItem) {
        let rect = self
            .chunk_to_layer_mapper_
            .MapVisualRect(visual_rect(scrollbar));
        if rect.IsEmpty() {
            return;
        }
        self.main_thread_scroll_hit_test_region_.Union(&rect);
        self.touch_action_region_.Union(TouchAction::kNone, &rect);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1636-1643.
    fn UpdateRegionCaptureData(&mut self, data: &RegionCaptureData) {
        for (id, rect) in data.iter() {
            self.capture_bounds_.0.insert(
                metadata::RegionCaptureCropId(*id),
                self.chunk_to_layer_mapper_.MapVisualRect(self::rect(*rect)),
            );
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1645-1659.
    fn UpdateTrackedElementRects(&mut self, data: &TrackedData) {
        let token = |t: ::paint::artifact::PaintFrameToken| match t {
            ::paint::artifact::PaintFrameToken::Local(v) => metadata::FrameToken::Local(v),
            ::paint::artifact::PaintFrameToken::Remote(v) => metadata::FrameToken::Remote(v),
        };
        for rect in data.iter() {
            let bounds = self.chunk_to_layer_mapper_.MapVisualRect(self::rect(rect.rect));
            self.tracked_element_rects_
                .0
                .entry(metadata::TrackedElementFeature(rect.feature))
                .or_default()
                .push(metadata::TrackedElementRect {
                    id: rect.id,
                    visible_bounds: bounds,
                    should_add_to_compositor_frame_metadata: rect
                        .should_add_to_compositor_frame_metadata,
                    should_exclude_fixed_and_sticky_occlusions: rect
                        .should_exclude_fixed_and_sticky_occlusions,
                    frame_token: rect.frame_token.map(token),
                    parent_frame_token: rect.parent_frame_token.map(|t| match token(t) {
                        metadata::FrameToken::Local(t) => t,
                        metadata::FrameToken::Remote(_) => {
                            unreachable!("PaintInput rejects remote parent frame tokens")
                        }
                    }),
                });
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1661-1665.
    fn MapSelectionBoundPoint(&self, point: Point) -> Point {
        ToRoundedPoint(
            self.chunk_to_layer_mapper_
                .Transform()
                .MapPoint(PointF::new(point.x() as f32, point.y() as f32)),
        )
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1667-1701.
    fn PaintedSelectionBoundToLayerSelectionBound(
        &self,
        bound: PaintedSelectionBound,
    ) -> LayerSelectionBound {
        let mut layer_bound = LayerSelectionBound::default();
        layer_bound.r#type = bound.r#type;
        let mut sample;
        if self.services.features.selection_edge_visibility_uses_full_edge {
            sample = BoundingRect(bound.edge_start, bound.edge_end);
        } else {
            sample = Rect::new(bound.edge_end.x(), bound.edge_end.y(), 0, 0);
            let offset = |start: i32, end: i32| {
                if start < end {
                    -1
                } else if start > end {
                    1
                } else {
                    0
                }
            };
            OffsetRect(
                &mut sample,
                offset(bound.edge_start.x(), bound.edge_end.x()),
                offset(bound.edge_start.y(), bound.edge_end.y()),
            );
        }
        OutsetRect(&mut sample, 1);
        layer_bound.hidden = self.chunk_to_layer_mapper_.MapVisualRect(sample).IsEmpty();
        layer_bound.edge_start = self.MapSelectionBoundPoint(bound.edge_start);
        layer_bound.edge_end = self.MapSelectionBoundPoint(bound.edge_end);
        layer_bound
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1703-1716.
    fn UpdateLayerSelection(&mut self, data: &PaintLayerSelectionData) {
        if let Some(start) = data.start.map(PaintedSelectionBound::from) {
            self.layer_selection_.start = self.PaintedSelectionBoundToLayerSelectionBound(start);
            self.layer_selection_.start.layer_id = self.layer_.id();
        }
        if let Some(end) = data.end.map(PaintedSelectionBound::from) {
            self.layer_selection_.end = self.PaintedSelectionBoundToLayerSelectionBound(end);
            self.layer_selection_.end.layer_id = self.layer_.id();
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1718-1800.
    fn Update(&mut self) {
        let access = ::paint::artifact::artifact_access();
        let mut any_selection_was_painted = false;
        // Copying this borrowed subset reference splits the immutable source
        // input from this updater's mutable state; no chunk/item copy occurs.
        let chunks = self.chunks_;
        for index in 0..chunks.len() {
            let chunk = chunks.chunk(&access, index);
            let scrollbar = NonCompositedScrollbarDisplayItem(
                &access,
                chunks.artifact(),
                chunk,
                self.layer_,
                self.c,
            );
            if (!self.selection_only_
                && (hit_test_data(chunk).is_some()
                    || scrollbar.is_some()
                    || region_capture_data(chunk).is_some()
                    || tracked_element_rects(chunk).is_some()
                    || !self.top_non_composited_scrolls_.is_empty()))
                || layer_selection_data(chunk).is_some()
            {
                self.chunk_to_layer_mapper_
                    .SwitchToChunk(properties_unalias(chunk), raster_effect_outset(chunk));
            }
            if !self.selection_only_ {
                if let Some(data) = hit_test_data(chunk) {
                    self.UpdateTouchActionRegion(data);
                    self.UpdateWheelEventRegion(data);
                    #[cfg(target_os = "android")]
                    self.UpdateXrTargetRegion(data);
                    self.UpdateScrollHitTestData(chunk);
                }
                self.UpdatePreviousNonCompositedScrolls(chunk);
                if let Some(scrollbar) = scrollbar {
                    self.UpdateForNonCompositedScrollbar(scrollbar);
                }
                if let Some(data) = region_capture_data(chunk) {
                    self.UpdateRegionCaptureData(data);
                }
                if let Some(data) = tracked_element_rects(chunk) {
                    self.UpdateTrackedElementRects(data);
                }
            }
            if let Some(data) = layer_selection_data(chunk) {
                any_selection_was_painted |= data.any_selection_was_painted;
                self.UpdateLayerSelection(data);
            }
        }
        if !self.selection_only_ {
            self.layer_
                .SetTouchActionRegion(std::mem::take(&mut self.touch_action_region_), self.c);
            self.layer_
                .SetWheelEventRegion(std::mem::take(&mut self.wheel_event_region_), self.c);
            #[cfg(target_os = "android")]
            self.layer_
                .SetXrHitTestOrder(std::mem::take(&mut self.xr_hit_test_order_), self.c);
            self.layer_
                .SetCaptureBounds(std::mem::take(&mut self.capture_bounds_), self.c);
            self.layer_
                .SetTrackedElementRects(std::mem::take(&mut self.tracked_element_rects_), self.c);
            let mut hit_rects = Vec::new();
            for scroll in &self.top_non_composited_scrolls_ {
                if scroll.hit_test_opaqueness == HitTestOpaqueness::kMixed {
                    self.main_thread_scroll_hit_test_region_
                        .Union(&scroll.layer_hit_test_rect);
                } else if scroll.hit_test_opaqueness == HitTestOpaqueness::kOpaque {
                    hit_rects.push(ScrollHitTestRect {
                        scroll_element_id: scroll
                            .scroll_translation
                            .ScrollNode()
                            .expect("source scroll node")
                            .GetCompositorElementId(),
                        hit_test_rect: scroll.layer_hit_test_rect,
                    });
                }
            }
            self.layer_.SetMainThreadScrollHitTestRegion(
                &self.main_thread_scroll_hit_test_region_,
                self.c,
            );
            self.layer_
                .SetNonCompositedScrollHitTestRects(hit_rects, self.c);
        }
        if any_selection_was_painted {
            if self.layer_selection_.start.r#type == SelectionBoundType::EMPTY {
                self.layer_selection_.start.r#type = SelectionBoundType::LEFT;
                self.layer_selection_.start.hidden = true;
            }
            if self.layer_selection_.end.r#type == SelectionBoundType::EMPTY {
                self.layer_selection_.end.r#type = SelectionBoundType::RIGHT;
                self.layer_selection_.end.hidden = true;
            }
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1606-1622.
fn NonCompositedScrollbarDisplayItem<'a>(
    access: &'a ::paint::artifact::ArtifactAccess,
    artifact: &'a PaintArtifact,
    chunk: &'a PaintChunk,
    layer: &LayerRef<MainFamily>,
    c: &LayerContext<'_, MainFamily>,
) -> Option<&'a DisplayItem> {
    if display_item_count(chunk) != 1 {
        return None;
    }
    let item = &DisplayItemsForChunk(artifact, access, chunk)[0];
    if !IsScrollbar(item) {
        return None;
    }
    if ScrollbarElementId(item) == layer.element_id(c) {
        return None;
    }
    Some(item)
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1802-1819.
pub fn UpdateLayerProperties(
    layer: &LayerRef<MainFamily>,
    state: &PropertyTreeState,
    chunks: &PaintChunkSubset,
    selection: &mut LayerSelection,
    selection_only: bool,
    c: &mut LayerContext<'_, MainFamily>,
    services: &PaintServices,
) {
    LayerPropertiesUpdater::new(layer, state, chunks, selection, selection_only, c, services)
        .Update();
}
