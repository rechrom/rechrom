//! Exact native Paint/Picture/Tile owners for the production CPU family.
//! Registered jointly with owner_types; this file contains no service owner.
//! The main-half traits (PAC, PaintChunksToCcLayer, PendingLayer, the main
//! layers) are blanket impls over LayerizeFamily in layerize
//! (runtime/main_family.rs).
use crate::runtime::skia::SkRegion;
use super::types::CpuCompositorTypes;
use layerize_commit::paint;
use crate::adapter::{
    paint_worklet::PaintWorkletTypes,
};
use compositor_tile::tile_types::TileTypes;
impl TileTypes for CpuCompositorTypes<SkRegion> {
    type ResourceId = crate::adapter::layer_tree_impl::ResourceId;
    type Resource = crate::cc::resources::resource_pool::InUsePoolResource;
    type RasterTransform = compositor_values::axis_transform2d::RasterTransform;
    type RasterTask = dyn crate::cc::raster::tile_task::TileTaskImpl<
        compositor_tile::tile_manager_completion::RasterCompletion,
    >;
    fn TaskContainsLCPCandidateImages(task: &Self::RasterTask) -> bool {
        crate::cc::raster::tile_task::TileTaskImpl::TaskContainsLCPCandidateImages(task)
    }
}
impl compositor_tile::picture_layer_tiling_types::PictureLayerTilingTypes
    for CpuCompositorTypes<SkRegion>
{
    type RasterSource = paint::RasterSourceStorage<SkRegion>;
    type RegionBackend = SkRegion;
    type OcclusionTransform = super::geometry::Transform<SkRegion>;
    type PaintWorkletRecordMap = crate::adapter::picture_layer_impl::PaintWorkletRecordMap<
        paint::CpuWorkletInput,
        paint::CpuPaintRecord<SkRegion>,
    >;
    type DrawImage = paint::CpuDrawImage;
}
impl PaintWorkletTypes for CpuCompositorTypes<SkRegion> {
    type PropertyKey = paint::WorkletPropertyKey;
    type PropertyValue = paint::WorkletPropertyValue;
    type Input = paint::CpuWorkletInput;
    type PaintImageId = crate::adapter::image_animation::PaintImageId;
}
