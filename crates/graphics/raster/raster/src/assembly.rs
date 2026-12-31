//! The default Page shares one typeface cache between tiles and source drags.
use crate::{
    FontRenderSettings, IDragReplayEngine, IImageScaler, ITilePlaybackEngine, IUiSurfaceEngine,
    ImageScalerEngine, UiSurfaceEngine,
};
use std::sync::Arc;

/// The scaler can outlive the frame sink in cc's decode cache. The UI
/// surface service has one owner and lends its results directly to cc.
pub struct RasterComponents {
    pub playback: Arc<dyn ITilePlaybackEngine>,
    pub drag: Arc<dyn IDragReplayEngine>,
    pub scaler: Arc<dyn IImageScaler>,
    pub surfaces: Box<dyn IUiSurfaceEngine>,
}

/// The built-in Page composition uses a 64 MiB record shader cache.
pub fn default_raster_components(fonts: FontRenderSettings) -> RasterComponents {
    let fonts = crate::ReplayFonts::new(fonts);
    RasterComponents {
        playback: Arc::new(paint_replay::default_paint_replay(fonts.clone())),
        drag: Arc::new(drag_replay::default_drag_replay(fonts)),
        scaler: Arc::new(ImageScalerEngine),
        surfaces: Box::new(UiSurfaceEngine),
    }
}

impl Default for RasterComponents {
    fn default() -> Self {
        default_raster_components(FontRenderSettings::default())
    }
}
