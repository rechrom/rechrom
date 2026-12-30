//! Fixtures of the crate's unit tests, over the real Paint values: hand-built
//! property nodes and a PaintArtifact builder. They stand in for Blink's
//! platform/testing/paint_property_test_helpers.h and
//! platform/testing/test_paint_artifact.{h,cc} (Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15), and for the raster-tracking
//! service the embedder injects beside the GeometryMapper context.
#![allow(dead_code)]

use crate::{
    commit::{geometry::Rect, skia_region::SkRegion},
    runtime::paint::{
        GeometryMapperContext, CpuPaintRecord, RasterInvalidationTrackingServices, TrackingBitmap,
    },
};
use foundation::{
    CompositingReason, CompositingReasons, CompositorElementIdFromUniqueObjectId,
    CompositorElementIdNamespace, NewUniqueObjectId, PaintColor,
};
use paint_artifact::{
    display_item_id::{DisplayItemId, DisplayItemIdType},
    paint_property_tree::{
        ClipPaintPropertyNode, EffectPaintPropertyNode, PaintPropertyNodeLifecycle,
        PropertyTreeState, TransformCompositorState, TransformPaintPropertyNode,
    },
    property_cell::with_access,
    DisplayItem as PaintOp, DisplayItemType, ForeignLayer, ForeignLayerDisplayItemData,
    PaintChunk, PaintChunkBackgroundColorInfo, PaintChunkCompositorData, PaintRect,
    RasterEffectOutset, RecordedDisplayItem, RecordedDisplayItemKind,
};
use paint_input_types::{
    layout_input::Offset,
    paint_input::{PaintCornerRadii, PaintCornerRadius},
};
use std::sync::Arc;
/// cc::PaintRecord over the Skia backend.
type PaintRecord = CpuPaintRecord;

/// The raster-tracking service with under-invalidation checking and tracing
/// disabled (RuntimeEnabledFeatures off, as in Blink's unit tests).
pub struct NoRasterTracking;

impl RasterInvalidationTrackingServices for NoRasterTracking {
    fn PaintUnderInvalidationCheckingEnabled(&self) -> bool {
        false
    }
    fn IsTracingRasterInvalidations(&self) -> bool {
        false
    }
    fn Rasterize(&self, _: &PaintRecord, _: Rect) -> Option<TrackingBitmap> {
        unreachable!("under-invalidation checking is disabled")
    }
    fn BuildUnderInvalidationRecord(
        &self,
        _: PaintRecord,
        _: TrackingBitmap,
        _: Rect,
    ) -> PaintRecord {
        unreachable!("under-invalidation checking is disabled")
    }
    fn LogUnderInvalidation(&self, _: &str, _: i32, _: i32, _: u32, _: u32) {}
    fn LogMoreUnderInvalidations(&self) {}
}

/// The GeometryMapper context a RasterInvalidator maps chunks through.
pub fn geometry_mapper() -> Arc<GeometryMapperContext> {
    Arc::new(GeometryMapperContext::new(false))
}

