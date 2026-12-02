#![allow(non_snake_case)]

//! DisplayItemClient facts and chunk-boundary policy.
//!
//! Source: platform/graphics/paint/display_item_client.h. Blink's
//! DisplayItemClient is the painted object (a LayoutObject or one of its
//! auxiliary clients); PaintController and DrawingRecorder read its id,
//! cache validity, debug name and raster-effect outset. The painted object
//! lives in core/paint (`paint_painter_base::paint_object::PaintObject`),
//! so the platform side names it only through [`DisplayItemClient`].

use std::sync::Arc;

use crate::display_item_id::DisplayItemIdType;
use foundation::graphics_types::graphics::paint::display_item_client_types::RasterEffectOutset;
use paint_input_types::layout_input::Offset;

/// The cache-validity facts PaintController reads from a live
/// DisplayItemClient (display_item_client.h IsCacheable / IsValid /
/// IsJustCreated / GetPaintInvalidationReason).
#[derive(Clone, Copy, Debug)]
pub struct DisplayItemClientInfo {
    pub invalidation_reason: Option<foundation::PaintInvalidationReason>,
    pub is_cacheable: bool,
    pub is_just_created: bool,
}

/// The painted object a DrawingRecorder, a cached-drawing lookup or a
/// fallback-id drawing records for (display_item_client.h). Implemented by
/// the core/paint painted object over its resident fragment sidecar; every
/// method reads that live owner, nothing is copied.
pub trait DisplayItemClient: Copy {
    /// DisplayItemClient::Id().
    fn ClientId(self) -> u64;
    /// The active ScopedDisplayItemFragment (DisplayItem::Id::fragment).
    fn DisplayItemFragment(self) -> u32;
    /// The client's cache validity (IsCacheable / GetPaintInvalidationReason).
    fn ClientInfo(self) -> DisplayItemClientInfo;
    /// DisplayItemClient::OwnerNodeId().
    fn OwnerNodeId(self) -> i32;
    /// DisplayItemClient::DebugName(), built only when debug info is on.
    fn DebugName(self) -> Arc<str>;
    /// DisplayItemClient::VisualRectOutsetForRasterEffects().
    fn VisualRectOutsetForRasterEffects(self) -> RasterEffectOutset;
    /// Whether the client's visual rect comes from its own ink or visual
    /// overflow (DrawingRecorder keeps such a rect as accurate).
    fn HasSelfVisualOverflow(self) -> bool;
    /// Flat-to-property-space delta of the client's paint offset (the flat
    /// replay stream records in flat coordinates; visual rects are enclosed
    /// in property space).
    fn PaintSnapOffset(self) -> Offset;
    /// Address of the client's resident fragment sidecar: consecutive items
    /// of one client share it, so its occurrence identity is read once per
    /// run of items.
    fn FragmentInstanceKey(self) -> usize;
    /// The occurrence identity stamped on each recorded op.
    fn FragmentInstanceId(self) -> u64;
}

pub fn ForcesNewChunk(item_type: DisplayItemIdType) -> bool {
    (DisplayItemIdType::kForeignLayerFirst.0..=DisplayItemIdType::kForeignLayerLast.0)
        .contains(&item_type.0)
        || item_type == DisplayItemIdType::kScrollbarHorizontal
        || item_type == DisplayItemIdType::kScrollbarVertical
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintChunkMetrics {
    pub chunks: usize,
    pub display_items: usize,
    pub max_items_per_chunk: usize,
}

pub fn MeasureChunks(ranges: impl IntoIterator<Item = (u32, u32)>) -> PaintChunkMetrics {
    let mut metrics = PaintChunkMetrics::default();
    for (begin, end) in ranges {
        metrics.chunks += 1;
        let size = end.saturating_sub(begin) as usize;
        metrics.display_items += size;
        metrics.max_items_per_chunk = metrics.max_items_per_chunk.max(size);
    }
    metrics
}
