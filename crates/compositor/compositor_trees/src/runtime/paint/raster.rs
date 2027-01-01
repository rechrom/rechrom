//! Independent CPU raster execution/image capabilities. These wrappers only
//! translate the typed invocation envelope; TileManager remains the sole owner
//! of tile policy, cancellation, resource accounting and completion ordering.
use super::*;
use compositor_tile::tile_manager_services::{
    RasterImageProvider, RasterPlaybackRequest, TileManagerRasterBuffer,
};
use raster_contracts::{RasterBuffer, RasterOutput, RasterPlayback, RasterRequest};
use std::sync::Arc;
// The engine-side raster failure route (its only implementation); the injected
// raster service reports failures through it.
pub use crate::runtime::raster_resources::EngineRasterFailure;
use crate::runtime::raster_resources::TileRasterContext;

pub struct TileRasterBuffer {
    raster: Arc<TileRasterContext>,
    buffer: Box<dyn RasterBuffer>,
}
impl TileRasterBuffer {
    pub fn new(raster: Arc<TileRasterContext>, buffer: Box<dyn RasterBuffer>) -> Self {
        Self { raster, buffer }
    }
}
struct ImageProvider<'a>(&'a mut dyn RasterImageProvider);
impl CpuImageProvider for ImageProvider<'_> {
    fn GetRasterContent(&mut self, image: &CpuDrawImage) -> CpuScopedRasterResult {
        self.0.GetRasterContent(image)
    }
}
impl TileManagerRasterBuffer for TileRasterBuffer {
    fn SupportsBackgroundThreadPriority(&self) -> bool {
        self.buffer.SupportsBackgroundThreadPriority()
    }
    fn Playback(&mut self, request: RasterPlaybackRequest<'_>) {
        let mut image_provider = ImageProvider(request.settings.image_provider);
        let mut provider = RasterImageProviderRef(&mut image_provider);
        let playback = RasterPlayback {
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
        };
        let result = self
            .raster
            .engine
            .Raster(RasterRequest::Tile {
                buffer: self.buffer.as_mut(),
                playback,
            })
            .and_then(RasterOutput::Finish);
        if let Err(error) = result {
            self.raster.failure.OnRasterFailure(error);
        }
    }
}
