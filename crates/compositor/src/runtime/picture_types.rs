//! Exact native Paint/Picture/Tile owners for the production CPU family.
//! Registered jointly with owner_types; this file contains no service owner.
//! The main-half traits (PAC, PaintChunksToCcLayer, PendingLayer, the main
//! layers) are blanket impls over LayerizeFamily in layerize
//! (runtime/main_family.rs).
use crate::runtime::skia::SkRegion;
use super::{
    paint,
    types::{CpuCompositorTypes, CpuSkiaBackend},
};
use crate::adapter::{
    paint_worklet::PaintWorkletTypes,
    picture_layer_impl::PictureLayerImplTypes,
};
use compositor_tile::tile_types::TileTypes;
impl TileTypes for CpuCompositorTypes<SkRegion> {
    type ResourceId = crate::adapter::layer_tree_impl::ResourceId;
    type Resource = crate::cc::resources::resource_pool::InUsePoolResource;
    type RasterTransform = paint::RasterTransform;
    type RasterTask = dyn crate::cc::raster::tile_task::TileTaskImpl<
        crate::cc::tiles::tile_manager::RasterCompletion,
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
impl crate::adapter::tile_based_layer_impl::TileBasedLayerImplTypes
    for CpuCompositorTypes<SkRegion>
{
}
impl PictureLayerImplTypes for CpuCompositorTypes<SkRegion> {
    type PaintRecord = paint::CpuPaintRecord<SkRegion>;
    type PictureTargetColorParams = paint::TargetColorParams;
    type DiscardableImageMap = paint::CpuDiscardableImageMap;
    fn WrapPictureLayerImpl(
        layer: crate::cc::layers::picture_layer_impl::PictureLayerImpl<Self>,
    ) -> Self::Layer {
        super::layer::CompositorLayer::Picture(layer)
    }
}
impl crate::adapter::tile_manager::TileManagerTypes for CpuCompositorTypes<SkRegion> {
    type PaintImage = paint::CpuPaintImage;
    type PaintImageId = crate::adapter::image_animation::PaintImageId;
    type TargetColorParams = paint::TargetColorParams;
    type ContentColorUsage = crate::adapter::layer_tree_host_impl::ContentColorUsage;
    type RasterBuffer = paint::TileRasterBuffer;
    type PlaybackImageProvider = paint::CpuPlaybackImageProvider<SkRegion>;
    type PaintWorkletImageProvider = paint::CpuWorkletProvider<SkRegion>;
    type ScopedRasterResult = paint::CpuScopedRasterResult<SkRegion>;
    fn TileRasterTaskResourceSource() -> super::resources::RasterResourceSource {
        super::resources::RasterResourceSource::TileRasterTask
    }
    fn HdrContentColorUsage() -> Self::ContentColorUsage {
        crate::adapter::layer_tree_host_impl::ContentColorUsage::kHDR
    }
    fn SrgbContentColorUsage() -> Self::ContentColorUsage {
        crate::adapter::layer_tree_host_impl::ContentColorUsage::kSRGB
    }
    fn TestResourceSource() -> super::resources::RasterResourceSource {
        super::resources::RasterResourceSource::Test
    }
    fn TestRasterSyncToken() -> super::resources::RasterSyncToken {
        super::resources::RasterSyncToken::new(
            super::resources::CommandBufferNamespace::GpuIo,
            1,
            1,
        )
    }
    fn IsHDR(space: &super::resources::RasterColorSpace) -> bool {
        space.IsHDR()
    }
}
