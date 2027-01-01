//! Assemble Page-wide services once and transfer the initial document
//! engines to the main frame. LocalFrame installs later documents.
use super::*;

use loader::IDocumentParserEngine;
use loader::fetch::{decode::IDecodeEngine, xhr_transport::XMLHttpRequestTransport};

/// The application selects factories once. A live Document cannot cross
/// threads or be shared between a toolbar, tab, popup or replacement Page.
#[derive(Clone, Copy, Debug)]
pub struct PageFactories {
    pub style: fn() -> crate::StyleComponents,
    pub document: fn(&crate::MemoryAllocator, crate::StyleComponents) -> DocumentEngines,
    pub parser: fn() -> Rc<dyn loader::IDocumentParserEngine>,
    pub fetcher: fn() -> Box<dyn IResourceFetchEngine>,
    pub decoder: fn() -> Box<dyn IDecodeEngine>,
    pub transport: fn() -> Option<Rc<RefCell<dyn URLLoader>>>,
    pub xhr: fn() -> Option<Box<dyn XMLHttpRequestTransport>>,
    pub paint: fn(&crate::MemoryAllocator, crate::StyleComponents) -> Rc<dyn PagePaint>,
    pub interaction: fn() -> InteractionModule,
}

impl Default for PageFactories {
    fn default() -> Self {
        Self {
            style: crate::StyleComponents::default,
            document: DocumentEngines::default_in,
            parser: || Rc::new(loader::DocumentParserEngine::default()),
            fetcher: loader::page_resource_fetch_engine,
            decoder: || loader::page_decode_engine(Default::default()),
            transport: || None,
            xhr: || None,
            paint: default_page_paint,
            interaction: InteractionModule::default,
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

    pub fn rendering(
        &self,
        fonts: platform::font::FontRenderSettings,
        allocator: &crate::MemoryAllocator,
    ) -> PageRendering {
        let main = self
            .compositor
            .create_main(fonts, allocator.child("PageRaster"));
        let style = (self.page.style)();
        PageRendering::new(
            (self.page.document)(allocator, style.clone()),
            (self.page.parser)(),
            (self.page.fetcher)(),
            (self.page.decoder)(),
            (self.page.transport)(),
            (self.page.xhr)(),
            Some((self.page.paint)(allocator, style)),
            Some(main),
            Some((self.page.interaction)()),
            None,
        )
    }
}

/// Factories cross threads. Each engine is created on its owning sequence,
/// then passed to the page, impl runner or display as a live instance.
#[derive(Clone, Copy, Debug)]
pub struct CompositorFactories {
    /// External windows require a layered main compositor.
    pub main: fn(
        Rc<RefCell<dyn crate::ILayerizeEngine>>,
        Arc<dyn crate::IRasterEngine>,
    ) -> Box<dyn crate::ICompositorEngine>,
    pub layerize: fn() -> Rc<RefCell<dyn crate::ILayerizeEngine>>,
    pub compositor: fn() -> Box<dyn crate::IImplCompositorEngine>,
    pub raster: main_compositor::RasterFactory,
}

impl CompositorFactories {
    pub(crate) fn create_main(
        &self,
        fonts: platform::font::FontRenderSettings,
        allocator: crate::MemoryAllocator,
    ) -> Box<dyn crate::ICompositorEngine> {
        (self.main)((self.layerize)(), (self.raster)(fonts, allocator))
    }
}

impl Default for CompositorFactories {
    fn default() -> Self {
        Self {
            main: |layerize, raster| Box::new(crate::MainCompositor::new(layerize, raster)),
            layerize: MainCompositor::default_layerizer,
            compositor: || Box::new(crate::ImplCompositorEngine::default()),
            raster: main_compositor::default_raster,
        }
    }
}

/// The Page owns the shared services. Move the initial document engines
/// together into the main frame. Later documents inherit their choices.
#[must_use]
pub struct PageRendering {
    pub initial: DocumentEngines,
    pub parser: Rc<dyn IDocumentParserEngine>,
    pub fetcher: Box<dyn IResourceFetchEngine>,
    pub decoder: Box<dyn IDecodeEngine>,
    pub transport: Option<Rc<RefCell<dyn URLLoader>>>,
    pub xhr: Option<Box<dyn XMLHttpRequestTransport>>,
    pub paint: Option<Rc<dyn PagePaint>>,
    pub compositor: Option<Box<dyn ICompositorEngine>>,
    pub interaction: Option<InteractionModule>,
    /// Shared by scripts and input. When omitted, the first event client
    /// installs the default dispatcher for the Page.
    pub document_events: Option<crate::DocumentEventEngine>,
    /// The in-process display, when an embedder supplies its own engines.
    pub synchronous: Option<crate::SynchronousEngines>,
}

/// Assemble the ordinary paint pipeline independently of the output engine.
pub fn default_page_paint(
    allocator: &crate::MemoryAllocator,
    components: crate::StyleComponents,
) -> Rc<dyn PagePaint> {
    let paint = paint::PaintEngine::default_in(allocator.child("Paint"));
    <dyn PagePaint>::with_document_image_style(paint, components)
}

/// Allocate the Page's command buffer before attaching the widget. The
/// compositor keeps this exact instance across navigation and reattachment.
pub fn default_page_compositor(
    allocator: &crate::MemoryAllocator,
    fonts: raster::FontRenderSettings,
) -> MainCompositor {
    MainCompositor::default_in(fonts, allocator.child("Raster"))
}

impl PageRendering {
    pub fn new(
        initial: DocumentEngines,
        parser: Rc<dyn IDocumentParserEngine>,
        fetcher: Box<dyn IResourceFetchEngine>,
        decoder: Box<dyn IDecodeEngine>,
        transport: Option<Rc<RefCell<dyn URLLoader>>>,
        xhr: Option<Box<dyn XMLHttpRequestTransport>>,
        paint: Option<Rc<dyn PagePaint>>,
        compositor: Option<Box<dyn ICompositorEngine>>,
        interaction: Option<InteractionModule>,
        document_events: Option<crate::DocumentEventEngine>,
    ) -> Self {
        Self {
            initial,
            parser,
            fetcher,
            decoder,
            transport,
            xhr,
            paint,
            compositor,
            interaction,
            document_events,
            synchronous: None,
        }
    }

    /// Supply the impl and display for a synchronous layered output.
    pub fn with_synchronous_engines(mut self, engines: crate::SynchronousEngines) -> Self {
        self.synchronous = Some(engines);
        self
    }

    /// Standard rendering. Pass None for a preview without widget input.
    pub fn default_in(
        allocator: &crate::MemoryAllocator,
        fonts: raster::FontRenderSettings,
        interaction: Option<InteractionModule>,
    ) -> Self {
        let compositor = default_page_compositor(allocator, fonts);
        Self::with_compositor_in(allocator, Box::new(compositor), interaction)
    }

    /// Assemble the standard document and paint engines around a live
    /// compositor supplied by the application's document sequence.
    pub fn with_compositor_in(
        allocator: &crate::MemoryAllocator,
        compositor: Box<dyn ICompositorEngine>,
        interaction: Option<InteractionModule>,
    ) -> Self {
        let components = crate::StyleComponents::default();
        Self::new(
            DocumentEngines::default_in(allocator, components.clone()),
            std::rc::Rc::new(crate::DocumentParserEngine::default()),
            crate::page_resource_fetch_engine(),
            crate::page_decode_engine(Default::default()),
            None,
            None,
            Some(default_page_paint(allocator, components)),
            Some(compositor),
            interaction,
            None,
        )
    }

    pub(in crate::page) fn validate_page(&self, scripted: bool) -> io::Result<()> {
        let interaction = self.interaction.is_some();
        self.initial.validate()?;
        if self.paint.is_some() && self.initial.layout.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "paint requires layout",
            ));
        }
        if self.compositor.is_some() && self.paint.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a compositor requires paint",
            ));
        }
        if self.synchronous.is_some()
            && self
                .compositor
                .as_ref()
                .and_then(|output| output.Layers())
                .is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "synchronous engines require a layered output",
            ));
        }
        if interaction
            && !self
                .compositor
                .as_ref()
                .is_some_and(|output| output.supports_interaction())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "interaction requires a composited Page",
            ));
        }
        if scripted && self.compositor.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "scripted Windows require a composited Page",
            ));
        }
        if self.document_events.is_some() && !interaction && !scripted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "document events require a scripted or interactive Page",
            ));
        }
        Ok(())
    }
}
