//! Window presentation executor policy. Page execution belongs to page_runtime;
//! window_runtime only schedules Display from already produced Page frames.
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayExecutor {
    #[default]
    DedicatedThread,
    CompositorThread,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    pub compositor: crate::CompositorFactories,
    pub display: Option<fn(platform::font::FontRenderSettings) -> browser::DisplayEngines>,
    pub display_executor: DisplayExecutor,
    pub capture_frames: bool,
    pub max_saved_frames: usize,
}

impl Config {
    pub(crate) fn new(
        target: &crate::controller::window_surface::DisplayTarget,
        compositor: CompositorFactories,
        display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
        max_saved_frames: usize,
    ) -> Self {
        Self {
            display_executor: if std::env::var_os("RUST_AI_DISPLAY_WITH_COMPOSITOR").is_some() {
                DisplayExecutor::CompositorThread
            } else {
                DisplayExecutor::DedicatedThread
            },
            capture_frames: matches!(target, crate::controller::window_surface::DisplayTarget::Offscreen(_))
                || std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some(),
            display: Some(display),
            compositor,
            max_saved_frames,
        }
    }
}

/// Factories cross threads. Each engine is created on its owning sequence,
/// then passed to the page, impl runner or display as a live instance.
#[derive(Clone, Copy, Debug)]
pub struct CompositorFactories {
    /// Called on the document sequence. External windows require a layered
    /// compositor that exposes its main host through ICompositorEngine::Layers.
    pub main: fn(
        Rc<RefCell<dyn browser::ILayerizeEngine>>,
        Arc<dyn browser::IRasterEngine>,
    ) -> Box<dyn browser::ICompositorEngine>,
    pub layerize: fn() -> Rc<RefCell<dyn browser::ILayerizeEngine>>,
    pub compositor: fn() -> Box<dyn browser::IImplCompositorEngine>,
    pub raster: fn(
        platform::font::FontRenderSettings,
        browser::MemoryAllocator,
    ) -> Arc<dyn browser::IRasterEngine>,
}

impl CompositorFactories {
    pub(crate) fn create_main(
        &self,
        fonts: platform::font::FontRenderSettings,
        allocator: browser::MemoryAllocator,
    ) -> Box<dyn browser::ICompositorEngine> {
        (self.main)((self.layerize)(), (self.raster)(fonts, allocator))
    }
}

impl Default for CompositorFactories {
    fn default() -> Self {
        Self {
            main: |layerize, raster| Box::new(browser::MainCompositor::new(layerize, raster)),
            layerize: || Rc::new(RefCell::new(browser::LayerizeEngine::default())),
            compositor: || Box::new(browser::ImplCompositorEngine::default()),
            raster: |fonts, allocator| {
                browser::NewPageRasterEngine(browser::default_raster_components(fonts), allocator)
            },
        }
    }
}
