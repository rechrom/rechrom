// Translation status: complete
// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.h:1-28,45-81.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1-39.
// Includes, namespace and static-only declarations map to this Rust module.
//
// The cc-layer half of PaintChunksToCcLayer: UpdateLayerProperties
// (LayerPropertiesUpdater, cc:1249-1819) and ConvertInto's raster
// under-invalidation check (cc:1223-1238). The drawing half
// (ConversionContext, Convert, cc:41-1247) lives in the
// `paint_chunk_conversion` value root, which Paint also runs.
use crate::commit::viz_metadata as metadata;
use crate::cc::layers::layer::{LayerContext};
use super::chunk_to_layer_mapper::ChunkToLayerMapper;
use crate::{
    commit::{geometry::{Point, PointF, Rect, RectF, ToEnclosingRect, Vector2dF}, input_types::ElementId},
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
    runtime::{
        paint::{
            self as paint_values, CpuPaintOp, DisplayItem, PaintArtifact, PaintChunk,
            PaintChunkSubset,
        },
        paint_services::MainPaintServices,
    },
    third_party::blink::renderer::platform::graphics::paint::raster_invalidation_tracking::RasterInvalidationTracking,
};
use compositor_values::layer_selection_bound::SelectionBoundType;
use ::paint::artifact::{
    PaintHitTestData, PaintLayerSelectionData, PaintRect,
    PaintTrackedElementRect,
};
use paint_chunk_conversion::paint_chunks_to_cc_layer::{
    rect, visual_rect, ConvertIntoDisplayItemList, ConvertIntoPaintOpBuffer, DisplayItemsForChunk,
    InfiniteIntRect, IsInCanvasChild, IsScrollbar,
};
// The chunk accessors PaintArtifactCompositor and RasterInvalidator read,
// under their former paths.
pub use paint_chunk_conversion::paint_chunks_to_cc_layer::{properties_unalias, raster_effect_outset};

// The live Paint values the layer updater reads and the cc values it writes.
type TransformNode = paint_values::TransformNode;
type ScrollNode = paint_values::ScrollNode;
type PropertyTreeState = paint_values::PropertyTreeState;
type PaintServices = MainPaintServices;
type PaintOp = CpuPaintOp;
type DisplayItemList = paint_values::ContentDisplayItemList;
type RegionCaptureData = Vec<([u64; 2], PaintRect)>;
type TrackedData = Vec<PaintTrackedElementRect>;

