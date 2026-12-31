//! Per-display engines. Construct them on the display sequence so neither
//! retained renderer backings nor Viz surface state need to cross threads.
use renderer::{
    DirectRendererEngine, OcclusionEngine, QuadOrderEngine, RenderPassPlanningEngine,
    RendererEngine, RendererSettings,
};
use software_renderer::{
    PicturePlaybackEngine, RenderPassFilterEngine, SoftwareRenderer, VideoSamplingEngine,
};

pub type DisplayRenderer = Box<dyn renderer::IRendererEngine<software_renderer::RenderTarget>>;

pub struct DisplayEngines {
    pub viz: Box<dyn viz::adapter::engine::IVizEngine>,
    pub renderer: DisplayRenderer,
    /// Copies must never evict or overwrite the visible display's passes.
    pub create_copy_renderer: fn() -> DisplayRenderer,
}

impl DisplayEngines {
    pub fn new(fonts: raster::FontRenderSettings) -> Self {
        Self {
            viz: Box::new(viz::VizEngine::default()),
            renderer: display_renderer(SoftwareRenderer::new(
                Box::new(PicturePlaybackEngine::new(
                    fonts,
                    Box::new(raster::DisplayListEngine),
                )),
                Box::new(RenderPassFilterEngine::default()),
                Box::new(VideoSamplingEngine),
            )),
            create_copy_renderer: || display_renderer(SoftwareRenderer::default()),
        }
    }
}

// Both paths use the same assembly. Each copy has its own target lifetime
// and starts without retained bitmaps or damage from the window.
fn display_renderer(backend: SoftwareRenderer) -> DisplayRenderer {
    let settings = RendererSettings {
        partial_swap_enabled: true,
        ..Default::default()
    };
    let occlusion = OcclusionEngine::new(settings.occlusion_culler_settings.clone());
    let direct = DirectRendererEngine::new(
        settings,
        backend,
        Box::new(RenderPassPlanningEngine),
        Box::new(QuadOrderEngine),
    );
    Box::new(RendererEngine::new(Box::new(occlusion), Box::new(direct)))
}

/// Owned by one in-process presenter. The instance is supplied before the
/// widget has a viewport or queues, then initialized once they exist.
pub struct SynchronousEngines {
    pub compositor: Box<dyn crate::IImplCompositorEngine>,
    pub display: DisplayEngines,
}

impl SynchronousEngines {
    pub fn new(fonts: raster::FontRenderSettings) -> Self {
        Self {
            compositor: Box::new(crate::ImplCompositorEngine::default()),
            display: DisplayEngines::new(fonts),
        }
    }
}

#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod tests;
