//! Direct native chunk/item projections. Missing producer capabilities are
//! rejected by PaintInput; no empty metadata or fabricated Layer reaches PAC.
//!
//! PaintChunk, DisplayItem and PaintArtifact are Paint's own types, so the
//! reads PendingLayer and PaintArtifactCompositor make of them (Blink's direct
//! member accesses) are free functions over the borrowed value.
use super::*;
use crate::{
    adapter::{
        geometry::{Rect, RectF, Vector2dF},
        layer_tree_impl::Color4f,
    },
    commit::skia_region::SkRegion,
    runtime::types::PaintSkiaBackend,
};
fn rect(r: paint_artifact::PaintRect) -> RectF {
    RectF::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}
fn metadata(chunk: &PaintChunk) -> &paint::artifact::PaintChunkCompositorData {
    chunk
        .compositor
        .as_deref()
        .expect("PaintInput validates native chunk derived data")
}

/// Concrete resident cc layer owner carried through Paint's type-erased
/// `scoped_refptr` boundary. Bounds are captured from the same layer at record
/// time, exactly when Blink's ForeignLayerDisplayItem constructor reads them.
#[derive(Clone)]
pub struct CpuForeignLayer {
    layer: crate::cc::layers::layer::LayerRef,
    bounds: Arc<std::sync::RwLock<paint::artifact::ForeignLayerSize>>,
}

impl CpuForeignLayer {
    pub fn new(
        layer: crate::cc::layers::layer::LayerRef,
        c: &crate::adapter::main_layer::LayerContext<'_>,
    ) -> Self {
        let bounds = *layer.bounds(c);
        Self {
            layer,
            bounds: Arc::new(std::sync::RwLock::new(
                paint::artifact::ForeignLayerSize {
                    width: bounds.width() as f64,
                    height: bounds.height() as f64,
                },
            )),
        }
    }

    pub fn Layer(&self) -> &crate::cc::layers::layer::LayerRef {
        &self.layer
    }
}

impl paint::artifact::ForeignLayer for CpuForeignLayer {
    fn LayerId(&self) -> i32 {
        self.layer.id()
    }

    fn Bounds(&self) -> paint::artifact::ForeignLayerSize {
        *self
            .bounds
            .read()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn SetBounds(&self, bounds: paint::artifact::ForeignLayerSize) {
        *self
            .bounds
            .write()
            .unwrap_or_else(|error| error.into_inner()) = bounds;
    }

    fn EqualsLayer(&self, other: &dyn paint::artifact::ForeignLayer) -> bool {
        other
            .AsAny()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.layer == other.layer)
    }

    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
}
pub trait CpuLoggingCanvasValue<R: PaintSkiaBackend>: CpuPaintCanvas<R> {
    fn IntoLog(self: Box<Self>) -> serde_json::Value;
}
pub struct CpuLoggingCanvas<R: PaintSkiaBackend>(pub Box<dyn CpuLoggingCanvasValue<R>>);
impl<R: PaintSkiaBackend> crate::adapter::display_item_list::DisplayCanvas for CpuLoggingCanvas<R> {
    fn LocalClipBounds(&self) -> Option<Rect> {
        self.0.LocalClipBounds()
    }
}
impl<R: PaintSkiaBackend> CpuPaintCanvas<R> for CpuLoggingCanvas<R> {
    fn Playback(
        &mut self,
        b: &CpuPaintOpBuffer<R>,
        p: &mut RasterPlaybackParams<'_, R>,
        local: bool,
        offsets: Option<&[usize]>,
    ) {
        self.0.Playback(b, p, local, offsets)
    }
}
#[derive(Clone)]
pub struct CpuCanvasChildPaintRecord<R: PaintSkiaBackend> {
    pub state: Arc<paint_property_tree::PaintCanvasChildState>,
    pub record: CpuPaintRecord<R>,
}
impl crate::adapter::content_layer_client_impl::CanvasChildPaintState
    for Arc<paint_property_tree::PaintCanvasChildState>
{
    fn reference_box_offset(&self) -> Vector2dF {
        Vector2dF::new(
            self.paint_state.reference_box_offset.x as f32,
            self.paint_state.reference_box_offset.y as f32,
        )
    }
}

/// PaintChunk::background_color (paint_chunk.h BackgroundColor).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PendingChunkBackgroundColor {
    pub color: Color4f,
    pub area: f32,
    pub is_solid_color: bool,
}

