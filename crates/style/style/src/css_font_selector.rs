// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSSFontSelector: the Document's font selector, owned by its StyleEngine.
//!
//! cpp: third_party/blink/renderer/core/css/css_font_selector.cc and
//! style_engine.cc StyleEngine::StyleEngine (creates `font_selector_` for its
//! Document). FontBuilder reaches it while resolving font-relative units and
//! the system-font keywords (font_builder.cc FontBuilder::CreateFont,
//! font_size_functions.cc); it asks FontCache, here the Page's shared
//! `FontEngine`, for metrics and widths.
//!
//! Chromium's FontCache reaches the platform synchronously. The engine here
//! records each miss as a pure query instead
//! (`FontEngine::QueueSystemQueries`); the Page completes them through
//! `FontEngine::CompleteSystemQueries` after the style update, and asks
//! `StyleEngine::TakeFontMetricsPending` whether a provisional metric was
//! consumed and style must be recalculated for font metrics.
#![allow(non_snake_case)]
use crate::resolver::style_builder::FontMetricsResolver;
use dom::persistent_document::{DateTimeCustomStyleError, DateTimeCustomStyleTextMetrics};
use font_engine::description::{FontDescription, FontMetrics};
use font_engine::embedder::{IFontMetricsEngine, ITextMeasurementEngine, StyleFontComponents};
use font_engine::{FontCompute, FontEngineHandle};
use layout_style::style::computed_style::ComputedStyle;
use std::cell::Cell;

pub(crate) struct CSSFontSelector {
    components: StyleFontComponents,
    font_engine: Option<FontEngineHandle>,
    // A WillUse-only miss does not set this. Only a consumed provisional
    // metric or a measured width needs another style pass after admission.
    metrics_pending: Cell<bool>,
}

impl CSSFontSelector {
    pub(crate) fn new(components: StyleFontComponents) -> Self {
        Self {
            components,
            font_engine: None,
            metrics_pending: Cell::new(false),
        }
    }

    pub(crate) fn Components(&self) -> &StyleFontComponents {
        &self.components
    }

    pub(crate) fn Attach(&mut self, engine: FontEngineHandle) {
        debug_assert!(self.font_engine.is_none());
        self.font_engine = Some(engine);
    }

    pub(crate) fn Detach(&mut self) {
        self.font_engine = None;
        self.metrics_pending.set(false);
    }

    pub(crate) fn FontEngine(&self) -> Option<&FontEngineHandle> {
        self.font_engine.as_ref()
    }

    pub(crate) fn Resolver(&self) -> Option<&dyn FontMetricsResolver> {
        self.font_engine.as_ref()?;
        Some(self)
    }

    pub(crate) fn TextMeasurement(&self) -> Option<impl DateTimeCustomStyleTextMetrics + '_> {
        Some(DateTimeTextMetrics {
            selector: self,
            measurement: self.components.measurement.as_deref()?,
        })
    }

    pub(crate) fn TakeMetricsPending(&self) -> bool {
        self.metrics_pending.replace(false)
    }

    fn Lookup<T>(
        &self,
        consumed: bool,
        query: impl FnOnce(&dyn IFontMetricsEngine, &mut font_engine::FontEngine) -> FontCompute<T>,
    ) -> Option<T> {
        let metrics = self.components.metrics.as_deref()?;
        self.FontEngine()?
            .with_mut(|engine| match query(metrics, engine) {
                FontCompute::Ready(metrics) => Some(metrics),
                FontCompute::Pending(pending) => {
                    engine.QueueSystemQueries(&pending);
                    if consumed {
                        self.metrics_pending.set(true);
                    }
                    None
                }
                FontCompute::Error(_) => None,
            })
    }
}

impl FontMetricsResolver for CSSFontSelector {
    /// cpp: CSSFontSelector::WillUseFontData -> FontCache.
    fn WillUseFont(&self, description: &FontDescription) {
        self.Lookup(false, |metrics, engine| metrics.GetMetrics(engine, description));
    }

    /// cpp: FontBuilder::CreateFont -> Font::PrimaryFont()->GetFontMetrics()
    /// for the ex / ch / ic / cap units (font_size_functions.cc).
    fn Metrics(&self, description: &FontDescription) -> Option<FontMetrics> {
        self.Lookup(true, |metrics, engine| metrics.GetMetrics(engine, description))
    }

    fn MathScriptScales(&self, description: &FontDescription) -> Option<(f32, f32)> {
        self.Lookup(true, |metrics, engine| metrics.MathScriptScales(engine, description)).flatten()
    }

    fn SystemFontSettings(
        &self,
    ) -> Option<std::sync::Arc<font_engine::system::SystemFontSettings>> {
        Some(
            self.FontEngine()?
                .with_mut(|engine| engine.SystemFontSettings().clone()),
        )
    }
}

/// text_utils.cc:14-24. Use the original style before inherited child style
/// exists. The binding borrows both the selector and the measuring engine.
struct DateTimeTextMetrics<'a> {
    selector: &'a CSSFontSelector,
    measurement: &'a dyn ITextMeasurementEngine,
}

impl DateTimeCustomStyleTextMetrics for DateTimeTextMetrics<'_> {
    fn TextWidth(
        &self,
        text: &[u16],
        original: &ComputedStyle,
    ) -> Result<f32, DateTimeCustomStyleError> {
        use DateTimeCustomStyleError as E;
        if text.is_empty() {
            return Ok(0.);
        }
        let cache = self.selector.FontEngine().ok_or(E::FontUnavailable)?;
        cache.with_mut(|engine| {
            let measurement = self
                .measurement
                .TextWidth(
                    engine,
                    original.GetFontDescription(),
                    text,
                    original.RtlOrdering() == style_values::EOrder::kVisual,
                )
                .map_err(|_| E::FontUnavailable)?;
            engine.QueueSystemQueries(&measurement.pending);
            // Even a successful fallback width must be measured again if
            // completing the queued queries changes the admitted faces.
            self.selector.metrics_pending.set(true);
            measurement.width.ok_or(E::FontPending)
        })
    }
}
