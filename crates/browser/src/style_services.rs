#![allow(non_snake_case)]
#[cfg(test)]
use dom::UserInteractionState;
use dom::{Document, DOM};
use layout::values::ConstraintSpace;
use std::{cell::RefCell, rc::Rc};
use style::media_queries::{
    media_values_cached::MediaValuesCachedData,
    scripting::Scripting,
    web_preferences::{HoverType, PointerType},
};
#[cfg(test)]
use webapi::dom_bindings::DOMBindingsHost;

struct StyleFontMetricsState {
    engine: font_engine::FontEngineHandle,
    fonts: font_engine::description::FontFaceCatalog,
    backend: Option<std::sync::Arc<dyn font_engine::embedder::FontBackendFactory>>,
    queries: Option<font_engine::system::FontQueryCollector>,
    metrics_pending: bool,
}

pub(crate) struct StyleFontMetricsResolver {
    state: RefCell<StyleFontMetricsState>,
}

impl StyleFontMetricsResolver {
    fn Engine(constraints: &ConstraintSpace) -> font_engine::FontEngineHandle {
        constraints
            .font_engine
            .clone()
            .expect("Page must install its document FontEngine before Style")
    }

    pub(crate) fn new(constraints: &ConstraintSpace) -> Self {
        let engine = Self::Engine(constraints);
        Self::WithFontInputs(
            constraints,
            engine,
            constraints.fonts.clone(),
            constraints.font_queries.clone(),
        )
    }

    /// Prepare a Document's CSSFontSelector before its inputs are published to
    /// the surviving Frame's shared viewport/ConstraintSpace owner.
    pub(crate) fn WithFontInputs(
        constraints: &ConstraintSpace,
        engine: font_engine::FontEngineHandle,
        fonts: font_engine::description::FontFaceCatalog,
        queries: Option<font_engine::system::FontQueryCollector>,
    ) -> Self {
        Self {
            state: RefCell::new(StyleFontMetricsState {
                engine,
                fonts,
                backend: constraints.font_backend_factory.clone(),
                queries,
                metrics_pending: false,
            }),
        }
    }

    /// Blink's document StyleEngine retains FontCache/Font objects across
    /// incremental style updates. Rebuild only when the immutable catalog or
    /// host service identity changes; ordinary DOM/style invalidations keep
    /// parsed faces, native backends and resolved FontDescription entries.
    pub(crate) fn Update(&self, constraints: &ConstraintSpace) {
        fn same_arc<T: ?Sized>(
            a: &Option<std::sync::Arc<T>>,
            b: &Option<std::sync::Arc<T>>,
        ) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        let mut state = self.state.borrow_mut();
        let same_engine = constraints
            .font_engine
            .as_ref()
            .is_some_and(|engine| engine.ptr_eq(&state.engine));
        let same_queries = match (&state.queries, &constraints.font_queries) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        if (same_engine || state.fonts == constraints.fonts)
            && same_arc(&state.backend, &constraints.font_backend_factory)
            && same_queries
        {
            return;
        }
        let engine = Self::Engine(constraints);
        *state = StyleFontMetricsState {
            engine,
            fonts: constraints.fonts.clone(),
            backend: constraints.font_backend_factory.clone(),
            queries: constraints.font_queries.clone(),
            metrics_pending: false,
        };
    }

    /// A pending metrics lookup means Style consumed a provisional CSS
    /// font-relative metric and must be recalculated after the host admits the
    /// face. A WillUse-only miss can proceed directly to Layout.
    pub(crate) fn TakeMetricsPending(&self) -> bool {
        std::mem::take(&mut self.state.borrow_mut().metrics_pending)
    }

    fn QueueSystemQueries(&self, pending: &font_engine::FontPending) {
        let state = self.state.borrow();
        let Some(queries) = &state.queries else {
            return;
        };
        for request in &pending.system_queries {
            queries.Push(request.query.clone());
        }
    }
}

impl style::resolver::style_builder::FontMetricsResolver for StyleFontMetricsResolver {
    fn TextWidth(
        &self,
        description: &font_engine::description::FontDescription,
        text: &[u16],
        direction: foundation::TextDirection,
        directional_override: bool,
    ) -> font_engine::FontCompute<f32> {
        let engine = self.state.borrow().engine.clone();
        let measurement = engine.with_mut(|engine| {
            engine.MeasureTextForStyle(description, text, direction, directional_override)
        });
        match measurement {
            Ok(measurement) => {
                self.QueueSystemQueries(&measurement.pending);
                // Text width is font-dependent even when a currently admitted
                // fallback supplied it. A newly completed face must remeasure
                // this callback before Layout consumes the computed style.
                self.state.borrow_mut().metrics_pending = true;
                match measurement.width {
                    Some(width) => font_engine::FontCompute::Ready(width),
                    None => font_engine::FontCompute::Pending(measurement.pending),
                }
            }
            Err(error) => font_engine::FontCompute::Error(error),
        }
    }

