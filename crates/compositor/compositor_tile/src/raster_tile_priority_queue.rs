// Translation status: complete
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/tiles/raster_tile_priority_queue.h:1-19,42-44;
//         cc/tiles/raster_tile_priority_queue.cc:1-16,42.
// Rust modules replace includes, forward declarations and namespaces.
use super::prioritized_tile::PrioritizedTile;
use super::{
    picture_layer_tiling_set::PictureLayerTilingSet,
};
use crate::picture_layer_tiling_types::{PictureLayerTilingQueries};
use crate::tile_types::{PictureLayerTilingId, TileId};
use crate::TreePriority;

// Source: cc/tiles/raster_tile_priority_queue.h:21.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Type {
    ALL = 0,
    REQUIRED_FOR_ACTIVATION = 1,
    REQUIRED_FOR_DRAW = 2,
}

// Source: cc/tiles/raster_tile_priority_queue.h:29-39.
// Dynamic Box drop is the virtual destructor. Top borrows the resident entry.
// Pop receives only a call-scoped resolver for the source non-owning pointers.
pub trait RasterTilePriorityQueue {
    fn IsEmpty(&self) -> bool;
    fn Top(&self) -> &PrioritizedTile;
    fn Pop(&mut self, context: &dyn RasterQueueContext);
}

// Source non-owning Set identity. Set/Tiling themselves are canonical owners.
pub use super::picture_layer_tiling::PriorityRectType;
pub use crate::PictureLayerTilingSetId;
pub trait RasterQueueContext: PictureLayerTilingQueries {
    fn TilingSetById(&self, id: PictureLayerTilingSetId) -> &PictureLayerTilingSet;
    fn IsCCSlimmingEnabled(&self) -> bool;
}
pub fn MakePrioritizedTile(
    context: &dyn RasterQueueContext,
    tiling: PictureLayerTilingId,
    tile: TileId,
    phase: Option<PriorityRectType>,
    occluded: bool,
) -> PrioritizedTile {
    context
        .TilingById(tiling)
        .MakePrioritizedTile(tile, phase, occluded, context)
}
// The PictureLayerImpl* reads of RasterTilePriorityQueue{All,Required}::Build
// and EvictionTilePriorityQueue::Build (cc/tiles/raster_tile_priority_queue_all.cc,
// cc/tiles/raster_tile_priority_queue_required.cc, cc/tiles/eviction_tile_priority_queue.cc).
// Kept: cc::PictureLayerImpl as read by the tile queues, impl in compositor_layers
pub trait RasterQueueLayer {
    fn HasValidTilePriorities(&self) -> bool;
    fn contributes_to_drawn_render_surface(&self) -> bool;
    fn picture_layer_tiling_set(&self) -> &PictureLayerTilingSet;
}
impl dyn RasterTilePriorityQueue {
    // Source: cc/tiles/raster_tile_priority_queue.h:23-27;
    //         cc/tiles/raster_tile_priority_queue.cc:17-40.
    pub fn Create<L: RasterQueueLayer, R: IntoIterator<Item = L>>(
        active_layers: R,
        pending_layers: R,
        tree_priority: TreePriority,
        r#type: Type,
        context: &dyn RasterQueueContext,
    ) -> Box<dyn RasterTilePriorityQueue> {
        match r#type {
            Type::ALL => {
                let mut queue = Box::new(
                    super::raster_tile_priority_queue_all::RasterTilePriorityQueueAll::new(),
                );
                queue.Build(active_layers, pending_layers, tree_priority, context);
                queue
            }
            Type::REQUIRED_FOR_ACTIVATION | Type::REQUIRED_FOR_DRAW => {
                let mut queue =
                    Box::new(
                        super::raster_tile_priority_queue_required::RasterTilePriorityQueueRequired::new(),
                    );
                queue.Build(active_layers, pending_layers, r#type, context);
                queue
            }
        }
        // Exhaustive source Type makes the final NOTREACHED impossible.
    }
}
