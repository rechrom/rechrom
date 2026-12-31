//! Picture-layer tilings, tile priority, coverage, tile lifecycle and the
//! TileManager (cc/tiles).
//!
//! Raster playback, image decode and pixel caches are injected embedder
//! services (tile_manager_services); they are not owned by this package.

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
#[cfg(test)]
use layout_base as _;

pub use compositor_tree::{WhichTree, LAST_TREE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PictureLayerTilingSetId(pub u64);

pub mod eviction_tile_priority_queue;
pub mod image_decode_cache;
pub mod index_rect;
pub mod mipmap_util;
pub mod picture_layer_tiling;
pub mod picture_layer_tiling_set;
pub mod tiling_engine;
pub mod picture_layer_tiling_types;
pub mod picture_layer_update;
pub mod prepaint_trim;
pub mod prioritized_tile;
pub mod prioritized_tile_types;
pub mod raster_tile_priority_queue;
pub mod raster_tile_priority_queue_all;
pub mod raster_tile_priority_queue_required;
pub mod reverse_spiral_iterator;
pub mod spiral_iterator;
pub mod tile;
pub mod tile_assignment;
pub mod tile_draw_info;
pub mod tile_manager;
pub mod tile_manager_completion;
pub mod tile_manager_services;
pub mod tile_manager_policy;
pub use compositor_values::tile_manager_settings;
pub mod tile_priority;
pub mod tile_task_engine;
pub mod tile_task_manager;
pub mod tile_types;
pub mod tiles_with_resource_iterator;
pub mod tiling_coverage_iterator;
pub mod tiling_data;
pub mod occlusion;
pub mod simple_enclosed_region;
pub mod tiling_internal;
pub mod tiling_set_coverage_iterator;
pub mod tiling_set_eviction_queue;
pub mod tiling_set_raster_queue_all;
pub mod tiling_set_raster_queue_required;
// Source: cc/base/unique_notifier.h; TileManager is its only user.
pub mod unique_notifier;

// Source: cc/tiles/tile_priority.h:66-80 (shared with ManagedMemoryPolicy).
pub use compositor_values::tile_priority::{
    IsTileMemoryLimitPolicyMoreRestictive, TileMemoryLimitPolicy, TileMemoryLimitPolicyToString,
};

// Source: cc/tiles/tile_priority.h:86-99 (TreePriority), shared with the
// scheduler state machine and moved to compositor_values.
pub use compositor_values::tile_priority::{
    ProtozeroTreePriority, TreePriority, TreePriorityToProtozeroEnum, TreePriorityToString,
    LAST_TREE_PRIORITY,
};

pub mod tile_index {
    use std::hash::{Hash, Hasher};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub struct TileIndex {
        pub i: i32,
        pub j: i32,
    }

    impl TileIndex {
        pub const fn new(i: i32, j: i32) -> Self {
            Self { i, j }
        }
    }

    impl From<(i32, i32)> for TileIndex {
        fn from(index: (i32, i32)) -> Self {
            Self::new(index.0, index.1)
        }
    }

    impl Hash for TileIndex {
        fn hash<H: Hasher>(&self, state: &mut H) {
            let value1 = self.i as u16;
            let value2 = self.j as u16;
            state.write_u32(((value1 as u32) << 16) | value2 as u32);
        }
    }
}