    fn SystemFontSettings(
        &self,
    ) -> Option<std::sync::Arc<font_engine::system::SystemFontSettings>> {
        let engine = self.state.borrow().engine.clone();
        Some(engine.with_mut(|engine| engine.SystemFontSettings().clone()))
    }

    fn WillUseFont(&self, description: &font_engine::description::FontDescription) {
        let engine = self.state.borrow().engine.clone();
        let result = engine.with_mut(|engine| {
            let version = engine.Query().ContextVersion();
            engine.GetMetrics(description, version)
        });
        if let font_engine::FontCompute::Pending(pending) = result {
            self.QueueSystemQueries(&pending);
        }
    }

    fn Metrics(
        &self,
        description: &font_engine::description::FontDescription,
    ) -> Option<font_engine::description::FontMetrics> {
        let state = self.state.borrow();
        let engine = state.engine.clone();
        drop(state);
        let result = engine.with_mut(|engine| {
            let version = engine.Query().ContextVersion();
            engine.GetMetrics(description, version)
        });
        match result {
            font_engine::FontCompute::Ready(metrics) => Some(metrics),
            font_engine::FontCompute::Pending(pending) => {
                self.QueueSystemQueries(&pending);
                self.state.borrow_mut().metrics_pending = true;
                None
            }
            font_engine::FontCompute::Error(_) => None,
        }
    }
}

pub(crate) fn MediaValuesForLayout(
    constraints: &ConstraintSpace,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
) -> MediaValuesCachedData {
    let width = constraints.available_size.width;
    let height = constraints.available_size.height;
    let scrollbar_theme = constraints.scrollbar_theme.as_ref();
    let viewport = constraints.viewport.as_ref();
    MediaValuesCachedData {
        viewport_width: width,
        viewport_height: height,
        small_viewport_width: width,
        small_viewport_height: height,
        large_viewport_width: width,
        large_viewport_height: height,
        dynamic_viewport_width: width,
        dynamic_viewport_height: height,
        device_width: width.round() as i32,
        device_height: height.round() as i32,
        // LocalFrame::DevicePixelRatio multiplies the inspector override by
        // LayoutZoomFactor. ConstraintSpace stores that resolved product as
        // the host device pixel ratio, so media resolution consumes it once.
        device_pixel_ratio: constraints.device_pixel_ratio as f32,
        layout_zoom_factor: constraints.layout_zoom_factor as f32,
        em_size: 16.0,
        media_type: foundation::String::from(if constraints.printing {
            "print"
        } else {
            "screen"
        }),
        preferred_color_scheme,
        prefers_reduced_motion: constraints.prefers_reduced_motion,
        forced_colors,
        scripting: Scripting::kEnabled,
        // Rechrom's native desktop host routes precise mouse input and hover
        // state. Match Chromium's desktop WebPreferences rather than the
        // device-agnostic MediaValuesCachedData defaults (none/no-hover).
        primary_pointer_type: PointerType::kPointerFineType,
        available_pointer_types: PointerType::kPointerFineType as i32,
        primary_hover_type: HoverType::kHoverHoverType,
        available_hover_types: HoverType::kHoverHoverType as i32,
        scrollbar_theme_auto_thickness: scrollbar_theme.map_or(0, |theme| theme.auto_thickness),
        scrollbar_theme_thin_thickness: scrollbar_theme.map_or(0, |theme| theme.thin_thickness),
        scrollbar_theme_uses_overlay_scrollbars: scrollbar_theme
            .is_some_and(|theme| theme.uses_overlay_scrollbars),
        visual_viewport_supplies_scrollbars: viewport
            .is_some_and(|viewport| viewport.visual_viewport_supplies_scrollbars),
        hide_scrollbars: viewport.is_some_and(|viewport| viewport.hide_scrollbars),
        ..Default::default()
    }
}

pub(crate) fn ResponsiveMediaMatches(
    query: &str,
    values: &style::media_queries::MediaValuesCached,
) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let set = style::parser::media_query_parser::ParseMediaQuerySet(query);
    style::media_queries::MediaQueryEvaluator::new(values).Eval(&set)
}

