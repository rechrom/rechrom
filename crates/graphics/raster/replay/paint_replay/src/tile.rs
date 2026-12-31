//! Wrap the provider's borrowed pixels, replay the selected source and
//! unwind the target before the provider may publish it.
use crate::replay::{
    pixel_format, raster_error, raster_surface_props, target_color_space, FontRenderSettings,
    RecordShaderCache, TranslatedCanvas, TypefaceCache,
};
use crate::{DisplayListEngine, RasterSourceEngine};
use gfx::geometry::AxisTransform2d;
use raster_contracts::{
    IDisplayListEngine, IRasterSourceEngine, ITilePlaybackEngine, RasterPlayback,
    RasterPlaybackParams, SourcePlayback, TileTarget,
};
use skia::raster_target::RasterTarget;
use std::io;

/// The default tile and drag receivers share the same typeface cache.
/// Only tile playback needs the bounded record shader cache.
pub struct PaintReplayEngine {
    source: Box<dyn IRasterSourceEngine>,
    pub(crate) lists: Box<dyn IDisplayListEngine>,
    record_shader_cache: RecordShaderCache,
    pub(crate) typeface_cache: TypefaceCache,
    pub(crate) font_render_settings: FontRenderSettings,
}

/// The built-in Page composition uses a 64 MiB record shader cache.
pub fn default_paint_replay(fonts: FontRenderSettings) -> PaintReplayEngine {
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
        font_render_settings: FontRenderSettings,
        source: Box<dyn IRasterSourceEngine>,
        lists: Box<dyn IDisplayListEngine>,
    ) -> Self {
        Self {
            source,
            lists,
            record_shader_cache: RecordShaderCache::new(image_cache_byte_limit),
            typeface_cache: TypefaceCache::default(),
            font_render_settings,
        }
    }

    fn play_source(
        &self,
        request: RasterPlayback<'_, '_>,
        canvas: &mut TranslatedCanvas<'_, '_>,
    ) -> io::Result<()> {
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
        if !self.source.Prepare(canvas, geometry)? {
            return Ok(());
        }
        let list = source
            .GetDisplayItemList()
            .as_ref()
            .ok_or_else(|| io::Error::other("translated RasterSource has no display list"))?;
        let mut params = RasterPlaybackParams {
            raster_inducing_scroll_offsets: Some(request.raster_inducing_scroll_offsets),
            image_provider: Some(request.image_provider),
            save_layer_alpha_should_preserve_lcd_text: None,
        };
        let mut replay_trace = browser_tracing::span("raster.detail", "Raster.ReplayDisplayList");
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
    }
}

// cc/raster/raster_buffer_provider.cc:60-94, PlaybackToMemory.
impl ITilePlaybackEngine for PaintReplayEngine {
    fn Raster(&self, request: RasterPlayback<'_, '_>, target: TileTarget<'_>) -> io::Result<()> {
        let size = target.size();
        let format = pixel_format(target.format())?;
        let color_space = target_color_space(target.color_space())?;
        let row_bytes = target.row_bytes();
        let surface_props = raster_surface_props(request.use_lcd_text, &self.font_render_settings);
        let mut target = RasterTarget::new_with_color_space(
            target.into_pixels(),
            size.width(),
            size.height(),
            row_bytes,
            format,
            color_space,
            Some(&surface_props),
        )
        .map_err(|error| raster_error("translated raster target creation failed", error))?;
        target.set_raster_phase_origin(request.content_rect.x(), request.content_rect.y());
        let replay_result = {
            let trace = std::env::var("RECHROM_TRACE_RASTER_PIXEL")
                .ok()
                .and_then(|value| {
                    let (x, y) = value.split_once(',')?;
                    Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
                })
                .filter(|(x, y)| {
                    *x >= request.content_rect.x()
                        && *x < request.content_rect.right()
                        && *y >= request.content_rect.y()
                        && *y < request.content_rect.bottom()
                })
                .or_else(|| {
                    let value = std::env::var("RECHROM_TRACE_RASTER_DEVICE_PIXEL").ok()?;
                    let mut values = value.split(',');
                    let device_x = values.next()?.parse::<i32>().ok()?;
                    let device_y = values.next()?.parse::<i32>().ok()?;
                    let content_x = values.next()?.parse::<i32>().ok()?;
                    if values.next().is_some()
                        || request.content_rect.x() != content_x
                        || device_x < 0
                        || device_y < 0
                        || device_x >= request.content_rect.width()
                        || device_y >= request.content_rect.height()
                    {
                        return None;
                    }
                    Some((
                        request.content_rect.x() + device_x,
                        request.content_rect.y() + device_y,
                    ))
                });
            let mut canvas =
                TranslatedCanvas::new(&mut target, false, 1., Some(self.lists.as_ref()))
                    .with_typeface_cache(&self.typeface_cache)
                    .with_font_render_settings(self.font_render_settings)
                    .with_record_shader_cache(&self.record_shader_cache);
            if let Some((x, y)) = trace {
                let device_x = x - request.content_rect.x();
                let device_y = y - request.content_rect.y();
                eprintln!(
                    "raster-pixel-target global=({x},{y}) device=({device_x},{device_y}) content={:?} invalid={:?} transform={:?}",
                    request.content_rect, request.invalid_content_rect, request.raster_transform
                );
                canvas = canvas.with_trace_pixel(x, y, device_x, device_y);
            }
            let result = self.play_source(request, &mut canvas);
            canvas.unwind_to_depth(0);
            result.and(canvas.finish_replay())
        };
        let finish_result = target
            .finish()
            .map_err(|error| raster_error("translated raster target finish failed", error));
        replay_result.and(finish_result)
    }
}
