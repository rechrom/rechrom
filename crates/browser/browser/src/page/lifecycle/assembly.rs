//! The Page composition root. Install page-wide services once and recreate
//! document-bound engines on every commit, including child frames.
use super::super::*;
use super::local_frame::{LocalFrame, LocalFrameView};

/// Parsing without a live Page uses the same DocumentEngine.
pub fn parse_html(html: &str) -> DocumentEngine {
    DocumentEngine::FromDOM(html_parser::html_parser::ParseHTML(html))
}

/// One loader service per Page. The transport is shared by the Page's
/// ResourceFetcher. Each LocalFrame owns its navigation and commit state.
pub trait PageLoader {
    fn transport(self: Rc<Self>) -> Option<Rc<RefCell<dyn loader::network::URLLoader>>> {
        None
    }
    /// The selected decoder and its document images live on the Page.
    /// New Documents retain this instance through ResourceFetchContext.
    fn decoder(
        &self,
        services: loader::fetch::decode::DecodeServices,
    ) -> Rc<dyn loader::fetch::decode::IDecodeEngine> {
        loader::fetch::decode::default_decode_engine(services)
    }

    /// Called once before the initial Document and frame loader attach.
    /// Later Documents use the selected engine's ForDocument.
    fn fetcher(&self, context: ResourceFetchContext) -> Rc<dyn IResourceFetchEngine> {
        loader::fetch::default_resource_fetch_engine(context)
    }
    fn attach(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn loader::LocalFrameClient>,
    ) -> Rc<dyn loader::IFrameLoaderEngine> {
        loader::FrameLoader::Init(fetcher, owner, client)
    }
}

pub struct BrowserLoader;
impl PageLoader for BrowserLoader {}

impl<T: loader::network::URLLoader + 'static> PageLoader for RefCell<T> {
    fn transport(self: Rc<Self>) -> Option<Rc<RefCell<dyn loader::network::URLLoader>>> {
        Some(self)
    }
}

/// Page::new installs these instances in the initial main frame. Document,
/// style and layout move to FrameDocument. Paint and output live on the Page.
#[must_use]
pub struct PageRendering {
    pub document: Rc<dyn document::engine::IDocumentEngine>,
    pub loader: Rc<dyn PageLoader>,
    pub style: Option<Rc<dyn PageStyle>>,
    pub layout: Option<Rc<dyn PageLayout>>,
    pub paint: Option<Rc<dyn PagePaint>>,
    pub compositor: Option<Box<dyn ICompositorEngine>>,
}

impl PageRendering {
    /// Full browser engines. Hosts can also pass their own instances directly.
    pub fn new(allocator: &crate::MemoryAllocator) -> Self {
        MainCompositor::default().into_rendering(allocator)
    }
}

impl MainCompositor {
    /// Assemble the standard document engines around this output instance.
    pub fn into_rendering(self, allocator: &crate::MemoryAllocator) -> PageRendering {
        let document = Rc::new(DocumentEngine::FromDOM(
            DOM::new_in(allocator.child("DOM")).WithoutEditingMutationQueue(),
        ));
        let style = style::StyleEngine::new(&document.borrow());
        let layout =
            layout::LayoutEngine::new_in(&crate::CreateLayoutRegistry(), allocator.child("Layout"));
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
        PageRendering {
            document,
            loader: Rc::new(BrowserLoader),
            style: Some(Rc::new(RefCell::new(style))),
            layout: Some(Rc::new(RefCell::new(layout))),
            paint: Some(Rc::new(RefCell::new(paint))),
            compositor: Some(Box::new(self)),
        }
    }
}

