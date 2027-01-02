//! The frame inputs Layout, Style and the resource clients read, each changed
//! once by its Blink writer and sent through the engines' typed doors:
//! - the Page's environment (ChromeClient ScreenInfo, Settings, the
//!   outermost Document's FontCache), one `Arc<FrameEnvironment>` per Page
//!   fanned out to every frame (Page::SetDeviceScaleFactor, Page::
//!   SettingsChanged -> `LayoutMutation::SetFrameEnvironment`);
//! - each LocalFrameView's layout size (LocalFrameView::
//!   SetLayoutSizeInternal -> `FrameUpdate::SetLayoutSize`);
//! - the MediaValues a frame's StyleEngine and resource selection evaluate
//!   (MediaValues::Create over the frame's view and the Page's settings).
//! Layout keeps its own constraint space from these doors; nothing here
//! holds a copy of it.
use super::*;
use layout::mutation::{FrameUpdate, LayoutMutation};
use layout::values::{FrameEnvironment, PrintParams, Size, ViewportGeometry};
use super::super::local_frame::{LocalFrame, LocalFrameView};
use style::media_queries::web_preferences::PointerDeviceSettings;

/// MediaValues' frame facts (media_values.cc MediaValues::Calculate*) of the
/// frame `view` under the Page's `environment` and its color-scheme,
/// forced-colors and pointer-device settings. StyleEngine computes its
/// MediaValuesCachedData and LayoutTheme metrics from them
/// (`StyleMutation::FrameMediaChanged`, MediaValuesCachedData::FromFrame).
pub(crate) fn FrameMediaFactsFor(
    view: &LocalFrameView,
    environment: &FrameEnvironment,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
    pointer_device: PointerDeviceSettings,
) -> style::media_queries::FrameMediaFacts {
    let mut facts = MediaFactsForLayoutSize(
        view.print_params.get().map_or_else(|| view.LayoutSize(), |p| p.default_page_size),
        view.LayoutViewport(),
        environment,
        preferred_color_scheme,
        forced_colors,
        pointer_device,
    );
    facts.safe_area = view.safe_area.get();
    facts.print_initial_containing_block = view.print_initial_containing_block.get();
    facts
}

/// `FrameMediaFactsFor` over a layout size and viewport geometry that no
/// LocalFrameView holds (a fixed-size staging frame).
pub(crate) fn MediaFactsForLayoutSize(
    size: Size,
    viewport: Option<ViewportGeometry>,
    environment: &FrameEnvironment,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
    pointer_device: PointerDeviceSettings,
) -> style::media_queries::FrameMediaFacts {
    let scrollbar_theme = environment.scrollbar_theme.as_ref();
    style::media_queries::FrameMediaFacts {
        viewport_width: size.width,
        screen_info: environment.screen_info,
        safe_area: None,
        viewport_height: size.height,
        print_initial_containing_block: None,
        // LocalFrame::DevicePixelRatio multiplies the screen scale by
        // LayoutZoomFactor; the environment stores that product.
        device_pixel_ratio: environment.device_pixel_ratio as f32,
        layout_zoom_factor: environment.layout_zoom_factor as f32,
        printing: environment.printing,
        preferred_color_scheme,
        forced_colors,
        prefers_reduced_motion: environment.prefers_reduced_motion,
        pointer_device,
        scrollbar_theme_auto_thickness: scrollbar_theme.map_or(0, |theme| theme.auto_thickness),
        scrollbar_theme_thin_thickness: scrollbar_theme.map_or(0, |theme| theme.thin_thickness),
        scrollbar_theme_uses_overlay_scrollbars: scrollbar_theme
            .is_some_and(|theme| theme.uses_overlay_scrollbars),
        visual_viewport_supplies_scrollbars: viewport
            .is_some_and(|viewport| viewport.visual_viewport_supplies_scrollbars),
        hide_scrollbars: viewport.is_some_and(|viewport| viewport.hide_scrollbars),
        // LayoutThemeDefault::ClampedMenuListArrowPaddingSize
        // (layout_theme_default.cc:91-121): the web theme's scrollbar
        // up-arrow width; 0 when the theme has no such part.
        scrollbar_up_arrow_width_dip: environment
            .control_theme
            .scrollbar_up_arrow
            .map_or(0, |size| size.width),
        // The Page's ColorProvider (Page::UpdateColorProviders from the
        // renderer color maps) maps these onto the CSS system colors.
        native_system_colors: environment.native_system_colors,
        theme: environment.theme,
    }
}

