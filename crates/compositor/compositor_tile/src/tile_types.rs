//! Typed resident dependencies of the canonical Tile owner. This module does
//! not implement raster tasks, resources, tilings, manager state, or tracing.
use crate::tile::{Id, Tile};
use compositor_tree::property_types::PropertyTrace;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileManagerId(pub u64);
/// Identity of the resident native Tile*, scoped by its TileManager.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileId {
    pub manager: TileManagerId,
    pub id: Id,
    pub tiling: PictureLayerTilingId,
    pub index: crate::tile_index::TileIndex,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PictureLayerTilingId(pub u64);
/// Source tracing address only, never a dereferenceable owner route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileTraceId(pub usize);
// The concrete cc values the tile classes name (cc/tiles/tile.h,
// picture_layer_tiling.h, tile_manager.h). Chromium names one class for each;
// these aliases name the one Rust type, so Tile, PictureLayerTiling(Set), the
// priority queues and TileManager are concrete classes with no type family.
pub type SkRegion = cc_paint::skia_region::SkRegion;
pub type ResourceId = compositor_resource::ResourceId;
pub type Resource = compositor_resource::resource_pool::InUsePoolResource;
pub type RasterTransform = compositor_values::axis_transform2d::RasterTransform;
pub type RasterTask =
    dyn compositor_raster::tile_task::TileTaskImpl<crate::tile_manager_completion::RasterCompletion>;
pub type RasterSource = cc_raster::raster_source::RasterSourceStorage<SkRegion>;
pub type OcclusionTransform = compositor_values::transform::Transform<SkRegion>;
pub type PaintWorkletRecordMap =
    cc_paint::PaintWorkletRecordMap<cc_paint::CpuWorkletInput, cc_paint::CpuPaintRecord<SkRegion>>;
pub type DrawImage = cc_paint::CpuDrawImage;
pub type PaintImage = cc_paint::CpuPaintImage;
pub type PaintImageId = cc_paint::image_metadata::PaintImageId;
pub type TargetColorParams = cc_paint::TargetColorParams;
pub type ContentColorUsage = compositor_values::surface_id::ContentColorUsage;
// cc::RasterBuffer is a virtual interface owned through std::unique_ptr.
pub type RasterBuffer = Box<dyn crate::tile_manager_services::TileManagerRasterBuffer>;
pub type PlaybackImageProvider = cc_paint::CpuPlaybackImageProvider<SkRegion>;
pub type PaintWorkletImageProvider = cc_paint::CpuWorkletProvider<SkRegion>;
pub type ScopedRasterResult = cc_paint::CpuScopedRasterResult<SkRegion>;
pub type DisplayItemList = cc_paint::ContentDisplayItemList<SkRegion>;

pub fn TileRasterTaskResourceSource() -> viz_common::transferable_resource::RasterResourceSource {
    viz_common::transferable_resource::RasterResourceSource::TileRasterTask
}
pub fn HdrContentColorUsage() -> ContentColorUsage {
    ContentColorUsage::kHDR
}
pub fn SrgbContentColorUsage() -> ContentColorUsage {
    ContentColorUsage::kSRGB
}
pub fn TestResourceSource() -> viz_common::transferable_resource::RasterResourceSource {
    viz_common::transferable_resource::RasterResourceSource::Test
}
// Native test-only SyncToken(gpu::GPU_IO, CommandBufferId(1), 1).
pub fn TestRasterSyncToken() -> viz_common::returned_resource::RasterSyncToken {
    viz_common::returned_resource::RasterSyncToken::new(
        viz_common::returned_resource::CommandBufferNamespace::GpuIo,
        1,
        1,
    )
}
pub fn IsHDR(color_space: &compositor_values::color_space::RasterColorSpace) -> bool {
    color_space.IsHDR()
}

// Source: cc/tiles/tile.cc HasMissingLCPCandidateImages reads the raster task
// through TileTask::TaskContainsLCPCandidateImages.
pub fn TaskContainsLCPCandidateImages(task: &RasterTask) -> bool {
    compositor_raster::tile_task::TileTaskImpl::TaskContainsLCPCandidateImages(task)
}
/// Diagnostic capability consumed synchronously by the canonical source body.
/// The implicit-snapshot name refers only to Viz tracing metadata.
pub trait TileTraceContext {
    fn MakeDictIntoImplicitSnapshotWithCategory<V: PropertyTrace>(
        &self,
        category: &str,
        value: &mut V,
        name: &str,
        id: TileTraceId,
    );
    fn TraceTileDeleted(&self, category: &str, event: &str, id: TileTraceId, flow_scope: &str);
}
/// The caller lends the actual resident TileManager for this operation. No
/// closure or reference to it survives the constructor/explicit destructor.
pub trait TileIdAllocator: TileTraceContext {
    fn identity(&self) -> TileManagerId;
    fn GetUniqueTileId(&mut self) -> Id;
}
pub trait TileManagerContext: TileIdAllocator {
    fn Release(&mut self, tile: &mut Tile);
}
