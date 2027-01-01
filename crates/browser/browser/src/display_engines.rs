//! Per-display engines. Construct them on the display sequence so neither
//! retained renderer backings nor Viz surface state need to cross threads.
use renderer::{RendererEngine, RendererSettings};
use software_renderer::SoftwareRenderer;

pub type DisplayRenderer = Box<dyn renderer::IRendererEngine<renderer::PixelTarget>>;

/// Read a band of completed rows as tightly packed RGBA. Stride is in pixels.
/// The window chooses the region. The display assembly selects the conversion.
pub type DisplayReadback = fn(
    pixels: &[u32],
    stride: usize,
    format: renderer::PixelFormat,
    width: u32,
    start_y: u32,
    height: u32,
) -> std::io::Result<Vec<u8>>;

pub struct DisplayEngines {
    pub viz: Box<dyn viz::adapter::engine::IVizEngine>,
    pub renderer: DisplayRenderer,
    pub readback: DisplayReadback,
    /// Copies must never evict or overwrite the visible display's passes.
    pub create_copy_renderer: fn() -> DisplayRenderer,
}

impl DisplayEngines {
    pub fn new(fonts: raster::FontRenderSettings) -> Self {
        Self {
            viz: Box::new(viz::VizEngine::default()),
            renderer: display_renderer(SoftwareRenderer::with_fonts(fonts)),
            readback: software_renderer::readback_rgba,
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
    Box::new(RendererEngine::with_backend(settings, backend))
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
