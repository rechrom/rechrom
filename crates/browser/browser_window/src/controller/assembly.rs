//! Window assembly. Only factories cross sequences. Each Page receives
//! live engines on its own document and compositor threads.
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayExecutor {
    #[default]
    DedicatedThread,
    CompositorThread,
}

type RasterFactory = fn(
    platform::font::FontRenderSettings,
    browser::MemoryAllocator,
) -> Arc<dyn browser::IRasterEngine>;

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
            raster: CompositorFactories::default().raster,
            max_saved_frames: 0,
        }
    }
}

/// The application selects factories once. A live Document cannot cross
/// threads or be shared between a toolbar, tab, popup or replacement Page.
#[derive(Clone, Copy, Debug)]
pub struct PageFactories {
    pub style: fn() -> browser::StyleComponents,
    pub document:
        fn(&browser::MemoryAllocator, browser::StyleComponents) -> browser::DocumentEngines,
    pub loader: fn() -> Box<dyn browser::PageLoader>,
    pub paint:
        fn(&browser::MemoryAllocator, browser::StyleComponents) -> Rc<dyn browser::PagePaint>,
    pub interaction: fn() -> browser::InteractionModule,
}

impl Default for PageFactories {
    fn default() -> Self {
        Self {
            style: browser::StyleComponents::default,
            document: browser::DocumentEngines::default_in,
            loader: || Box::new(browser::BrowserLoader::default()),
            paint: browser::default_page_paint,
            interaction: browser::InteractionModule::default,
        }
    }
}

/// The document and impl sequences share the same compositor selection.
#[derive(Clone, Copy)]
pub struct PageAssembly {
    page: PageFactories,
    pub(crate) compositor: CompositorFactories,
}

impl PageAssembly {
    pub fn new(page: PageFactories, compositor: CompositorFactories) -> Self {
        Self { page, compositor }
    }

    pub(crate) fn rendering(
        &self,
        fonts: platform::font::FontRenderSettings,
        allocator: &browser::MemoryAllocator,
    ) -> browser::PageRendering {
        let main = self
            .compositor
            .create_main(fonts, allocator.child("PageRaster"));
        let style = (self.page.style)();
        browser::PageRendering::new(
            (self.page.document)(allocator, style.clone()),
            (self.page.loader)(),
            Some((self.page.paint)(allocator, style)),
            Some(main),
            Some((self.page.interaction)()),
        )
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
    pub raster: RasterFactory,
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

#[test]
fn application_selects_the_main_compositor_on_the_document_sequence() {
    // A snapshot cannot serve an interactive window. A default compositor
    // substituted by the runtime would make this invalid setup succeed.
    let factories = PageAssembly::new(
        PageFactories::default(),
        CompositorFactories {
            main: |_, _| Box::new(browser::SnapshotCompositor),
            ..Default::default()
        },
    );
    std::thread::Builder::new()
        .stack_size(browser_renderer::stack::SCRIPT)
        .spawn(move || {
            let context = browser::BrowserContext::with_script_provider(None);
            let rendering =
                factories.rendering(Default::default(), &context.memory_allocator);
            assert!(rendering.compositor.as_ref().unwrap().Layers().is_none());
            let config = browser::PageConfig::new(&context, 96., 64., rendering);
            assert!(matches!(browser::Page::new(config), Err(e) if e.kind() == std::io::ErrorKind::InvalidInput));
        })
        .unwrap()
        .join()
        .unwrap();
}