impl PageRendering {
    pub(in crate::page) fn validate_page(
        &self,
        interaction: bool,
        scripted: bool,
    ) -> io::Result<()> {
        if let Some(style) = &self.style {
            let owner = self.document.borrow();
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
        if self.layout.is_some() && self.style.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "layout requires style",
            ));
        }
        if self.paint.is_some() && self.layout.is_none() {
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

/// An owned, borrow-checked style backend. Implement IStyleEngine on the
/// instance, then pass Rc::new(RefCell::new(instance)) in PageRendering.
#[allow(private_bounds)]
pub trait PageStyle: FrameStyle {
    fn for_document(&self, owner: &DOM) -> Rc<dyn PageStyle>;
}

impl<T: style::queries::IStyleEngine> PageStyle for RefCell<T> {
    fn for_document(&self, owner: &DOM) -> Rc<dyn PageStyle> {
        Rc::new(RefCell::new(self.borrow().for_document(owner)))
    }
}

pub(in crate::page) trait FrameStyle {
    fn Attach(
        &self,
        page: &PageState,
        document: &Rc<dyn document::engine::IDocumentEngine>,
        view: &LocalFrameView,
        main: bool,
    );
    fn style(&self) -> &RefCell<dyn style::queries::IStyleEngine>;
    fn Update(&self, page: &PageState, frame: &LocalFrame, doc: &FrameDocument);
    fn LoadResources(
        &self,
        doc: &Rc<FrameDocument>,
        allowance: usize,
        rendering_opportunity: bool,
        drain: bool,
    ) -> io::Result<usize>;
    fn MediaChanged(
        &self,
        document: &Rc<dyn document::engine::IDocumentEngine>,
        facts: &style::media_queries::FrameMediaFacts,
    ) -> foundation::LifecycleInvalidation;
    fn Detach(&self, document: &Rc<dyn document::engine::IDocumentEngine>);
}

impl<T: style::queries::IStyleEngine> FrameStyle for RefCell<T> {
    fn Attach(
        &self,
        page: &PageState,
        document: &Rc<dyn document::engine::IDocumentEngine>,
        view: &LocalFrameView,
        main: bool,
    ) {
        let mut style = self.borrow_mut();
        if style.Query().FontEngine().is_none() {
            let fonts = if main {
                Some(CreateFontEngine(page))
            } else {
                page.FrameEnvironment().font_engine.clone()
            };
            if let Some(fonts) = fonts {
                let _ = style.Apply(
                    &mut document.borrow_mut(),
                    style::mutation::StyleMutation::AttachFontEngine(fonts),
                );
            }
        }
        if !main {
            let facts = crate::page::lifecycle::FrameMediaFactsFor(
                view,
                &page.FrameEnvironment(),
                page.settings.preferred_color_scheme.get(),
                page.settings.forced_colors.get(),
                page.settings.pointer_device.get(),
            );
            let _ = style.Apply(
                &mut document.borrow_mut(),
                style::mutation::StyleMutation::FrameMediaChanged(&facts),
            );
        }
    }
    fn style(&self) -> &RefCell<dyn style::queries::IStyleEngine> {
        self
    }
    fn Update(&self, page: &PageState, frame: &LocalFrame, doc: &FrameDocument) {
        page.ResolveFrameStyle(frame, doc);
    }
    fn LoadResources(
        &self,
        doc: &Rc<FrameDocument>,
        allowance: usize,
        rendering_opportunity: bool,
        drain: bool,
    ) -> io::Result<usize> {
        doc.LoadStyleResources(allowance, rendering_opportunity, drain)
    }
    fn MediaChanged(
        &self,
        document: &Rc<dyn document::engine::IDocumentEngine>,
        facts: &style::media_queries::FrameMediaFacts,
    ) -> foundation::LifecycleInvalidation {
        self.borrow_mut().Apply(
            &mut document.borrow_mut(),
            style::mutation::StyleMutation::FrameMediaChanged(facts),
        )
    }
    fn Detach(&self, document: &Rc<dyn document::engine::IDocumentEngine>) {
        let _ = self.borrow_mut().Apply(
            &mut document.borrow_mut(),
            style::mutation::StyleMutation::Detach,
        );
    }
}

impl FrameDocument {
    /// Only for paths whose registration requires style (layout and Windows).
    pub(in crate::page) fn Style(&self) -> &RefCell<dyn style::queries::IStyleEngine> {
        self.style
            .as_ref()
            .expect("this lifecycle requires style")
            .style()
    }
}

impl Page {
    /// Bring the current document's style up to date without forcing geometry.
    pub fn UpdateStyle(&mut self) -> io::Result<()> {
        self.RequireStyle()?;
        self.state
            .UpdateStyleAndLayoutTree(self.state.FrameTree().root);
        Ok(())
    }

    pub(in crate::page) fn RequireStyle(&self) -> io::Result<()> {
        if !self.HasStyle() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Page has no style engine",
            ));
        }
        Ok(())
    }
    pub fn HasStyle(&self) -> bool {
        self.state.has_style
    }
}

impl PageState {
    pub(crate) fn UpdateFrameStyle(&self, frame: &LocalFrame, doc: &FrameDocument) {
        if let Some(style) = &doc.style {
            style.Update(self, frame, doc);
        }
    }
}

// StyleEngine::StyleEngine creates the outermost CSSFontSelector over
// a fresh FontCache session. Child frames share it (style_engine.cc:251-286).
fn CreateFontEngine(page: &PageState) -> font_engine::FontEngineHandle {
    let environment = page.FrameEnvironment();
    // The platform provider's context (FontCache::Invalidate advances
    // both together); the replaced Document's FontEngine holds it.
    let font_context = environment
        .font_engine
        .as_ref()
        .map(|engine| engine.with_mut(|engine| engine.Query().ContextVersion()))
        .unwrap_or_default();
    let mut font_engine =
        font_engine::FontEngine::new(font_context, environment.font_components.clone());
    font_engine
        .Apply(
            font_engine::mutation::FontMutation::DeviceScaleFactorChanged(
                (environment.device_pixel_ratio
                    / environment.layout_zoom_factor.max(f64::MIN_POSITIVE)) as f32,
            ),
        )
        .expect("device scale factor mutation");
    font_engine
        .Apply(font_engine::mutation::FontMutation::SetFaces(
            page.platform_fonts.iter().cloned().collect(),
        ))
        .expect("initial font catalog mutation");
    font_engine
        .Apply(font_engine::mutation::FontMutation::SystemSettingsChanged(
            page.font_settings.clone(),
        ))
        .expect("system font settings mutation");
    font_engine
        .Apply(font_engine::mutation::FontMutation::BindQueryCollector(
            Some(font_engine::system::FontQueryCollector::default()),
        ))
        .expect("query collector binding");
    font_engine::FontEngineHandle::new(font_engine)
}
