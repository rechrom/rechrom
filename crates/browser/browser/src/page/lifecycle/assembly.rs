//! Style backend and attachment to a live frame.
use super::super::*;
use super::local_frame::LocalFrameView;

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
        let mut style = engine.borrow_mut();
        style.UpdateTree(style::mutation::StyleTreeUpdate::Attach(document.arena()));
        if style.Query().FontEngine().is_none() {
            let fonts = if main {
                Some(CreateFontEngine(self))
            } else {
                self.FrameEnvironment().font_engine.clone()
            };
            if let Some(fonts) = fonts {
                let _ = style.UpdateFrame(
                    style::mutation::StyleFrameUpdate::AttachFontEngine(fonts),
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
            let _ = style.UpdateFrame(
                style::mutation::StyleFrameUpdate::FrameMediaChanged(&facts),
            );
        }
    }
}

impl DocumentEngines {
    pub(in crate::page) fn EnsureComputedStyle(&self, element: dom::Element) -> Result<(), style::DocumentStyleError> {
        let mut result = Err(style::DocumentStyleError::DetachedDocument);
        self.Style().borrow_mut().UpdateTree(style::mutation::StyleTreeUpdate::EnsureElement {
            element, result: &mut result,
        });
        result
    }

    /// Only for paths whose registration requires style (layout and Windows).
    pub(in crate::page) fn Style(&self) -> &RefCell<dyn style::queries::IStyleEngine> {
        self.style
            .as_ref()
            .expect("this lifecycle requires style")
            .as_ref()
    }
}

impl Page {
    /// Bring the current document's style up to date without forcing geometry.
    pub fn UpdateStyle(&mut self) -> io::Result<()> {
        self.RequireStyle()?;
        self.state
            .UpdateStyleAndLayoutTree(self.state.MainFrame().state.Identity());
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
        self.state.MainFrame().style.borrow().is_some()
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
