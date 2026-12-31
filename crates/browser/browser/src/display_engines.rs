//! Per-display engines. Construct them on the display sequence so neither
//! retained renderer backings nor Viz surface state need to cross threads.
use renderer_skia::RendererSkiaBackend;

pub type DisplayRenderer = Box<dyn renderer::IRendererEngine<renderer_skia::RenderTarget>>;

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
            renderer: Box::new(renderer::Renderer::new(
                RendererSkiaBackend::new(fonts, Box::new(raster::DisplayListEngine)),
            )),
            create_copy_renderer: || {
                Box::new(renderer::Renderer::new(RendererSkiaBackend::new(
                    Default::default(),
                    Box::new(raster::DisplayListEngine),
                )))
            },
        }
    }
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
