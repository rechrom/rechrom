//! Drawing state shared by the concrete tile and drag receivers.
use crate::{
    canvas_2d,
    replay::{
        pixel_format, raster_error, raster_surface_props, target_color_space, FontRenderSettings,
        RecordShaderCache, TranslatedCanvas, TypefaceCache,
    },
};
use raster_contracts::{
    CpuPaintCanvas, DragRecord, DragSnapshots, DragTarget, IDisplayListEngine, RasterPlayback,
    RasterPlaybackParams, TileTarget,
};
use skia::{
    raster_target::{PixelFormat, RasterTarget},
    src::core::SkPaint::SkPaint,
};
use std::{io, sync::Arc};

/// Clones share only the typefaces. The tile shader cache and the source
/// and list engines never travel with the font settings.
#[derive(Clone, Default)]
pub struct ReplayFonts {
    settings: FontRenderSettings,
    cache: Arc<TypefaceCache>,
}

impl ReplayFonts {
    pub fn new(settings: FontRenderSettings) -> Self {
        Self {
            settings,
            cache: Arc::default(),
        }
    }
}

pub struct TileSurface {
    fonts: ReplayFonts,
    record_shader_cache: RecordShaderCache,
}

impl TileSurface {
    pub fn new(byte_limit: usize, fonts: ReplayFonts) -> Self {
        Self {
            fonts,
            record_shader_cache: RecordShaderCache::new(byte_limit),
        }
    }

    pub fn draw<'a, 'image>(
        &self,
        target: TileTarget<'_>,
        request: RasterPlayback<'a, 'image>,
        lists: &dyn IDisplayListEngine,
        play: impl FnOnce(&mut TranslatedCanvas<'_, '_>, RasterPlayback<'a, 'image>) -> io::Result<()>,
    ) -> io::Result<()> {
        let size = target.size();
        let format = pixel_format(target.format())?;
        let color_space = target_color_space(target.color_space())?;
        let row_bytes = target.row_bytes();
        let surface_props = raster_surface_props(request.use_lcd_text, &self.fonts.settings);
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
            let mut canvas = TranslatedCanvas::new(&mut target, false, 1., Some(lists))
                .with_typeface_cache(&self.fonts.cache)
                .with_font_render_settings(self.fonts.settings)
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
            let result = play(&mut canvas, request);
            canvas.unwind_to_depth(0);
            result.and(canvas.finish_replay())
        };
        let finish_result = target
            .finish()
            .map_err(|error| raster_error("translated raster target finish failed", error));
        replay_result.and(finish_result)
    }
}

/// A borrowed offscreen target always finishes before the owner can publish.
pub fn draw_drag(
    target: DragTarget<'_>,
    draw: impl FnOnce(&mut RasterTarget<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let size = target.size();
    let mut canvas = RasterTarget::new(
        target.into_pixels(),
        size.width(),
        size.height(),
        size.width() as usize * 4,
        PixelFormat::Rgba8888,
        None,
    )
    .map_err(|error| raster_error("drag surface failed", error))?;
    let result = draw(&mut canvas);
    result.and(
        canvas
            .finish()
            .map_err(|error| raster_error("drag surface completion failed", error)),
    )
}

pub fn draw_plain_text(
    target: &mut RasterTarget<'_>,
    fonts: &ReplayFonts,
    text: &font_engine::embedder::PlainTextPaint,
    origin: (f32, f32),
    paint: &SkPaint,
) -> io::Result<()> {
    canvas_2d::draw_plain_text(target, &fonts.cache, text, origin, paint)
}

/// A frame drag supplies a PaintRecord and snapshots, without tile scroll
/// offsets, a display list, or a tile's record shader cache.
pub fn play_record(
    target: &mut RasterTarget<'_>,
    fonts: &ReplayFonts,
    record: &DragRecord,
    snapshots: &DragSnapshots,
) -> io::Result<()> {
    if let Some(buffer) = record.buffer() {
        let mut receiver = TranslatedCanvas::new(target, false, 1., None)
            .with_typeface_cache(&fonts.cache)
            .with_font_render_settings(fonts.settings);
        receiver.canvas_snapshots = Some(snapshots);
        let mut provider = canvas_2d::CanvasImageProvider {
            frames: None,
            error: None,
            values: buffer.values().clone(),
        };
        receiver.Playback(
            buffer,
            &mut RasterPlaybackParams {
                raster_inducing_scroll_offsets: None,
                image_provider: Some(&mut provider),
                save_layer_alpha_should_preserve_lcd_text: None,
            },
            true,
            None,
        );
        receiver.unwind_to_depth(0);
        receiver.finish_replay()?;
        if let Some(error) = provider.error {
            return Err(error);
        }
    }

    Ok(())
}
