//! Coordinate a cc source and its display list on a borrowed tile.
#![allow(non_snake_case)]
pub use display_list::DisplayListEngine;
use gfx::geometry::AxisTransform2d;
use paint_canvas::{ReplayFonts, TileSurface};
use raster_contracts::{
    IDisplayListEngine, IRasterSourceEngine, ITilePlaybackEngine, RasterPlayback,
    RasterPlaybackParams, SourcePlayback, TileTarget,
};
pub use raster_source::{OpaqueRasterEngine, RasterSourceEngine};
use std::io;

pub struct PaintReplayEngine {
    source: Box<dyn IRasterSourceEngine>,
    lists: Box<dyn IDisplayListEngine>,
    surface: TileSurface,
}

/// The built-in Page composition uses a 64 MiB record shader cache.
pub fn default_paint_replay(fonts: ReplayFonts) -> PaintReplayEngine {
    PaintReplayEngine::new(
        64 * 1024 * 1024,
        fonts,
        Box::new(RasterSourceEngine::default()),
        Box::new(DisplayListEngine),
    )
}

impl PaintReplayEngine {
    pub fn new(
        image_cache_byte_limit: usize,
        fonts: ReplayFonts,
        source: Box<dyn IRasterSourceEngine>,
        lists: Box<dyn IDisplayListEngine>,
    ) -> Self {
        Self {
            source,
            lists,
            surface: TileSurface::new(image_cache_byte_limit, fonts),
        }
    }
}

// cc/raster/raster_buffer_provider.cc:60-94, PlaybackToMemory.
impl ITilePlaybackEngine for PaintReplayEngine {
    fn Raster(&self, request: RasterPlayback<'_, '_>, target: TileTarget<'_>) -> io::Result<()> {
        let source = request.source;
        let geometry = SourcePlayback {
            content_rect: *request.content_rect,
            playback_rect: *request.invalid_content_rect,
            size: source.size(),
            translation: *request.raster_transform.translation(),
            scale: *request.raster_transform.scale(),
            recording_scale_factor: source.recording_scale_factor,
            requires_clear: source.requires_clear,
            background: source.background_color,
        };
        self.surface
            .draw(target, request, self.lists.as_ref(), |canvas, request| {
                if !self.source.Prepare(canvas, geometry)? {
                    return Ok(());
                }
                let list = source.GetDisplayItemList().as_ref().ok_or_else(|| {
                    io::Error::other("translated RasterSource has no display list")
                })?;
                let mut params = RasterPlaybackParams {
                    raster_inducing_scroll_offsets: Some(request.raster_inducing_scroll_offsets),
                    image_provider: Some(request.image_provider),
                    save_layer_alpha_should_preserve_lcd_text: None,
                };
                let mut replay_trace =
                    browser_tracing::span("raster.detail", "Raster.ReplayDisplayList");
                replay_trace.set("content_width", request.content_rect.width() as f64);
                replay_trace.set("content_height", request.content_rect.height() as f64);
                replay_trace.set("dirty_width", request.invalid_content_rect.width() as f64);
                replay_trace.set("dirty_height", request.invalid_content_rect.height() as f64);
                self.lists.Raster(
                    list,
                    canvas,
                    &mut params,
                    source.slow_down_raster_scale_factor_for_debug,
                )
            })
    }
}