fn SupportedResponsiveImageType(value: Option<&str>) -> bool {
    // ContentType(type).GetType(): MIME parameters do not participate in the
    // supported-image registry lookup.
    let Some(value) = value
        .map(|value| value.split_once(';').map_or(value, |(mime, _)| mime))
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return true;
    };
    matches!(
        value.to_ascii_lowercase().as_str(),
        "image/avif"
            | "image/bmp"
            | "image/gif"
            | "image/jpeg"
            | "image/jpg"
            | "image/pjpeg"
            | "image/png"
            | "image/apng"
            | "image/svg+xml"
            | "image/vnd.microsoft.icon"
            | "image/webp"
            | "image/x-icon"
            | "image/x-png"
            | "image/x-xbitmap"
    )
}

// cpp: html_image_element.cc:1052-1082 SelectSourceURL / 254-257 ImageSourceURL and
// html_srcset_parser.cc:500-545 BestFitSourceForImageAttributes. Browser is the
// composition root: HTML owns source-list parsing, Style owns CSS media and
// length evaluation, and DocumentResourceFetcher receives only the selected URL/DPR.
pub(crate) fn SelectResponsiveImage(
    document: &Document,
    index: usize,
    constraints: &ConstraintSpace,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
    is_loaded: &dyn Fn(&str) -> bool,
) -> Option<dom::persistent_document::ResponsiveImageSelection> {
    let image = document.Node(index);
    let attribute = |name| {
        image
            .FindAttribute(name)
            .map(|attribute| attribute.value.clone())
    };
    let allows_auto_sizes = document.AllowsResponsiveImageAutoSizes(index);
    let mut input = document_resources::ResponsiveImageInput {
        src: attribute("src"),
        srcset: attribute("srcset"),
        sizes: attribute("sizes"),
        allows_auto_sizes,
        auto_size: allows_auto_sizes
            .then(|| document.ResponsiveImageAutoSize(index))
            .flatten(),
        lazy: attribute("loading").is_some_and(|value| value.eq_ignore_ascii_case("lazy")),
        ..Default::default()
    };
    if let Some(parent) = image
        .Parent()
        .filter(|parent| document.Node(*parent).IsHTMLElement("picture"))
    {
        for &child in document.Node(parent).Children() {
            if child == index {
                break;
            }
            let source = document.Node(child);
            if !source.IsHTMLElement("source") {
                continue;
            }
            let attribute = |name| {
                source
                    .FindAttribute(name)
                    .map(|attribute| attribute.value.clone())
            };
            input
                .picture_sources
                .push(document_resources::ResponsiveImageSourceInput {
                    srcset: attribute("srcset"),
                    sizes: attribute("sizes"),
                    media: attribute("media"),
                    image_type: attribute("type"),
                });
        }
    }
    SelectResponsiveImageFromAttributes(
        &input,
        constraints,
        preferred_color_scheme,
        forced_colors,
        is_loaded,
    )
}

