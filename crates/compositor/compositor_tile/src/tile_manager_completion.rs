//! The raster-task completion value TileManager consumes (cc/tiles/
//! tile_manager.cc:158-170 OnRasterTaskCompleted). It is a plain value: the
//! tile family's raster task (`TileTypes::RasterTask`) names it, so it lives
//! below the LayerImpl and TileManager packages that share that family.
use crate::tile::Id;
use crate::tile_types::TileManagerId;
use compositor_raster::completion_stats::RasterCompletionToken as RasterCompletionTokenValue;
use compositor_resource::resource_pool::InUsePoolResource;

// Rust boundary of source cc158-170: source OnTaskCompleted's direct owner
// callback is returned as a move-only value. The origin TileTaskManager consumes
// it at that same source point, before DidComplete and dependent notification.
// No worker can invoke a manager. This package-owned token names only its
// producing owner and task generation.
pub type RasterCompletionToken = RasterCompletionTokenValue<TileManagerId, Id>;
pub struct RasterCompletion {
    pub token: RasterCompletionToken,
    pub resource: InUsePoolResource,
    pub was_canceled: bool,
}