/// The Page's environment (Page::GetSettings, ChromeClient::GetScreenInfo and
/// the outermost Document's FontCache), shared by every frame.
impl PageState {
    /// The Page's current environment; every frame's Layout holds the same
    /// `Arc`.
    pub(crate) fn FrameEnvironment(&self) -> Arc<FrameEnvironment> {
        self.frame_environment.borrow().clone()
    }
    /// Page::SetDeviceScaleFactor / Page::SettingsChanged (page.cc): the
    /// Page's environment becomes `environment` and reaches every local
    /// frame's Layout and resource catalog; each frame whose layout it
    /// changed schedules its own update.
    pub(crate) fn SetFrameEnvironment(&self, environment: Arc<FrameEnvironment>) {
        if Arc::ptr_eq(&*self.frame_environment.borrow(), &environment) {
            return;
        }
        *self.frame_environment.borrow_mut() = environment.clone();
        for frame in self.MainFrame().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                let invalidation = frame.ApplyFrameEnvironment(&doc, &environment);
                frame.ApplyInvalidation(invalidation);
            }
        }
    }
    /// The Page's environment with `update` applied, sent as one new value.
    pub(crate) fn UpdateFrameEnvironment(&self, update: impl FnOnce(&mut FrameEnvironment)) {
        let mut environment = (*self.FrameEnvironment()).clone();
        update(&mut environment);
        self.SetFrameEnvironment(Arc::new(environment));
    }
    /// The Page's environment as `doc` reads it: its FontCache is the one
    /// the Document's CSSFontSelector was created over (StyleEngine::
    /// StyleEngine; a new outermost Document creates its own before it
    /// commits, style_engine.cc:251-286).
    pub(crate) fn EnvironmentForDocument(&self, doc: &DocumentEngines) -> Arc<FrameEnvironment> {
        let page = self.FrameEnvironment();
        let Some(style) = &doc.style else { return page };
        let style = style.borrow();
        let Some(engine) = style.Query().FontEngine() else {
            return page;
        };
        if page
            .font_engine
            .as_ref()
            .is_some_and(|current| current.ptr_eq(engine))
        {
            return page;
        }
        Arc::new(FrameEnvironment {
            font_engine: Some(engine.clone()),
            font_queries: engine.with_mut(|engine| engine.Query().QueryCollector()),
            ..(*page).clone()
        })
    }
}

impl LocalFrame {
    /// The Page's environment reaches this Document: its Layout (which
    /// rejects the same `Arc` and reads the FontCache's resolved faces,
    /// FontCache's catalog) and its resource catalog.
    pub(crate) fn ApplyFrameEnvironment(
        &self,
        doc: &DocumentEngines,
        environment: &Arc<FrameEnvironment>,
    ) -> foundation::LifecycleInvalidation {
        if let Some(resources) = doc.Resources() {
            resources.SetFrameEnvironment(environment);
        }
        // A Document whose arena is lent up the stack (its parser) keeps the
        // environment it took when it was prepared (LocalFrame::
        // PrepareDocument); a commit's FontCache handoff is the only change
        // that can arrive then, and that Document already reads it.
        let Ok(owner) = doc.document.Cell().try_borrow() else {
            return foundation::LifecycleInvalidation::NONE;
        };
        let Some(engine) = &doc.layout else { return foundation::LifecycleInvalidation::NONE };
        let mut engine = engine.borrow_mut();
        let document = owner.GetDocument();
        let invalidation = engine.UpdateFrame(FrameUpdate::Input(
            document, LayoutMutation::SetFrameEnvironment(environment.clone()),
        ));
        invalidation | engine.UpdateFrame(FrameUpdate::Input(document, LayoutMutation::FontCatalogChanged))
    }

    /// Forward a change to the installed Layout. Only a change in CSS layout
    /// size can enqueue a resize event, including when the viewport also changes.
    pub(crate) fn SetLayoutSize(&self, size: Size, viewport: Option<ViewportGeometry>) -> bool {
        let view = self.View();
        let size_changed = view.LayoutSize() != size;
        if !view.SetLayoutSizeInternal(size, viewport) {
            return false;
        }
        // The widget sets the initial size before installing the first document.
        let Some(doc) = self.CurrentDocument() else { return true };
        let Some(engine) = &doc.layout else { return true };
        engine.borrow_mut().UpdateFrame(view.LayoutSizeUpdate());
        // Document::LayoutViewportWasResized (core/dom/document.cc:5717-5745).
        // Establishing the initial layout size must not fire a resize.
        if size_changed {
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            if self.DidFirstLayout()
                || document.LoadEventProgress() == dom::document_parser_lifecycle::DocumentLoadEventProgress::InProgress
                || document.IsLoadCompleted()
            {
                if let Some(window) = doc.Window() {
                    window.EnqueueResizeEvent();
                }
            }
        }
        true
    }
    /// LocalFrameView::Resize -> SetLayoutSizeInternal for the local root's
    /// widget-sized view (WebFrameWidgetImpl::Resize): the viewport geometry
    /// keeps its facts and takes the size rounded to whole pixels; a changed
    /// initial containing block invalidates geometry
    /// (Document::LayoutViewportWasResized, core/dom/document.cc). Every
    /// resize re-resolves style and layout; image sources are re-selected
    /// only when the size changed.
    pub(crate) fn ResizeLayoutViewport(&self, size: Size) -> foundation::LifecycleInvalidation {
        if !size.width.is_finite()
            || !size.height.is_finite()
            || size.width <= 0.0
            || size.height <= 0.0
        {
            dom::error::invalid_argument("viewport size must be positive");
        }
        let viewport = self.View().LayoutViewport().map(|mut viewport| {
            viewport.size.width = size.width.round() as i32;
            viewport.size.height = size.height.round() as i32;
            viewport
        });
        let changed = self.SetLayoutSize(size, viewport);
        if changed {
            if let Some(doc) = self.CurrentDocument() {
                doc.document.borrow_mut().InvalidateLayoutGeometry();
            }
        }
        foundation::LifecycleInvalidation {
            style: true,
            layout: true,
            image_sources: changed,
            ..foundation::LifecycleInvalidation::NONE
        }
    }
}