/// The native srcset/sizes/media path is shared by HTMLImageElement and the
/// preload scanner, so speculation does not pick a different density/source.
/// Loading policy is handled by the request owner; this entry only selects.
pub(crate) fn SelectResponsiveImageFromAttributes(
    input: &document_resources::ResponsiveImageInput,
    constraints: &ConstraintSpace,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
    is_loaded: &dyn Fn(&str) -> bool,
) -> Option<dom::persistent_document::ResponsiveImageSelection> {
    use style::media_queries::MediaValues;

    let media = MediaValuesForLayout(constraints, preferred_color_scheme, forced_colors);
    let values = style::media_queries::MediaValuesCached::new(&media);
    let fallback = input.src.as_deref();
    let image_sizes = input.sizes.as_deref();
    let auto_size = input.allows_auto_sizes.then_some(input.auto_size).flatten();
    let source_size = |sizes: Option<&str>| {
        html_parser::parser::sizes_attribute_parser::ParseSizesAttribute(
            sizes,
            values.Width().unwrap_or(media.viewport_width),
            auto_size,
            |component| {
                use html_parser::parser::sizes_attribute_parser::SizesComponent;
                match style::responsive_image::EvaluateSizesComponent(component, &values) {
                    style::responsive_image::SizesEvaluation::Auto => SizesComponent::Auto,
                    style::responsive_image::SizesEvaluation::Length(length) => {
                        SizesComponent::Length(length)
                    }
                    style::responsive_image::SizesEvaluation::Invalid => SizesComponent::Invalid,
                    style::responsive_image::SizesEvaluation::FatalInvalid => {
                        SizesComponent::FatalInvalid
                    }
                }
            },
        )
    };
    for source in &input.picture_sources {
        if !ResponsiveMediaMatches(source.media.as_deref().unwrap_or(""), &values)
            || !SupportedResponsiveImageType(source.image_type.as_deref())
        {
            continue;
        }
        let Some(srcset) = source.srcset.as_deref().filter(|value| !value.is_empty()) else {
            continue;
        };
        let sizes = source.sizes.as_deref();
        let sizes = if sizes.is_none() && input.allows_auto_sizes {
            Some("auto")
        } else {
            sizes
        };
        if let Some(candidate) =
            html_parser::parser::html_srcset_parser::BestFitSourceForImageAttributesWithCache(
                values.DevicePixelRatio() as f64,
                source_size(sizes),
                None,
                Some(srcset),
                is_loaded,
            )
        {
            return Some(dom::persistent_document::ResponsiveImageSelection {
                source: candidate.source,
                density: Some(candidate.density),
            });
        }
    }
    let Some(srcset) = input.srcset.as_deref() else {
        return fallback.filter(|source| !source.is_empty()).map(|source| {
            dom::persistent_document::ResponsiveImageSelection {
                source: source.to_owned(),
                density: None,
            }
        });
    };
    let candidate = html_parser::parser::html_srcset_parser::BestFitSourceForImageAttributesWithCache(
        values.DevicePixelRatio() as f64,
        source_size(image_sizes),
        fallback,
        Some(srcset),
        is_loaded,
    )?;
    Some(dom::persistent_document::ResponsiveImageSelection {
        source: candidate.source,
        density: Some(candidate.density),
    })
}

/// LayoutThemeDefault::ClampedMenuListArrowPaddingSize's platform inputs
/// (layout_theme_default.cc:91-121): the web theme's scrollbar up-arrow
/// width and ChromeClientImpl::WindowToViewportScalar, which is
/// WidgetBase::DIPsToBlinkSpace, i.e. the screen device scale factor
/// (chrome_client_impl.cc:638-650). A theme without that part size reports
/// width 0 and MenuListArrowWidthInDIP falls back to 15.
pub(crate) fn MenuListNativeThemeMetricsFor(
    constraints: &ConstraintSpace,
) -> layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics {
    layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics {
        scrollbar_up_arrow_width_dip: constraints
            .control_theme
            .scrollbar_up_arrow
            .map_or(0, |size| size.width),
        window_to_viewport_scale: constraints.device_pixel_ratio as f32,
    }
}

/// Document::MediaQueryAffectingValueChanged -> StyleEngine::
/// MediaQueryAffectingValueChanged (cpp: core/dom/document.cc:1204-1211; core/css/
/// style_engine.cc:636-646): a frame hands its current MediaValues to its Document's
/// StyleEngine at the moment a media-affecting fact changes
/// (LocalFrameView::SetLayoutSizeInternal / ViewportSizeChanged, device scale
/// and zoom, preferred color scheme, forced colors). StyleEngine keeps the
/// value and dirties style only when it differs from the one it holds.
pub(crate) fn MediaQueryAffectingValueChanged(
    engine: &mut style::StyleEngine,
    document: &mut DOM,
    media: MediaValuesCachedData,
) -> foundation::LifecycleInvalidation {
    engine.Apply(document, style::mutation::StyleMutation::MediaChanged(media))
}

/// LayoutTheme's platform change (web theme part sizes, device scale) ->
/// StyleEngine::PlatformColorsChanged (cpp: core/css/style_engine.cc:1388-1402): a
/// frame hands its current native-theme metrics to StyleEngine when a fact
/// they derive from changes. StyleEngine restyles only on a real change.
pub(crate) fn NativeThemeChanged(
    engine: &mut style::StyleEngine,
    document: &mut DOM,
    constraints: &ConstraintSpace,
) -> foundation::LifecycleInvalidation {
    engine.Apply(
        document,
        style::mutation::StyleMutation::ThemeChanged(MenuListNativeThemeMetricsFor(constraints)),
    )
}

