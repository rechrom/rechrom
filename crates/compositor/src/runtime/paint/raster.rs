//! Independent CPU raster execution/image capabilities. These wrappers only
//! translate the typed invocation envelope; TileManager remains the sole owner
//! of tile policy, cancellation, resource accounting and completion ordering.
use crate::runtime::skia::SkRegion;
use super::*;
use crate::{
    adapter::{
        tile_manager::{
            RasterImageProvider, RasterPlaybackRequest, TileManagerRasterBuffer,
            WorkletImageProvider,
        },
    },
    runtime::{
        raster_execution::{RasterBuffer, RasterPlayback},
        types::{CpuCompositorTypes, CpuSkiaBackend},
    },
};
use compositor_tile::prioritized_tile_types::ScrollOffsetMap;
use std::{io, sync::Arc};
// The engine-side raster failure route (its only implementation); the injected
// raster service reports failures through it.
pub(crate) use crate::runtime::raster_resources::EngineRasterFailure;
// The tile raster buffer values of the cc/raster interface (cc_raster).
pub use cc_raster::raster_buffer_provider::{CpuTileRasterBufferValueFor, TileRasterBufferValue};
pub struct TileRasterBuffer {
    external: Box<CpuTileRasterBufferValueFor<SkRegion>>,
    failure: Arc<EngineRasterFailure>,
}
impl TileRasterBuffer {
    pub(crate) fn FromBoxed(
        external: Box<CpuTileRasterBufferValueFor<SkRegion>>,
        failure: Arc<EngineRasterFailure>,
    ) -> Self {
        Self { external, failure }
    }

    pub fn new<T>(external: T, failure: Arc<EngineRasterFailure>) -> Self
    where
        T: for<'a> RasterBuffer<
                RasterSourceStorage<SkRegion>,
                RasterTransform,
                RasterImageProviderRef<'a, SkRegion>,
                ScrollOffsetMap,
            > + 'static,
    {
        Self {
            external: Box::new(external),
            failure,
        }
    }
}
impl RasterImageProvider<CpuCompositorTypes<SkRegion>> for CpuPlaybackImageProvider<SkRegion> {
    fn GetRasterContent(&mut self, image: &CpuDrawImage) -> CpuScopedRasterResult<SkRegion> {
        self.0.GetRasterContent(image)
    }
}
impl WorkletImageProvider<CpuCompositorTypes<SkRegion>> for CpuWorkletProvider<SkRegion> {
    fn GetPaintRecordResult(&mut self, input: &CpuWorkletInput) -> CpuScopedRasterResult<SkRegion> {
        self.0.GetPaintRecordResult(input)
    }
}
struct ImageProvider<'a>(&'a mut dyn RasterImageProvider<CpuCompositorTypes<SkRegion>>);
impl CpuImageProvider<SkRegion> for ImageProvider<'_> {
    fn GetRasterContent(&mut self, image: &CpuDrawImage) -> CpuScopedRasterResult<SkRegion> {
        self.0.GetRasterContent(image)
    }
}
impl TileManagerRasterBuffer<CpuCompositorTypes<SkRegion>> for TileRasterBuffer {
    fn SupportsBackgroundThreadPriority(&self) -> bool {
        self.external.SupportsBackgroundThreadPriority()
    }
    fn Playback(&mut self, request: RasterPlaybackRequest<'_, CpuCompositorTypes<SkRegion>>) {
        let mut image_provider = ImageProvider(request.settings.image_provider);
        let mut provider = RasterImageProviderRef(&mut image_provider);
        let result = self.external.Playback(RasterPlayback {
            source: request.source,
            content_rect: request.content_rect,
            invalid_content_rect: request.invalid_content_rect,
            new_content_id: request.new_content_id,
            raster_transform: request.raster_transform,
            use_lcd_text: request.settings.values.use_lcd_text,
            msaa_sample_count: request.settings.values.msaa_sample_count,
            visible: request.settings.values.visible,
            hdr_headroom: request.settings.values.hdr_headroom,
            image_provider: &mut provider,
            raster_inducing_scroll_offsets: request.settings.raster_inducing_scroll_offsets,
        });
        if let Err(error) = result {
            self.failure.OnRasterFailure(error);
        }
    }
}
