//! Window assembly. Only factories cross sequences. Each Page receives
//! live engines on its own document and compositor threads.
use browser::RasterFactory;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayExecutor {
    #[default]
    DedicatedThread,
    CompositorThread,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayConfig {
    pub raster: RasterFactory,
    pub display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
    pub display_executor: DisplayExecutor,
    pub capture_frames: bool,
    pub max_saved_frames: usize,
}

impl DisplayConfig {
    pub(crate) fn new(
        target: &crate::controller::window_surface::DisplayTarget,
        raster: RasterFactory,
        display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
        max_saved_frames: usize,
    ) -> Self {
        Self {
            display_executor: if std::env::var_os("RUST_AI_DISPLAY_WITH_COMPOSITOR").is_some() {
                DisplayExecutor::CompositorThread
            } else {
                DisplayExecutor::DedicatedThread
            },
            capture_frames: matches!(
                target,
                crate::controller::window_surface::DisplayTarget::Offscreen(_)
            ) || std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some(),
            display,
            raster,
            max_saved_frames,
        }
    }
}

#[cfg(test)]
impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            display_executor: DisplayExecutor::DedicatedThread,
            capture_frames: false,
            display: browser::DisplayEngines::new,
            raster: browser::default_raster,
            max_saved_frames: 0,
        }
    }
}
