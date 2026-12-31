//! Assemble Page-wide services once and transfer the initial document
//! engines to the main frame. LocalFrame installs later documents.
use super::*;

pub use loader::{BrowserLoader, IPageLoaderEngine as PageLoader};

/// The Page owns the shared services. Move the initial document engines
/// together into the main frame. Later documents inherit their choices.
#[must_use]
pub struct PageRendering {
    pub initial: DocumentEngines,
    pub loader: Box<dyn PageLoader>,
    pub paint: Option<Rc<dyn PagePaint>>,
    pub compositor: Option<Box<dyn ICompositorEngine>>,
    pub interaction: Option<InteractionModule>,
    /// The in-process display, when an embedder supplies its own engines.
    pub synchronous: Option<crate::SynchronousEngines>,
}

/// Assemble the ordinary paint pipeline independently of the output engine.
pub fn default_page_paint(
    allocator: &crate::MemoryAllocator,
    components: crate::StyleComponents,
) -> Rc<dyn PagePaint> {
    let paint_allocator = allocator.child("Paint");
    let pre_paint = paint::registry::PrePaintEngine::default_in(paint_allocator.child("PrePaint"));
    let paint = paint::PaintEngine::new(
        paint_allocator,
        Box::new(pre_paint),
        Box::new(paint::registry::PaintLayerPainter),
        paint::registry::Full(),
    );
    <dyn PagePaint>::with_document_image_style(paint, components)
}

/// Allocate the Page's command buffer before attaching the widget. The
/// compositor keeps this exact instance across navigation and reattachment.
pub fn default_page_compositor(
    allocator: &crate::MemoryAllocator,
    fonts: raster::FontRenderSettings,
) -> MainCompositor {
    let raster = NewPageRasterEngine(raster::default_raster_components(fonts), allocator.child("Raster"));
    MainCompositor::new(
        Rc::new(RefCell::new(crate::LayerizeEngine::default())),
        raster,
    )
}

impl PageRendering {
    pub fn new(
        initial: DocumentEngines,
        loader: Box<dyn PageLoader>,
        paint: Option<Rc<dyn PagePaint>>,
        compositor: Option<Box<dyn ICompositorEngine>>,
        interaction: Option<InteractionModule>,
    ) -> Self {
        Self {
            initial,
            loader,
            paint,
            compositor,
            interaction,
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
            Box::new(BrowserLoader::default()),
            Some(default_page_paint(allocator, components)),
            Some(compositor),
            interaction,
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
            && self.compositor.as_ref().and_then(|output| output.Layers()).is_none()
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
        if !interaction && scripted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "scripted Windows require an interaction module",
            ));
        }
        Ok(())
    }
}
