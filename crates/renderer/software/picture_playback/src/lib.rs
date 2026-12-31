//! Replay PictureDrawQuad content with the same text settings as tile Raster.
#![allow(non_snake_case)]
use software_contracts::RasterTarget;
pub use software_contracts::{IPicturePlaybackEngine, PicturePlayback};
use std::io;

pub struct PicturePlaybackEngine {
    fonts: raster::FontRenderSettings,
}

impl PicturePlaybackEngine {
    pub fn new(fonts: raster::FontRenderSettings) -> Self {
        Self { fonts }
    }
}

impl Default for PicturePlaybackEngine {
    fn default() -> Self {
        Self::new(Default::default())
    }
}

impl IPicturePlaybackEngine for PicturePlaybackEngine {
    // Source: components/viz/service/display/software_renderer.cc:393-431.
    fn Replay(
        &mut self,
        target: &mut RasterTarget<'_>,
        picture: PicturePlayback<'_>,
    ) -> io::Result<()> {
        if !picture.image_animation_map.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "animated Picture replay requires the native PaintImage frame resolver",
            ));
        }
        raster::execution::ReplayDisplayItemListIntoTranslatedTarget(
            picture.list,
            picture.nearest_neighbor,
            picture.scrolls,
            picture.opacity,
            target,
            self.fonts,
        )
    }
}