impl LocalFrame {
    /// StyleEngine::MediaQueryAffectingValueChanged with this frame's media
    /// facts (Document::MediaQueryAffectingValueChanged, core/dom/
    /// document.cc:1204-1211): the frame's LayoutTheme and MediaValues under
    /// the Page's color-scheme and forced-colors preferences. The Document's
    /// own CSSFontSelector is kept (its StyleEngine created it).
    pub(crate) fn ApplyFrameMediaFacts(&self, environment: &crate::page::frame_api::FrameStyleEnvironment) {
        let Some(doc) = self.CurrentDocument() else { return };
        let Some(style) = &doc.style else { return };
        let facts = FrameMediaFactsFor(
            self.View(),
            &environment.frame_environment,
            environment.preferred_color_scheme,
            environment.forced_colors,
            environment.pointer_device,
        );
        let invalidation = style.borrow_mut().UpdateFrame(
            style::mutation::StyleFrameUpdate::FrameMediaChanged(&facts),
        );
        // The frame's next style update recalcs.
        if invalidation.style {
            doc.document.borrow().GetDocument().Lifecycle().ScheduleVisualUpdate();
        }
    }

    /// MediaValues' facts for this Document's frame view under `page`'s
    /// environment and media settings.
    pub(crate) fn MediaFacts(&self, page: &PageState) -> style::media_queries::FrameMediaFacts {
        FrameMediaFactsFor(
            self.View(),
            &page.FrameEnvironment(),
            page.settings.preferred_color_scheme.get(),
            page.settings.forced_colors.get(),
            page.settings.pointer_device.get(),
        )
    }
}

impl DocumentEngines {
    /// The FontCache this Document's CSSFontSelector asks (its own for the
    /// outermost Document, the outermost Document's for a child).
    pub(crate) fn FontEngine(&self) -> Option<font_engine::FontEngineHandle> {
        self.style.as_ref()?.borrow().Query().FontEngine().cloned()
    }
}

impl LocalFrame {
    /// MediaValues::Create for this frame (media_values.cc): its
    /// LocalFrameView's facts under the Page's environment and media
    /// settings. None for a detached frame.
    pub(crate) fn MediaValues(&self) -> Option<style::media_queries::MediaValuesCachedData> {
        let page = self.Page()?;
        Some(style::media_queries::MediaValuesCachedData::FromFrame(&self.MediaFacts(&page)))
    }
}

impl Page {
    /// Select the default sheet in CSS pixels for source-size printing.
    /// Author page boxes may override the size on individual pages.
    /// None ends pagination and restores the current screen viewport.
    /// Blink core/frame/local_frame.cc:1570-1668. All local frames use
    /// print media, but only the printed root is fitted to pages.
    pub fn SetPrintPageArea(&mut self, area: Option<Size>) -> io::Result<()> {
        self.SetPrintParams(area.map(PrintParams::new))
    }

    /// Set the printed root's sheet and printable rectangle together.
    /// All coordinates are relative to the default sheet in CSS pixels.
    pub fn SetPrintParams(&mut self, params: Option<PrintParams>) -> io::Result<()> {
        let doc = self.MainDocument();
        let Some(layout) = &doc.layout else {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "Page has no layout engine"));
        };
        if let Some(print) = params {
            let size = print.default_page_size;
            if [size.width, size.height].into_iter().any(|pixels| {
                !pixels.is_finite() || pixels < 1. || pixels > foundation::LayoutUnit::Max().ToDouble()
            }) || print.printable_area.IsEmpty()
                || !PrintParams::new(size).printable_area.Contains(&print.printable_area)
            {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid print page area"));
            }
            super::super::nup::NupParameters::new(print)?;
        }
        let frame = self.state.MainFrame();
        let view = frame.View();
        if view.print_params.replace(params) == params {
            return Ok(());
        }
        view.print_initial_containing_block.set(None);
        if params.is_none() {
            doc.document.Apply(document::DocumentInput::PageImageSources(Vec::new()));
        }
        let invalidation = layout.borrow_mut().UpdateFrame(FrameUpdate::SetPrintParams(params));
        frame.ApplyInvalidation(invalidation);
        if self.state.FrameEnvironment().printing != params.is_some() {
            self.state.UpdateFrameEnvironment(|env| env.printing = params.is_some());
        }
        self.state.MediaQueryAffectingValueChangedForLocalSubtree();
        self.state.MainFrame().InvalidatePaint();
        self.state.ScheduleVisualUpdate();
        Ok(())
    }
}
