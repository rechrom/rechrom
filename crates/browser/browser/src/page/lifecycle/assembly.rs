//! Style backend and attachment to a live frame.
use super::super::*;
use super::local_frame::{LocalFrame, LocalFrameView};

/// Parsing without a live Page uses the same DocumentEngine.
pub fn parse_html(html: &str) -> DocumentEngine {
    DocumentEngine::new(
        Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(html))),
        crate::DocumentComponents::default(),
    )
}

impl PageState {
    pub(in crate::page) fn AttachStyle(
        &self,
        engines: &DocumentEngines,
        view: &LocalFrameView,
        main: bool,
    ) {
        let Some(engine) = &engines.style else { return };
        let document = &engines.document;
        let mut style = engine.style().borrow_mut();
        if style.Query().FontEngine().is_none() {
            let fonts = if main {
                Some(CreateFontEngine(self))
            } else {
                self.FrameEnvironment().font_engine.clone()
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
                &self.FrameEnvironment(),
                self.settings.preferred_color_scheme.get(),
                self.settings.forced_colors.get(),
                self.settings.pointer_device.get(),
            );
            let _ = style.Apply(
                &mut document.borrow_mut(),
                style::mutation::StyleMutation::FrameMediaChanged(&facts),
            );
        }
    }
}

impl FrameDocument {
    /// Only for paths whose registration requires style (layout and Windows).
    pub(in crate::page) fn Style(&self) -> &RefCell<dyn style::queries::IStyleEngine> {
        self.engines.style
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
        self.MainDocument().engines.style.is_some()
    }
}

impl PageState {
    pub(crate) fn UpdateFrameStyle(&self, frame: &LocalFrame, doc: &FrameDocument) {
        if doc.engines.style.is_some() {
            self.ResolveFrameStyle(frame, doc);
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
