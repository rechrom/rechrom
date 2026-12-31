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
}

/// Assemble the ordinary paint pipeline independently of the output engine.
pub fn default_page_paint(
    allocator: &crate::MemoryAllocator,
    components: crate::StyleComponents,
) -> Rc<dyn PagePaint> {
    let paint_allocator = allocator.child("Paint");
    use paint::registry::pre_paint::{CullRectUpdater, PaintInvalidator, PaintPropertyTreeBuilder};
    let pre_paint = paint::registry::PrePaintEngine::new(
        paint_allocator.child("PrePaint"),
        Box::new(PaintPropertyTreeBuilder),
        Box::new(PaintInvalidator::default()),
        Box::new(CullRectUpdater),
    );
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
        None,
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
        }
    }

    /// Standard rendering. Pass None for a preview without widget input.
    pub fn default_in(
        allocator: &crate::MemoryAllocator,
        fonts: raster::FontRenderSettings,
        interaction: Option<InteractionModule>,
    ) -> Self {
        let components = crate::StyleComponents::default();
        Self::new(
            DocumentEngines::default_in(allocator, components.clone()),
            Box::new(BrowserLoader::default()),
            Some(default_page_paint(allocator, components)),
            Some(Box::new(default_page_compositor(allocator, fonts))),
            interaction,
        )
    }

    pub(in crate::page) fn validate_page(&self, scripted: bool) -> io::Result<()> {
        let interaction = self.interaction.is_some();
        if let Some(style) = &self.initial.style {
            let owner = self.initial.document.borrow();
            if !style
                .style()
                .borrow()
                .Query()
                .BelongsTo(owner.GetDocument())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "StyleEngine must belong to the initial Document",
                ));
            }
        }
        if self.initial.layout.is_some() && self.initial.style.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "layout requires style",
            ));
        }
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
