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
use std::cell::Cell;

pub(crate) struct CSSFontSelector {
    /// FontCache. The handle's identity is the selector's for its whole
    /// life: StyleEngine never compares or rebinds it per update.
    font_engine: font_engine::FontEngineHandle,
    /// A metric lookup missed and Style consumed a provisional value; the
    /// style must be recalculated once the face is admitted. A WillUse-only
    /// miss does not set it: Layout can proceed with the admitted face.
    metrics_pending: Cell<bool>,
}

impl CSSFontSelector {
    /// cpp: CSSFontSelector::CSSFontSelector(const TreeScope&), created by
    /// StyleEngine's constructor for its Document.
    pub(crate) fn new(font_engine: font_engine::FontEngineHandle) -> Self {
        Self {
            font_engine,
            metrics_pending: Cell::new(false),
        }
    }

    /// CSSFontSelector's FontCache: the handle this selector asks.
    pub(crate) fn FontEngine(&self) -> &font_engine::FontEngineHandle {
        &self.font_engine
    }

    /// The pending flag for the caller's font-metrics retry, cleared.
    pub(crate) fn TakeMetricsPending(&self) -> bool {
        self.metrics_pending.replace(false)
    }
}

impl FontMetricsResolver for CSSFontSelector {
    /// cpp: CSSFontSelector::WillUseFontData -> FontCache.
    fn WillUseFont(&self, description: &font_engine::description::FontDescription) {
        self.font_engine.with_mut(|engine| {
            let version = engine.Query().ContextVersion();
            if let font_engine::FontCompute::Pending(pending) =
                engine.GetMetrics(description, version)
            {
                engine.QueueSystemQueries(&pending);
            }
        });
    }

    /// cpp: FontBuilder::CreateFont -> Font::PrimaryFont()->GetFontMetrics()
    /// for the ex / ch / ic / cap units (font_size_functions.cc).
    fn Metrics(
        &self,
        description: &font_engine::description::FontDescription,
    ) -> Option<font_engine::description::FontMetrics> {
        let result = self.font_engine.with_mut(|engine| {
            let version = engine.Query().ContextVersion();
            let result = engine.GetMetrics(description, version);
            if let font_engine::FontCompute::Pending(pending) = &result {
                engine.QueueSystemQueries(pending);
            }
            result
        });
        match result {
            font_engine::FontCompute::Ready(metrics) => Some(metrics),
            font_engine::FontCompute::Pending(_) => {
                self.metrics_pending.set(true);
                None
            }
            font_engine::FontCompute::Error(_) => None,
        }
    }

    /// cpp: core/layout/text_utils.cc ComputeTextWidth, measured through the
    /// same FontCache.
    fn TextWidth(
        &self,
        description: &font_engine::description::FontDescription,
        text: &[u16],
        direction: foundation::TextDirection,
        directional_override: bool,
    ) -> font_engine::FontCompute<f32> {
        let measurement = self.font_engine.with_mut(|engine| {
            let measurement =
                engine.MeasureTextForStyle(description, text, direction, directional_override);
            if let Ok(measurement) = &measurement {
                engine.QueueSystemQueries(&measurement.pending);
            }
            measurement
        });
        match measurement {
            Ok(measurement) => {
                // A text width is font-dependent even when an admitted
                // fallback supplied it: a newly completed face must remeasure
                // before Layout consumes the computed style.
                self.metrics_pending.set(true);
                match measurement.width {
                    Some(width) => font_engine::FontCompute::Ready(width),
                    None => font_engine::FontCompute::Pending(measurement.pending),
                }
            }
            Err(error) => font_engine::FontCompute::Error(error),
        }
    }

    /// cpp: FontCache's renderer-preference statics (font_cache.h), read by
    /// LayoutThemeFontProviderWin for the system font keywords.
    fn SystemFontSettings(
        &self,
    ) -> Option<std::sync::Arc<font_engine::system::SystemFontSettings>> {
        Some(
            self.font_engine
                .with_mut(|engine| engine.SystemFontSettings().clone()),
        )
    }
}
