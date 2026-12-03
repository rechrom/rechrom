//! The production CPU family's TileManager types. The tile, tiling and
//! worklet family impls live with the marker in compositor_layers.
use crate::runtime::skia::SkRegion;
use super::{paint, types::CpuCompositorTypes};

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