/// The raster-tracking service a RasterInvalidator hands to its tracking.
pub fn raster_tracking() -> Arc<dyn RasterInvalidationTrackingServices> {
    Arc::new(NoRasterTracking)
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> PaintRect {
    PaintRect {
        x,
        y,
        width,
        height,
    }
}

pub fn color(red: f32, green: f32, blue: f32) -> PaintColor {
    PaintColor {
        red,
        green,
        blue,
        alpha: 1.0,
    }
}

/// PropertyTreeState::Root() (t0(), c0(), e0() of the Blink tests).
pub fn root() -> PropertyTreeState {
    PropertyTreeState::Root()
}

fn reasons(reasons: &[CompositingReason]) -> CompositingReasons {
    CompositingReasons::FromReasons(reasons)
}

/// paint_property_test_helpers.h:274-282 CreateTransform with a 2D
/// translation matrix (Rechrom folds the transform origin into the matrix).
pub fn create_translation(
    parent: &Arc<TransformPaintPropertyNode>,
    x: f64,
    y: f64,
    compositing_reasons: &[CompositingReason],
) -> Arc<TransformPaintPropertyNode> {
    let mut node = root().transform.as_ref().clone();
    node.lifecycle = PaintPropertyNodeLifecycle::default();
    {
        let state = node.state_mut();
        state.parent = Some(parent.clone());
        state.matrix = paint_artifact::geometry_mapper::TranslationTransform(x, y);
        state.scroll = None;
        state.compositor = TransformCompositorState::default();
        state.direct_compositing_reasons = reasons(compositing_reasons);
    }
    Arc::new(node)
}

/// paint_property_test_helpers.h:205-220 CreateClip (FloatRoundedRect with uniform
/// corner radius `radius`; zero is a rectangular clip).
pub fn create_clip(
    parent: &Arc<ClipPaintPropertyNode>,
    local_transform_space: &Arc<TransformPaintPropertyNode>,
    clip_rect: PaintRect,
    radius: f64,
) -> Arc<ClipPaintPropertyNode> {
    let mut node = root().clip.as_ref().clone();
    node.lifecycle = PaintPropertyNodeLifecycle::default();
    {
        let state = node.state_mut();
        state.parent = Some(parent.clone());
        state.local_transform_space = local_transform_space.clone();
        state.rect = Some(clip_rect);
        let corner = PaintCornerRadius {
            x: radius,
            y: radius,
        };
        state.radii = PaintCornerRadii {
            top_left: corner,
            top_right: corner,
            bottom_right: corner,
            bottom_left: corner,
        };
    }
    Arc::new(node.with_layout_clips())
}

/// paint_property_test_helpers.h:70-93 CreateOpacityEffect: the parent's
/// local transform space and output clip, a kPrimary compositor element id.
pub fn create_opacity_effect(
    parent: &Arc<EffectPaintPropertyNode>,
    opacity: f32,
    compositing_reasons: &[CompositingReason],
) -> Arc<EffectPaintPropertyNode> {
    let root = root();
    let (local_transform_space, output_clip) = with_access(|access| {
        let state = parent.state(access);
        (
            state.local_transform_space.clone(),
            state.output_clip.clone().unwrap_or_else(|| root.clip.clone()),
        )
    });
    let mut node = root.effect.as_ref().clone();
    node.lifecycle = PaintPropertyNodeLifecycle::default();
    {
        let state = node.state_mut();
        state.parent = Some(parent.clone());
        state.local_transform_space = local_transform_space;
        state.output_clip = Some(output_clip);
        state.opacity = opacity;
        state.direct_compositing_reasons = reasons(compositing_reasons);
        state.compositor.compositor_element_id = CompositorElementIdFromUniqueObjectId(
            NewUniqueObjectId(),
            CompositorElementIdNamespace::kPrimary,
        );
    }
    Arc::new(node)
}

/// paint_property_test_helpers.h:309-337,370-386
/// CreateScrollTranslationState: an overflow clip of `container`, a scroll
/// node under the parent's nearest scroll node and its scroll translation.
pub fn create_scroll_translation_state(
    parent: &PropertyTreeState,
    offset_x: f64,
    offset_y: f64,
    container: PaintRect,
    contents_width: f64,
    contents_height: f64,
    compositing_reasons: &[CompositingReason],
) -> PropertyTreeState {
    let clip = create_clip(&parent.clip, &parent.transform, container, 0.0);
    let parent_scroll = with_access(|access| {
        let mut transform = parent.transform.clone();
        loop {
            let state = transform.state(access);
            if let Some(scroll) = &state.scroll {
                break scroll.clone();
            }
            transform = state.parent.clone().expect("root transform has the root scroll");
        }
    });
    let mut scroll = parent_scroll.as_ref().clone();
    scroll.lifecycle = PaintPropertyNodeLifecycle::default();
    {
        let state = scroll.state_mut();
        state.parent = Some(parent_scroll.clone());
        state.overflow_clip = Some(clip.clone());
        state.container_rect = container;
        state.contents_rect = rect(container.x, container.y, contents_width, contents_height);
        state.minimum_scroll_offset = Offset::default();
        state.maximum_scroll_offset = Offset {
            x: (contents_width - container.width).max(0.0),
            y: (contents_height - container.height).max(0.0),
        };
        state.user_scrollable_horizontal = true;
        state.user_scrollable_vertical = true;
        state.compositor.compositor_element_id = CompositorElementIdFromUniqueObjectId(
            NewUniqueObjectId(),
            CompositorElementIdNamespace::kScroll,
        );
        state.compositor.main_thread_repaint_reasons = 0;
        state.compositor.snap_container_data_absent = true;
        state.compositor.snap_container_data = None;
        let infinite = foundation::infinite_int_rect::InfiniteIntRect();
        state.compositor.scrolling_contents_cull_rect = rect(
            infinite.x() as f64,
            infinite.y() as f64,
            infinite.width() as f64,
            infinite.height() as f64,
        );
    }
    let mut translation = root().transform.as_ref().clone();
    translation.lifecycle = PaintPropertyNodeLifecycle::default();
    {
        let state = translation.state_mut();
        state.parent = Some(parent.transform.clone());
        state.matrix = paint_artifact::geometry_mapper::TranslationTransform(offset_x, offset_y);
        state.scroll = Some(Arc::new(scroll));
        state.compositor = TransformCompositorState::default();
        state.direct_compositing_reasons = reasons(compositing_reasons);
    }
    PropertyTreeState {
        transform: Arc::new(translation),
        clip,
        effect: parent.effect.clone(),
    }
}

/// A drawing display item of `client` (DrawingDisplayItem) whose record is
/// `record_begin..record_end` of the artifact's ops.
pub fn drawing_item(
    client: u64,
    r#type: DisplayItemIdType,
    visual_rect: PaintRect,
) -> RecordedDisplayItem {
    RecordedDisplayItem {
        is_cacheable: true,
        is_tombstone: false,
        paint_invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
        scrollbar: None,
        foreign_layer: None,
        kind: RecordedDisplayItemKind::Drawing,
        id: DisplayItemId {
            client_id: client,
            r#type,
            fragment: 0,
        },
        visual_rect,
        visual_rect_is_accurate: true,
        draws_content: true,
        raster_effect_outset: RasterEffectOutset::kNone,
        record_rect_known_to_be_opaque: PaintRect::default(),
        record_background: PaintChunkBackgroundColorInfo::default(),
        record_has_text: false,
        record_begin: 0,
        record_end: 0,
        record_source: None,
        scroll_translation: None,
    }
}

/// test_paint_artifact.{h,cc} TestPaintArtifact: chunks of rect drawings,
/// built into a PaintArtifact (a `PaintRecording`) with its chunk
/// compositor metadata, as PaintController commits one.
pub struct TestPaintArtifact {
    ops: Vec<PaintOp>,
    items: Vec<RecordedDisplayItem>,
    chunks: Vec<PaintChunk>,
    next_client: u64,
}

impl TestPaintArtifact {
    pub fn new() -> Self {
        Self {
            ops: Vec::new(),
            items: Vec::new(),
            chunks: Vec::new(),
            next_client: 1,
        }
    }

    fn new_client(&mut self) -> u64 {
        let client = self.next_client;
        self.next_client += 1;
        client
    }

    /// TestPaintArtifact::Chunk(): a new chunk of a new client in `state`.
    pub fn chunk(&mut self, state: &PropertyTreeState) -> &mut Self {
        let client = self.new_client();
        self.chunk_with_id(client, DisplayItemIdType::kLayerChunk, state)
    }

    pub fn chunk_with_id(
        &mut self,
        client: u64,
        r#type: DisplayItemIdType,
        state: &PropertyTreeState,
    ) -> &mut Self {
        let begin = self.items.len() as u32;
        self.chunks.push(PaintChunk {
            compositor: Some(Box::new(PaintChunkCompositorData::new())),
            id: DisplayItemId {
                client_id: client,
                r#type,
                fragment: 0,
            },
            is_cacheable: true,
            begin_index: begin,
            end_index: begin,
            properties: state.clone(),
            ..PaintChunk::default()
        });
        self
    }

    /// TestPaintArtifact::RectDrawing: one DrawingDisplayItem of a new client
    /// whose record fills `r` with `color`.
    pub fn rect_drawing(&mut self, r: PaintRect, color: PaintColor) -> &mut Self {
        let client = self.new_client();
        let record_begin = self.ops.len();
        self.ops.push(PaintOp {
            r#type: DisplayItemType::kDrawRect,
            rect: r,
            color,
            ..PaintOp::default()
        });
        let mut item = drawing_item(client, DisplayItemIdType::kDrawingFirst, r);
        item.record_begin = record_begin;
        item.record_end = record_begin + 1;
        self.items.push(item);
        let chunk = self.chunks.last_mut().expect("Chunk() before RectDrawing()");
        chunk.end_index += 1;
        chunk.bounds.union(r);
        chunk.drawable_bounds.union(r);
        self
    }

    /// TestPaintArtifact::IsSolidColor: the current chunk's single drawing is
    /// a solid color filling its bounds (PaintChunker's background analysis).
    pub fn is_solid_color(&mut self) -> &mut Self {
        let color = self.ops.last().expect("a drawing").color;
        let chunk = self.chunks.last_mut().expect("Chunk() before IsSolidColor()");
        let area = (chunk.bounds.width * chunk.bounds.height) as f32;
        let metadata = chunk.compositor.as_deref_mut().expect("chunk metadata");
        metadata.background_color = color;
        metadata.background_area = area;
        metadata.background_is_solid_color = true;
        self
    }

    /// TestPaintArtifact::EffectivelyInvisible.
    pub fn effectively_invisible(&mut self) -> &mut Self {
        self.chunks
            .last_mut()
            .expect("Chunk() before EffectivelyInvisible()")
            .effectively_invisible = true;
        self
    }

    /// TestPaintArtifact::ForeignLayerChunk: a chunk holding one
    /// ForeignLayerDisplayItem at `origin` with the layer's bounds.
    pub fn foreign_layer_chunk(
        &mut self,
        layer: Arc<dyn ForeignLayer>,
        origin_x: f64,
        origin_y: f64,
    ) -> &mut Self {
        let client = self.new_client();
        let bounds = layer.Bounds();
        let r = rect(origin_x, origin_y, bounds.width, bounds.height);
        self.chunk_with_id(client, DisplayItemIdType::kForeignLayerFirst, &root());
        let record = self.ops.len();
        let mut item = drawing_item(client, DisplayItemIdType::kForeignLayerFirst, r);
        item.kind = RecordedDisplayItemKind::ForeignLayer;
        item.foreign_layer = Some(ForeignLayerDisplayItemData::new(layer));
        item.record_begin = record;
        item.record_end = record;
        self.items.push(item);
        let chunk = self.chunks.last_mut().expect("foreign layer chunk");
        chunk.end_index += 1;
        chunk.bounds = r;
        chunk.drawable_bounds = r;
        self
    }

    /// TestPaintArtifact::ScrollHitTestChunk: a display-item-less chunk in
    /// the scroller's border-box state carrying the scroll translation and
    /// the container rect (paint_chunker.cc:300-339).
    pub fn scroll_hit_test_chunk(
        &mut self,
        border_box_state: &PropertyTreeState,
        scroll_translation: &Arc<TransformPaintPropertyNode>,
        container: PaintRect,
    ) -> &mut Self {
        let client = self.new_client();
        self.chunk_with_id(client, DisplayItemIdType::kScrollHitTest, border_box_state);
        let chunk = self.chunks.last_mut().expect("scroll hit test chunk");
        chunk.bounds = container;
        let data = chunk.EnsureHitTestData();
        data.scroll_translation = Some(scroll_translation.clone());
        data.scroll_hit_test_rect = container;
        self
    }

    /// TestPaintArtifact::Build.
    pub fn build(&mut self) -> Arc<paint::artifact::PaintArtifact> {
        let mut artifact = paint::artifact::PaintArtifact::default();
        artifact.items = Arc::new(std::mem::take(&mut self.ops).into());
        let items = std::mem::take(&mut self.items);
        artifact.image_content_revisions = Arc::new(vec![Vec::new(); items.len()]);
        artifact.display_items = items.into();
        artifact.chunks = std::mem::take(&mut self.chunks).into();
        Arc::new(artifact)
    }
}