// PaintChunk accessors (paint_chunk.h:39-206).
fn bounds_rect(chunk: &PaintChunk) -> Rect {
    rect(chunk.bounds)
}
fn IsScrollHitTest(chunk: &PaintChunk) -> bool {
    chunk.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kScrollHitTest
}
pub(super) fn IsScrollbarHitTest(chunk: &PaintChunk) -> bool {
    chunk.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kScrollbarHitTest
}
pub(super) fn IsResizerScrollHitTest(chunk: &PaintChunk) -> bool {
    chunk.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kResizerScrollHitTest
}
fn metadata_of(chunk: &PaintChunk) -> &::paint::artifact::PaintChunkCompositorData {
    chunk
        .compositor
        .as_deref()
        .expect("validated native derived data")
}
pub(super) fn hit_test_data(chunk: &PaintChunk) -> Option<&PaintHitTestData> {
    metadata_of(chunk).hit_test_data.as_deref()
}
pub(super) fn region_capture_data(chunk: &PaintChunk) -> Option<&RegionCaptureData> {
    metadata_of(chunk).region_capture_data.as_deref()
}
pub(super) fn tracked_element_rects(chunk: &PaintChunk) -> Option<&TrackedData> {
    metadata_of(chunk).tracked_element_rects.as_deref()
}
pub(super) fn layer_selection_data(chunk: &PaintChunk) -> Option<&PaintLayerSelectionData> {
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

// ScrollbarDisplayItem accessors (scrollbar_display_item.h:32-107).
fn ScrollbarElementId(item: &DisplayItem) -> ElementId {
    ElementId::new(
        item.scrollbar
            .as_ref()
            .expect("ScrollbarDisplayItem retains its compositor identity")
            .element_id
            .GetInternalValue(),
    )
}

// HitTestData accessors (hit_test_data.h:18-52).
pub(super) fn touch_action_rects(data: &PaintHitTestData) -> impl Iterator<Item = (Rect, TouchAction)> + '_ {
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
pub(super) fn wheel_event_rects(data: &PaintHitTestData) -> impl Iterator<Item = Rect> + '_ {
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
pub(super) fn scroll_translation(data: &PaintHitTestData) -> Option<TransformNode> {
    data.scroll_translation
        .as_ref()
        .map(|t| TransformNode::from_arc(t.clone()))
}
fn scrolling_contents_cull_rect(data: &PaintHitTestData) -> Rect {
    rect(data.scrolling_contents_cull_rect)
}

// Value operations on gfx::Rect and gfx::Point (ui/gfx/geometry).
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
    r.set_x(r.x().saturating_add(x));
    r.set_y(r.y().saturating_add(y));
}
fn OutsetRect(r: &mut Rect, n: i32) {
    *r = Rect::FromBounds(
        r.x().saturating_sub(n),
        r.y().saturating_sub(n),
        r.right().saturating_add(n),
        r.bottom().saturating_add(n),
    );
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.h:29-43.
pub struct RasterUnderInvalidationCheckingParams<'a> {
    pub tracking: &'a mut RasterInvalidationTracking,
    pub interest_rect: Rect,
    pub debug_name: String,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1210-1238.
// The DisplayItemList conversion runs in `paint_chunk_conversion`; the
// under-invalidation check over the same conversion into a fresh
// PaintOpBuffer is this layer side's.
pub fn ConvertInto(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    offset: Vector2dF,
    checking: Option<RasterUnderInvalidationCheckingParams<'_>>,
    list: &mut DisplayItemList,
    services: &PaintServices,
) {
    let conversion = services.ConversionServices();
    ConvertIntoDisplayItemList(chunks, state, offset, list, &conversion);
    if let Some(params) = checking {
        // PaintRecorder::beginRecording / DrawPicture /
        // finishRecordingAsPicture over a fresh op buffer.
        let mut recorder = services.CreatePaintOpBuffer();
        let mut buffer = services.CreatePaintOpBuffer();
        ConvertIntoPaintOpBuffer(chunks, state, offset, None, &mut buffer, &conversion);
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
// PaintChunksToCcLayer::Convert over the main paint services.
pub fn Convert(
    chunks: &PaintChunkSubset,
    state: &PropertyTreeState,
    cull: Option<&Rect>,
    services: &PaintServices,
) -> paint_values::CpuPaintRecord {
    paint_chunk_conversion::paint_chunks_to_cc_layer::Convert(
        chunks,
        state,
        cull,
        &services.ConversionServices(),
    )
}// PaintedSelectionBound (painted_selection_bound.h:18-25) in the layer's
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
    chunk_to_layer_mapper_: ChunkToLayerMapper<'a>,
    layer_: &'a LayerRef,
    chunks_: &'a PaintChunkSubset,
    layer_selection_: &'a mut LayerSelection,
    selection_only_: bool,
    layer_scroll_translation_: TransformNode,
    touch_action_region_: TouchActionRegion,
    last_disable_cursor_control_: TouchAction,
    last_disable_cursor_control_scroll_: Option<ScrollNode>,
    wheel_event_region_: Region,
    #[cfg(target_os = "android")]
    xr_hit_test_order_: Vec<ElementId>,
    main_thread_scroll_hit_test_region_: Region,
    capture_bounds_: metadata::RegionCaptureBounds,
    tracked_element_rects_: metadata::TrackedElementRects,
    top_non_composited_scrolls_: Vec<NonCompositedScroll>,
    c: &'a mut LayerContext<'c>,
    services: &'a PaintServices,
}
impl<'a, 'c> LayerPropertiesUpdater<'a, 'c> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_chunks_to_cc_layer.cc:1271-1282.
    fn new(
        layer: &'a LayerRef,
        state: &PropertyTreeState,
        chunks: &'a PaintChunkSubset,
        selection: &'a mut LayerSelection,
        selection_only: bool,
        c: &'a mut LayerContext<'c>,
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
                && node.ContainerRect().width() < node.ContentsRect().width()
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
                    || scrolling_contents_cull_rect(data)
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
            sample = Rect::FromXYWH(bound.edge_end.x(), bound.edge_end.y(), 0, 0);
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
    layer: &LayerRef,
    c: &LayerContext<'_>,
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
    layer: &LayerRef,
    state: &PropertyTreeState,
    chunks: &PaintChunkSubset,
    selection: &mut LayerSelection,
    selection_only: bool,
    c: &mut LayerContext<'_>,
    services: &PaintServices,
) {
    LayerPropertiesUpdater::new(layer, state, chunks, selection, selection_only, c, services)
        .Update();
}
