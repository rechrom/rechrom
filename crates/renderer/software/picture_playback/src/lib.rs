//! Replay PictureDrawQuad content with the same text settings as tile Raster.
#![allow(non_snake_case)]
use software_contracts::RasterTarget;
pub use software_contracts::{IPicturePlaybackEngine, PicturePlayback};
use std::io;

pub struct PicturePlaybackEngine {
    fonts: raster::FontRenderSettings,
    lists: Box<dyn raster::IDisplayListEngine>,
}

impl PicturePlaybackEngine {
    pub fn with_fonts(fonts: raster::FontRenderSettings) -> Self {
        Self::new(fonts, Box::new(raster::DisplayListEngine))
    }

    pub fn new(
        fonts: raster::FontRenderSettings,
        lists: Box<dyn raster::IDisplayListEngine>,
    ) -> Self {
        Self { fonts, lists }
    }
}

impl Default for PicturePlaybackEngine {
    fn default() -> Self {
        Self::with_fonts(Default::default())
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
        raster::ReplayDisplayItemListIntoTranslatedTarget(
            self.lists.as_ref(),
            picture.list,
            picture.nearest_neighbor,
            picture.scrolls,
            picture.opacity,
            target,
            self.fonts,
        )
    }
}