/// A Document's StyleEngine construction (cpp: core/css/style_engine.cc:251-286
/// StyleEngine::StyleEngine creates the Document's CSSFontSelector; the
/// frame's MediaValues and LayoutTheme are read from the frame the Document
/// is attached to): bind the font selector, native theme and media values
/// when the StyleEngine is created or its Document is attached to a frame.
/// Later changes reach it through `MediaQueryAffectingValueChanged` /
/// `NativeThemeChanged` at the writer of each fact, never by comparing at
/// the start of a style update.
pub(crate) fn AttachStyleEnvironment(
    engine: &mut style::StyleEngine,
    document: &mut DOM,
    constraints: &ConstraintSpace,
    media: MediaValuesCachedData,
    font_metrics: &Rc<StyleFontMetricsResolver>,
) -> foundation::LifecycleInvalidation {
    let mut invalidation = engine.Apply(
        document,
        style::mutation::StyleMutation::FontMetricsChanged(font_metrics.clone()),
    );
    invalidation |= NativeThemeChanged(engine, document, constraints);
    invalidation |= MediaQueryAffectingValueChanged(engine, document, media);
    invalidation
}

/// The browser joins DOM identity, neutral native layout sizes and the
/// document's StyleEngine. Layout itself does not import StyleEngine.
pub(crate) fn PublishContainerSizes(
    engine: &mut style::StyleEngine,
    owner: &mut DOM,
    sizes: &[layout::result::ContainerQuerySizeSnapshot],
) -> foundation::LifecycleInvalidation {
    let sizes = sizes
        .iter()
        .filter_map(|size| {
            let document = owner.GetDocument();
            document
                .FindNodeById(size.node_id)
                .and_then(|node| document.ElementHandle(node))
                .map(|element| (element, size.width, size.height))
        })
        .collect::<Vec<_>>();
    engine.Apply(
        owner,
        style::mutation::StyleMutation::ContainerSizesChanged(&sizes),
    )
}

// cpp: browser/browser.cc:641-648,932-939
// The callback adapter measures on demand. Page's mutation-invalidated cache
// will own these same inputs; no cached snapshot is used by this adapter.
#[cfg(test)]
pub(crate) fn CreateLayoutBindingsHost(
    document: Rc<RefCell<DOM>>,
    constraints: Rc<RefCell<ConstraintSpace>>,
    interaction: Rc<RefCell<UserInteractionState>>,
) -> DOMBindingsHost {
    let resolve_document = document.clone();
    let resolve_constraints = constraints.clone();
    let geometry_document = document.clone();
    let metric_document = document.clone();
    let geometry_constraints = constraints.clone();
    let engine = Rc::new(RefCell::new(crate::LayoutEngine::new(
        &crate::CreateLayoutRegistry(),
    )));
    let measure = Rc::new(move || {
        let constraints = constraints.borrow();
        let mut document = document.borrow_mut();
        ResolveLayoutStyles(&mut document, &constraints);
        let mut layout = engine.borrow_mut();
        crate::page::lifecycle::layout::LayoutDocumentWithEngineAtStage(
            &mut layout,
            &mut document,
            &interaction.borrow(),
            &constraints,
            layout::lifecycle::LayoutUpdateKind::Layout,
        );
        drop(layout);
        engine.clone()
    });
    let geometry = measure.clone();
    DOMBindingsHost {
        update_style: Some(Box::new(move |node: dom::Node| {
            let mut document = resolve_document.borrow_mut();
            let constraints = resolve_constraints.borrow();
            let mut engine = ResolveLayoutStyles(&mut document, &constraints);
            if let Some(element) = node.AsElement(document.GetDocument()) {
                engine
                    .UpdateForElement(&mut document, element)
                    .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
            }
        })),
        read_metric: Some(Box::new(move |element: dom::Element, name: &str| {
            let id = element.Id();
            let layout = measure();
            let _document_lease =
                layout::lifecycle::HeldDocumentLease::TryNew(&metric_document);
            let layout = layout.borrow();
            let metric = layout::result::LayoutMetric::try_from(name).ok()?;
            layout
                .Query().Output()?
                .Node(id)
                .map_or(Some(0.), |node| node.Metric(metric))
        })),
        read_geometry: Some(Box::new(move |element: dom::Element| {
            let id = element.Id();
            let layout = geometry();
            let layout = layout.borrow();
            let frame_layout_zoom = geometry_constraints.borrow().layout_zoom_factor as f32;
            let standardized_browser_zoom = geometry_document
                .borrow()
                .GetDocument()
                .StandardizedBrowserZoomEnabled();
            let _document_lease =
                layout::lifecycle::HeldDocumentLease::TryNew(&geometry_document);
            layout
                .Query().Output()
                .and_then(|output| output.Node(id))
                .map_or_else(Vec::new, |node| {
                    node.HTMLClientRectsForDocument(frame_layout_zoom, standardized_browser_zoom)
                        .into_iter()
                        .map(|r| paint::artifact::PaintRect {
                            x: r.x,
                            y: r.y,
                            width: r.width,
                            height: r.height,
                        })
                        .collect()
                })
        })),
        ..Default::default()
    }
}