// Source: paint_chunk.h:150-215 (PaintChunk members read by PendingLayer and
// PaintArtifactCompositor).
pub fn ChunkHasHitTestData(chunk: &PaintChunk) -> bool {
    metadata(chunk).hit_test_data.is_some()
}
pub fn ChunkPropertiesUnalias(chunk: &PaintChunk) -> PropertyTreeState<SkRegion> {
    PropertyTreeState::from_source(&chunk.properties)
}
pub fn ChunkClientId(chunk: &PaintChunk) -> usize {
    chunk.id.client_id as usize
}
pub fn ChunkBounds(chunk: &PaintChunk) -> RectF {
    rect(chunk.bounds)
}
pub fn ChunkRectKnownToBeOpaque(chunk: &PaintChunk) -> RectF {
    rect(chunk.rect_known_to_be_opaque)
}
pub fn ChunkBackgroundColor(chunk: &PaintChunk) -> PendingChunkBackgroundColor {
    let m = metadata(chunk);
    PendingChunkBackgroundColor {
        color: Color4f {
            red: m.background_color.red,
            green: m.background_color.green,
            blue: m.background_color.blue,
            alpha: m.background_color.alpha,
        },
        area: m.background_area,
        is_solid_color: m.background_is_solid_color,
    }
}
pub fn ChunkHitTestOpaqueness(
    chunk: &PaintChunk,
) -> crate::cc::input::hit_test_opaqueness::HitTestOpaqueness {
    use crate::cc::input::hit_test_opaqueness::HitTestOpaqueness as O;
    use paint::artifact::PaintHitTestOpaqueness::*;
    match metadata(chunk).hit_test_opaqueness {
        Transparent => O::kTransparent,
        Mixed => O::kMixed,
        Opaque => O::kOpaque,
    }
}
pub fn ChunkHasText(chunk: &PaintChunk) -> bool {
    metadata(chunk).has_text
}
pub fn ChunkTextKnownToBeOnOpaqueBackground(chunk: &PaintChunk) -> bool {
    metadata(chunk).text_known_to_be_on_opaque_background
}
pub fn ChunkNonCompositedScrollTranslation(chunk: &PaintChunk) -> Option<TransformNode<SkRegion>> {
    metadata(chunk)
        .hit_test_data
        .as_ref()
        .and_then(|d| d.scroll_translation.as_ref())
        .map(|n| TransformNode::from_arc(n.clone()))
}
pub fn ChunkFirstDisplayItemIsForeignLayerVideo(chunk: &PaintChunk, a: &PaintArtifact) -> bool {
    a.display_items.get(&::paint::artifact::artifact_access())[chunk.begin_index as usize].id.r#type
        == paint_artifact::display_item_id::DisplayItemIdType::kForeignLayerVideo
}
pub fn ChunkFirstDisplayItem<'a>(
    chunk: &PaintChunk,
    access: &'a ::paint::artifact::ArtifactAccess,
    a: &'a PaintArtifact,
) -> &'a DisplayItem {
    &a.display_items.get(access)[chunk.begin_index as usize]
}
pub fn ChunkSameRawTransform(chunk: &PaintChunk, other: &PaintChunk) -> bool {
    Arc::ptr_eq(&chunk.properties.transform, &other.properties.transform)
}
pub fn ChunkUnaliasedTransform(chunk: &PaintChunk) -> TransformNode<SkRegion> {
    TransformNode::from_arc(Arc::clone(&chunk.properties.transform))
}
pub fn ChunkUnaliasedClip(chunk: &PaintChunk) -> ClipNode<SkRegion> {
    ClipNode::from_arc(Arc::clone(&chunk.properties.clip))
}
pub fn ChunkUnaliasedEffect(chunk: &PaintChunk) -> EffectNode<SkRegion> {
    EffectNode::from_arc(Arc::clone(&chunk.properties.effect))
}
// The native producer's integer-cell opacity proof is retained before
// converting its scalar ABI to gfx's integer value representation.
pub fn ChunkOpaqueRect(chunk: &PaintChunk) -> Rect {
    let rect = chunk.rect_known_to_be_opaque.enclosed();
    Rect::new(
        rect.x as i32,
        rect.y as i32,
        rect.width as i32,
        rect.height as i32,
    )
}
pub fn ChunkSameRawProperties(chunk: &PaintChunk, other: &PaintChunk) -> bool {
    chunk.properties.same_nodes(&other.properties)
}
pub fn ChunkIdToString(chunk: &PaintChunk) -> String {
    format!("{:?}", chunk.id)
}

