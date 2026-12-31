//! Set up one source on the caller's live target.
#![allow(non_snake_case)]
use gfx::geometry::Vector2dF;
pub use opaque_raster::OpaqueRasterEngine;
use raster_contracts::{IOpaqueRasterEngine, IRasterSourceEngine, RasterCanvas, SourcePlayback};
use std::io;

pub struct RasterSourceEngine {
    opaque: Box<dyn IOpaqueRasterEngine>,
}

impl RasterSourceEngine {
    pub fn new(opaque: Box<dyn IOpaqueRasterEngine>) -> Self {
        Self { opaque }
    }
}

impl Default for RasterSourceEngine {
    fn default() -> Self {
        Self::new(Box::new(OpaqueRasterEngine))
    }
}

impl IRasterSourceEngine for RasterSourceEngine {
    // cc/raster/raster_source.cc:70-120. Full transparent clears precede the
    // clip. Partial transparent clears must respect the installed device clip.
    fn Prepare(&self, canvas: &mut dyn RasterCanvas, source: SourcePlayback) -> io::Result<bool> {
        let mut bounds = source.content_rect;
        if !source.playback_rect.IsEmpty() {
            bounds.Intersect(source.playback_rect);
            if bounds.IsEmpty() {
                return Ok(false);
            }
        }
        let partial = source.content_rect != source.playback_rect;
        let scale = Vector2dF::new(
            source.scale.x() / source.recording_scale_factor,
            source.scale.y() / source.recording_scale_factor,
        );
        if !source.requires_clear {
            if let Some(band) = self.opaque.ClearRects(&source, scale) {
                canvas.Clear(source.background, Some(band))?;
            }
        } else if !partial {
            canvas.Clear(Default::default(), None)?;
        }
        canvas.SaveAndClip(source.content_rect, bounds);
        canvas.Transform(source.translation, scale);
        if source.requires_clear && partial {
            canvas.Clear(Default::default(), None)?;
        }
        Ok(true)
    }
}