// cpp: browser/browser.cc:1748-1758
// Test fixtures: one fresh Document StyleEngine over the fixture's constraints,
// through the same doors Page uses.
#[cfg(test)]
pub(crate) fn ResolveLayoutStyles(
    owner: &mut DOM,
    constraints: &ConstraintSpace,
) -> style::StyleEngine {
    let mut heap_scope = foundation::LayoutHeapScope::new();
    let mut engine = style::StyleEngine::new(owner);
    let font_metrics = Rc::new(StyleFontMetricsResolver::new(constraints));
    let _ = AttachStyleEnvironment(
        &mut engine,
        owner,
        constraints,
        MediaValuesForLayout(
            constraints,
            style::PreferredColorScheme::kLight,
            style::media_queries::forced_colors::ForcedColors::kNone,
        ),
        &font_metrics,
    );
    engine
        .Update(owner)
        .unwrap_or_else(|error| panic!("StyleEngine update failed: {error}"));
    heap_scope.DeferCollection();
    engine
}

// cpp: browser/browser.cc:641-641,1748-1758
// Supply source computed-style resolution on the same DOM arena used by the
// script runtime. Page's dirty cache and measurement/render lifecycle are
// separate services; this callback computes current styles on demand.
#[cfg(test)]
pub(crate) fn CreateStyleBindingsHost(
    document: Rc<RefCell<DOM>>,
    environment: MediaValuesCachedData,
) -> DOMBindingsHost {
    let mut engine = style::StyleEngine::new(&document.borrow());
    let _ = engine.Apply(
        &mut document.borrow_mut(),
        style::mutation::StyleMutation::MediaChanged(environment),
    );
    let engine = RefCell::new(engine);
    DOMBindingsHost {
        update_style: Some(Box::new(move |node: dom::Node| {
            let mut heap_scope = foundation::LayoutHeapScope::new();
            let mut owner = document.borrow_mut();
            let mut engine = engine.borrow_mut();
            engine
                .Update(&mut owner)
                .unwrap_or_else(|error| panic!("StyleEngine update failed: {error}"));
            if let Some(element) = node.AsElement(owner.GetDocument()) {
                engine
                    .UpdateForElement(&mut owner, element)
                    .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
            }
            heap_scope.DeferCollection();
        })),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom_mutation::ApplyDOMTreeMutation;
    use javascript::{
        javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
    };
    use webapi::dom_bindings::DOMJavaScriptBindings;

    #[test]
    fn desktop_media_values_expose_fine_pointer_and_hover() {
        let mut constraints = ConstraintSpace::default();
        constraints.available_size.width = 1280.0;
        constraints.available_size.height = 800.0;
        let values = MediaValuesForLayout(
            &constraints,
            style::PreferredColorScheme::kLight,
            style::media_queries::forced_colors::ForcedColors::kNone,
        );
        assert_eq!(values.primary_pointer_type, PointerType::kPointerFineType);
        assert_eq!(
            values.available_pointer_types,
            PointerType::kPointerFineType as i32
        );
        assert_eq!(values.primary_hover_type, HoverType::kHoverHoverType);
        assert_eq!(
            values.available_hover_types,
            HoverType::kHoverHoverType as i32
        );
    }

    #[test]
    fn responsive_picture_uses_css_media_sizes_and_effective_dpr() {
        let owner = html_parser::html_parser::ParseHTML(
            "<picture><source media='(min-width:600px)' sizes='50vw' \
             srcset='bad.png 1.x, wide-1.png 400w, wide-2.png 800w'>\
             <img src='fallback.png' sizes='100vw' \
             srcset='narrow-1.png 400w, narrow-2.png 800w'></picture>",
        );
        let document = owner.GetDocument();
        let image = (0..document.NodeCount())
            .find(|&node| document.Node(node).IsHTMLElement("img"))
            .unwrap();
        let mut constraints = ConstraintSpace::default();
        constraints.available_size.width = 800.0;
        constraints.available_size.height = 600.0;
        constraints.device_pixel_ratio = 1.0;
        constraints.layout_zoom_factor = 2.0;
        assert_eq!(
            SelectResponsiveImage(
                document,
                image,
                &constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                &|_| false,
            )
            .unwrap()
            .source,
            "wide-2.png"
        );
    }

    #[test]
    fn preload_picture_selection_matches_dom_and_loaded_candidate_policy() {
        let owner = html_parser::html_parser::ParseHTML(
            "<picture><source type='image/unsupported' srcset='unsupported.png 2x'>\
             <source media='(max-width:600px)' srcset='small.png 2x'>\
             <source type='image/png; codecs=example' sizes='50vw' \
             srcset='one.png 400w, two.png 800w, cached.png 1600w'>\
             <img src='fallback.png' srcset='fallback-2.png 2x'>\
             <source srcset='after-image.png 4x'></picture>",
        );
        let document = owner.GetDocument();
        let image = (0..document.NodeCount())
            .find(|&node| document.Node(node).IsHTMLElement("img"))
            .unwrap();
        let input = document_resources::ResponsiveImageInput {
            src: Some("fallback.png".into()),
            srcset: Some("fallback-2.png 2x".into()),
            picture_sources: vec![
                document_resources::ResponsiveImageSourceInput {
                    image_type: Some("image/unsupported".into()),
                    srcset: Some("unsupported.png 2x".into()),
                    ..Default::default()
                },
                document_resources::ResponsiveImageSourceInput {
                    media: Some("(max-width:600px)".into()),
                    srcset: Some("small.png 2x".into()),
                    ..Default::default()
                },
                document_resources::ResponsiveImageSourceInput {
                    image_type: Some("image/png; codecs=example".into()),
                    sizes: Some("50vw".into()),
                    srcset: Some("one.png 400w, two.png 800w, cached.png 1600w".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut constraints = ConstraintSpace::default();
        constraints.available_size.width = 800.0;
        constraints.available_size.height = 600.0;
        constraints.device_pixel_ratio = 1.0;
        constraints.layout_zoom_factor = 2.0;
        for (loaded, expected_source, expected_density) in
            [(false, "two.png", 2.0), (true, "cached.png", 4.0)]
        {
            let cache = |source: &str| loaded && source == "cached.png";
            let speculative = SelectResponsiveImageFromAttributes(
                &input,
                &constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                &cache,
            )
            .unwrap();
            let authoritative = SelectResponsiveImage(
                document,
                image,
                &constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                &cache,
            )
            .unwrap();
            assert_eq!(speculative.source, expected_source);
            assert_eq!(speculative.density, Some(expected_density));
            assert_eq!(authoritative.source, speculative.source);
            assert_eq!(authoritative.density, speculative.density);
        }
    }

    #[test]
    fn javascript_computed_style_reads_real_cascade_and_live_mutations() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<html><body><style>.old{font-size:20px;padding-left:3px}.new{font-size:30px;padding-left:7px}input:placeholder-shown{font-weight:600}input:not(:placeholder-shown){font-weight:800}</style><div id=box class=old></div><input id=search placeholder=search></body></html>",
        )));
        let sheet = style::ParseCSS(
            ".old{font-size:20px;padding-left:3px}.new{font-size:30px;padding-left:7px}input:placeholder-shown{font-weight:600}input:not(:placeholder-shown){font-weight:800}",
        );
        document
            .borrow_mut()
            .GetDocumentMut()
            .AppendStyleSheet(sheet);
        let environment = MediaValuesCachedData {
            viewport_width: 1024.0,
            viewport_height: 768.0,
            small_viewport_width: 1024.0,
            small_viewport_height: 768.0,
            large_viewport_width: 1024.0,
            large_viewport_height: 768.0,
            dynamic_viewport_width: 1024.0,
            dynamic_viewport_height: 768.0,
            device_width: 1024,
            device_height: 768,
            em_size: 16.0,
            media_type: foundation::String::from("screen"),
            scripting: Scripting::kEnabled,
            ..Default::default()
        };
        let host = CreateStyleBindingsHost(document.clone(), environment);
        let mutated = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(move |mutation| ApplyDOMTreeMutation(&mut mutated.borrow_mut(), mutation)),
            host,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
            function check(v,m){if(!v)throw Error(m)}
            var box=document.getElementById('box'), input=document.getElementById('search');
            var style=getComputedStyle(box);
            check(style.fontSize==='20px','resolved font');check(style.paddingLeft==='3px','resolved padding');
            box.className='new';check(style.fontSize==='30px','live class');check(style.paddingLeft==='7px','live padding');
            check(getComputedStyle(input).fontWeight==='600','placeholder selector');input.value='typed';check(getComputedStyle(input).fontWeight==='800','current control state');
            box.style.fontSize='40px';check(style.fontSize==='40px','inline style mutation');
        "#,"live-styles");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
}

#[cfg(test)]
mod measurement_tests {
    use super::*;
    use crate::dom_mutation::ApplyDOMTreeMutation;
    use javascript::{
        javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
    };
    use webapi::dom_bindings::DOMJavaScriptBindings;
    // The C++ reference fixtures live in the untracked
    // `artifacts/cpp-reference/` directory; they are read at run time so the
    // crate compiles without them.
    fn CppReference(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/cpp-reference")
            .join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("missing C++ reference {}: {error}", path.display()))
    }
    #[test]
    #[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/persistent-measurement* fixtures"]
    fn live_javascript_metrics_and_client_rects_match_cpp_after_mutations() {
        crate::test_thread::run(live_measurement_body);
    }
    fn live_measurement_body() {
        let results = CppReference("persistent-measurement-results.tsv");
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(&CppReference(
            "persistent-measurement.html",
        ))));
        document
            .borrow_mut()
            .GetDocumentMut()
            .AppendStyleSheet(style::ParseCSS(&CppReference("persistent-measurement.css")));
        assert_eq!(
            results.lines().count(),
            36,
            "frozen C++ evidence must contain all 12 nodes in all 3 stages"
        );
        let mut space = ConstraintSpace::default();
        space
            .fonts
            .push(layout::values::FontFace {
                family: "sans-serif".into(),
                bytes: include_bytes!("../../../assets/fonts/Roboto-Regular.ttf")
                    .as_slice()
                    .into(),
                ..Default::default()
            });
        space.viewport = Some(
            layout::values::ViewportGeometry {
                size: layout::values::IntSize {
                    width: 1024,
                    height: 768,
                },
                overscroll_type:
                    layout::values::OverscrollType::kTransform,
                ..Default::default()
            },
        );
        space.scrollbar_theme = Some(
            layout::values::ScrollbarThemeMetrics {
                auto_thickness: 15,
                thin_thickness: 7,
                minimum_thumb_length: 24,
                has_buttons: true,
                uses_overlay_scrollbars: true,
                ..Default::default()
            },
        );
        space.available_size = layout::values::Size {
            width: 1024.0,
            height: 768.0,
        };
        let constraints = Rc::new(RefCell::new(space));
        let host = CreateLayoutBindingsHost(
            document.clone(),
            constraints,
            Rc::new(RefCell::new(UserInteractionState::default())),
        );
        let mutated = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(move |mutation| ApplyDOMTreeMutation(&mut mutated.borrow_mut(), mutation)),
            host,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        for stage in 0..3 {
            let mutate = match stage {
                1 => "document.getElementById('box').className='wide'",
                2 => {
                    "document.getElementById('box').style.cssText='width:55.5px;height:40.75px';document.getElementById('box').appendChild(document.getElementById('move'))"
                }
                _ => "",
            };
            let result = runtime.Evaluate(&realm, mutate, "measurement-mutation");
            assert!(result.Succeeded(), "{:?}", result.exception);
            for line in results.lines() {
                let (key, rest) = line.split_once('\t').unwrap();
                let (s, id) = key.split_once(':').unwrap();
                if s.parse::<usize>().unwrap() != stage {
                    continue;
                }
                let expected = rest
                    .split('\t')
                    .map(|v| v.parse::<f64>().unwrap())
                    .collect::<Vec<_>>();
                let values = expected
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let script = format!(
                    r#"(function() {{
                    const node=document.getElementById('{id}'), style=getComputedStyle(node);
                    const actual=[node.offsetWidth,node.offsetHeight,node.clientWidth,node.clientHeight,parseFloat(style.width),parseFloat(style.height),node.clientLeft,node.clientTop,node.scrollWidth,node.scrollHeight];
                    const rects=node.getClientRects(); actual.push(rects.length);for(const r of rects)actual.push(r.x,r.y,r.width,r.height);
                    const expected=[{values}];if(actual.length!==expected.length)throw Error('rect count '+actual+' != '+expected);
                    for(let i=0;i<actual.length;i++)if(actual[i]!==expected[i])throw Error('stage {stage} id {id} field '+i+' '+actual[i]+' != '+expected[i]);
                    const bounds=node.getBoundingClientRect();if(rects.length===1&&(bounds.x!==rects[0].x||bounds.y!==rects[0].y||bounds.width!==rects[0].width||bounds.height!==rects[0].height))throw Error('bounding rect');
                }})()"#
                );
                let result = runtime.Evaluate(&realm, &script, "cpp-native-measurement");
                assert!(result.Succeeded(), "{:?}", result.exception);
            }
        }
    }
}