// Source: paint_artifact.h (PaintChunks(), ClientDebugName, ClientOwnerNodeId,
// DisplayItemsInChunk).
pub fn ArtifactPaintChunk<'a>(
    artifact: &'a PaintArtifact,
    access: &'a ::paint::artifact::ArtifactAccess,
    index: usize,
) -> Option<&'a PaintChunk> {
    artifact.chunks.get(access).get(index)
}
pub fn ArtifactPaintChunkCount(artifact: &PaintArtifact) -> usize {
    artifact.chunks.get(&::paint::artifact::artifact_access()).len()
}
pub fn ArtifactClientDebugName(artifact: &PaintArtifact, client: usize) -> String {
    artifact.ClientDebugName(client).to_string()
}
pub fn ArtifactClientOwnerNodeId(artifact: &PaintArtifact, client: usize) -> crate::runtime::types::NodeId {
    crate::runtime::types::NodeId(artifact.ClientOwnerNodeId(client))
}
pub fn DisplayItemsForChunk<'a>(
    access: &'a ::paint::artifact::ArtifactAccess,
    artifact: &'a PaintArtifact,
    chunk: &PaintChunk,
) -> &'a [DisplayItem] {
    &artifact.display_items.get(access)[chunk.begin_index as usize..chunk.end_index as usize]
}

// Source: foreign_layer_display_item.h and scrollbar_display_item.h members
// PendingLayer reads (pending_layer.cc:627-739).
pub fn ForeignLayerVisualRect(item: &DisplayItem) -> RectF {
    rect(item.visual_rect)
}
pub fn DisplayItemForeignLayer(item: &DisplayItem) -> crate::cc::layers::layer::LayerRef {
    item.GetForeignLayer()
        .AsAny()
        .downcast_ref::<CpuForeignLayer>()
        .expect("ForeignLayerDisplayItem owner must match the active compositor backend")
        .Layer()
        .clone()
}
pub fn ForeignVideoPresentationStyle(item: &DisplayItem) -> Option<(FilterQuality, DynamicRangeLimit)> {
    let style = item.VideoPresentationStyle()?;
    Some((
        if style.nearest_neighbor {
            FilterQuality::kNone
        } else {
            FilterQuality::kLow
        },
        DynamicRangeLimit {
            standard_mix: style.dynamic_range_limit.standard_mix,
            constrained_high_mix: style.dynamic_range_limit.constrained_high_mix,
        },
    ))
}
pub fn DisplayItemIsScrollbar(item: &DisplayItem) -> bool {
    matches!(item.kind, RecordedDisplayItemKind::Scrollbar) && item.scrollbar.is_some()
}
// Source: scrollbar_display_item.cc CreateOrReuseLayer.
pub fn CreateOrReuseScrollbarLayer(
    item: &DisplayItem,
    old: Option<crate::cc::layers::layer::LayerRef>,
    offset: Vector2dF,
    c: &mut crate::adapter::main_layer::LayerContext<'_>,
) -> crate::cc::layers::layer::LayerRef {
    use crate::{
        adapter::{geometry::Size, input_types::ElementId},
        cc::layers::scrollbar_layer_base::ScrollbarLayerBase,
    };
    let data = item
        .scrollbar
        .as_ref()
        .expect("ScrollbarDisplayItem retains its cc scrollbar inputs");
    let scrollbar = super::Scrollbar::from_paint(data);
    let needs_display = item.NeedsUpdateDisplay();
    let layer = ScrollbarLayerBase::CreateOrReuse(
        Arc::new(scrollbar),
        old.as_ref().map(|layer| layer.borrow()),
        c,
    )
    .expect("solid-color scrollbar constructor is registered");
    layer.SetIsDrawable(true, c);
    layer.SetContentsOpaque(item.IsOpaque(), c);
    let opaqueness = match data.hit_test_opaqueness {
        paint::artifact::PaintHitTestOpaqueness::Transparent => {
            crate::cc::input::hit_test_opaqueness::HitTestOpaqueness::kTransparent
        }
        paint::artifact::PaintHitTestOpaqueness::Mixed => {
            crate::cc::input::hit_test_opaqueness::HitTestOpaqueness::kMixed
        }
        paint::artifact::PaintHitTestOpaqueness::Opaque => {
            crate::cc::input::hit_test_opaqueness::HitTestOpaqueness::kOpaque
        }
    };
    layer.SetHitTestOpaqueness(opaqueness, c);
    layer.SetElementId(ElementId::new(item.ElementId().GetInternalValue()), c);
    let scroll_element_id = item
        .scroll_translation
        .as_ref()
        .map(|node| TransformNode::<SkRegion>::from_arc(node.clone()).ScrollCompositorElementId())
        .unwrap_or_default();
    layer.borrow().WithSource(c, |object, c| {
        object
            .AsScrollbarLayer()
            .expect("solid scrollbar resident subtype")
            .scrollbar_base()
            .SetScrollElementId(scroll_element_id, c);
    });
    layer.SetOffsetToTransformParent(
        Vector2dF::new(item.visual_rect.x as f32, item.visual_rect.y as f32) + offset,
        c,
    );
    layer.SetBounds(
        Size::new(
            item.visual_rect.width.round() as i32,
            item.visual_rect.height.round() as i32,
        ),
        c,
    );
    if needs_display {
        layer.SetNeedsDisplay(c);
    }
    layer
}
