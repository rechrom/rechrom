//! The frame inputs Layout, Style and the resource clients read, each changed
//! once by its Blink writer and sent through the engines' typed doors:
//! - the Page's environment (ChromeClient ScreenInfo, Settings, the
//!   outermost Document's FontCache), one `Arc<FrameEnvironment>` per Page
//!   fanned out to every frame (Page::SetDeviceScaleFactor, Page::
//!   SettingsChanged -> `LayoutMutation::SetFrameEnvironment`);
//! - each LocalFrameView's layout size (LocalFrameView::
//!   SetLayoutSizeInternal -> `LayoutMutation::SetLayoutSize`);
//! - the MediaValues a frame's StyleEngine and resource selection evaluate
//!   (MediaValues::Create over the frame's view and the Page's settings).
//! Layout keeps its own constraint space from these doors; nothing here
//! holds a copy of it.
use super::*;
use layout::mutation::LayoutMutation;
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
        view.print_params.get().map_or_else(|| view.layout_size.get(), |p| p.default_page_size),
        view.layout_viewport.get(),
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
        for frame in self.FrameTree().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                let invalidation = doc.ApplyFrameEnvironment(&environment);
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
    pub(crate) fn EnvironmentForDocument(&self, doc: &FrameDocument) -> Arc<FrameEnvironment> {
        let page = self.FrameEnvironment();
        let Some(style) = &doc.engines.style else { return page };
        let style = style.style().borrow();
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

impl FrameDocument {
    /// The Page's environment reaches this Document: its Layout (which
    /// rejects the same `Arc` and reads the FontCache's resolved faces,
    /// FontCache's catalog) and its resource catalog.
    pub(crate) fn ApplyFrameEnvironment(
        &self,
        environment: &Arc<FrameEnvironment>,
    ) -> foundation::LifecycleInvalidation {
        if let Some(resources) = self.Resources() {
            resources.SetFrameEnvironment(environment);
        }
        // A Document whose arena is lent up the stack (its parser) keeps the
        // environment it took when it was prepared (LocalFrame::
        // PrepareDocument); a commit's FontCache handoff is the only change
        // that can arrive then, and that Document already reads it.
        let Ok(owner) = self.engines.document.Cell().try_borrow() else {
            return foundation::LifecycleInvalidation::NONE;
        };
        let Some(engine) = &self.engines.layout else { return foundation::LifecycleInvalidation::NONE };
        let invalidation = engine.Apply(
            &owner,
            LayoutMutation::SetFrameEnvironment(environment.clone()),
        );
        invalidation | engine.Apply(&owner, LayoutMutation::FontCatalogChanged)
    }
    /// LocalFrameView::SetLayoutSizeInternal (core/frame/local_frame_view.cc:
    /// 4075-4085) for this Document's view: the layout size and viewport
    /// geometry reach Layout (`LayoutMutation::SetLayoutSize`, rejected when
    /// unchanged). Returns whether the size changed (Blink then marks the
    /// LayoutView for layout).
    pub(crate) fn SetLayoutSize(&self, size: Size, viewport: Option<ViewportGeometry>) -> bool {
        let size_changed = self.view.layout_size.replace(size) != size;
        let viewport_changed = self.view.layout_viewport.replace(viewport) != viewport;
        let Some(engine) = &self.engines.layout else { return size_changed || viewport_changed };
        let owner = self.engines.document.borrow();
        engine.Apply(
            &owner,
            LayoutMutation::SetLayoutSize {
                available_size: size,
                viewport,
            },
        );
        // Document::LayoutViewportWasResized (core/dom/document.cc:5717-5745).
        // Establishing the initial layout size must not fire a resize.
        if size_changed {
            let document = owner.GetDocument();
            if self.view.DidFirstLayout()
                || document.LoadEventProgress() == dom::document_parser_lifecycle::DocumentLoadEventProgress::InProgress
                || document.IsLoadCompleted()
            {
                if let Some(window) = self.Window() {
                    window.EnqueueResizeEvent();
                }
            }
        }
        size_changed || viewport_changed
    }
    /// The view's current layout size reaches a new Document's Layout
    /// (the LocalFrameView survives its frame's Documents).
    pub(crate) fn AdoptViewLayoutSize(&self) {
        // A new document starts from the sheet, even when the previous
        // document's first page had margins.
        self.view.print_initial_containing_block.set(None);
        let size = self.view.layout_size.get();
        let viewport = self.view.layout_viewport.get();
        self.SetLayoutSize(size, viewport);
        if let (Some(params), Some(layout)) = (self.view.print_params.get(), &self.engines.layout) {
            layout.Apply(
                &self.engines.document.borrow(),
                LayoutMutation::SetPrintParams(Some(params)),
            );
        }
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
        let viewport = self.view.layout_viewport.get().map(|mut viewport| {
            viewport.size.width = size.width.round() as i32;
            viewport.size.height = size.height.round() as i32;
            viewport
        });
        let changed = self.SetLayoutSize(size, viewport);
        if changed {
            self.engines.document.borrow_mut().InvalidateLayoutGeometry();
        }
        foundation::LifecycleInvalidation {
            style: true,
            layout: true,
            image_sources: changed,
            ..foundation::LifecycleInvalidation::NONE
        }
    }
    /// MediaValues' facts for this Document's frame view under `page`'s
    /// environment and media settings.
    pub(crate) fn MediaFacts(&self, page: &PageState) -> style::media_queries::FrameMediaFacts {
        FrameMediaFactsFor(
            &self.view,
            &page.FrameEnvironment(),
            page.settings.preferred_color_scheme.get(),
            page.settings.forced_colors.get(),
            page.settings.pointer_device.get(),
        )
    }
    /// The FontCache this Document's CSSFontSelector asks (its own for the
    /// outermost Document, the outermost Document's for a child).
    pub(crate) fn FontEngine(&self) -> Option<font_engine::FontEngineHandle> {
        self.engines.style.as_ref()?.style().borrow().Query().FontEngine().cloned()
    }
}

impl LocalFrame {
    /// MediaValues::Create for this frame (media_values.cc): its
    /// LocalFrameView's facts under the Page's environment and media
    /// settings. None for a detached frame.
    pub(crate) fn MediaValues(&self) -> Option<style::media_queries::MediaValuesCachedData> {
        let page = self.Page()?;
        Some(style::media_queries::MediaValuesCachedData::FromFrame(&FrameMediaFactsFor(
            &self.View(),
            &page.FrameEnvironment(),
            page.settings.preferred_color_scheme.get(),
            page.settings.forced_colors.get(),
            page.settings.pointer_device.get(),
        )))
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
        let Some(layout) = &doc.engines.layout else {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "Page has no layout engine"));
        };
        if let Some(print) = params {
            let size = print.default_page_size;
            if [size.width, size.height].into_iter().any(|pixels| {
                !pixels.is_finite() || pixels < 1. || pixels > foundation::LayoutUnit::Max().ToDouble()
            }) || print.pages_per_sheet == 0
                || print.printable_area.IsEmpty()
                || !PrintParams::new(size).printable_area.Contains(&print.printable_area)
            {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid print page area"));
            }
        }
        if doc.view.print_params.replace(params) == params {
            return Ok(());
        }
        doc.view.print_initial_containing_block.set(None);
        if params.is_none() {
            doc.engines.document.Apply(document::DocumentInput::PageImageSources(Vec::new()));
        }
        let invalidation = layout.Apply(
            &doc.engines.document.borrow(),
            LayoutMutation::SetPrintParams(params),
        );
        self.state.MainFrame().ApplyInvalidation(invalidation);
        if self.state.FrameEnvironment().printing != params.is_some() {
            self.state.UpdateFrameEnvironment(|env| env.printing = params.is_some());
        }
        self.state.MediaQueryAffectingValueChangedForLocalSubtree();
        self.state.MainFrame().InvalidatePaint();
        self.state.ScheduleVisualUpdate();
        Ok(())
    }
}
