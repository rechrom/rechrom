// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink CSSFontSelector (core/css/css_font_selector.cc). The injected
//! providers own font lookup. Each document tracks its own need for a retry.
#![allow(non_snake_case)]
use crate::resolver::style_builder::FontMetricsResolver;
use dom::persistent_document::{DateTimeCustomStyleError, DateTimeCustomStyleTextMetrics};
use font_contracts::description::{FontDescription, FontMetrics};
use font_contracts::{IFontMetricsEngine, ITextMeasurementEngine, StyleFontResult};
use layout_style::style::computed_style::ComputedStyle;
use std::{cell::Cell, rc::Rc};

pub(crate) struct CSSFontSelector {
    metrics: Option<Rc<dyn IFontMetricsEngine>>,
    measurement: Option<Rc<dyn ITextMeasurementEngine>>,
    metrics_pending: Cell<bool>,
}

impl CSSFontSelector {
    pub(crate) fn new(
        metrics: Option<Rc<dyn IFontMetricsEngine>>,
        measurement: Option<Rc<dyn ITextMeasurementEngine>>,
    ) -> Self {
        Self {
            metrics,
            measurement,
            metrics_pending: Cell::new(false),
        }
    }

    pub(crate) fn Detach(&mut self) {
        self.metrics = None;
        self.measurement = None;
        self.metrics_pending.set(false);
    }

    pub(crate) fn Resolver(&self) -> Option<&dyn FontMetricsResolver> {
        self.metrics.as_ref()?;
        Some(self)
    }

    pub(crate) fn TextMeasurement(&self) -> Option<impl DateTimeCustomStyleTextMetrics + '_> {
        Some(DateTimeTextMetrics {
            selector: self,
            measurement: self.measurement.as_deref()?,
        })
    }

    pub(crate) fn TakeMetricsPending(&self) -> bool {
        self.metrics_pending.replace(false)
    }

    fn Consume<T>(&self, result: StyleFontResult<T>) -> Option<T> {
        match result {
            StyleFontResult::Ready(value) => Some(value),
            StyleFontResult::Pending => {
                self.metrics_pending.set(true);
                None
            }
            StyleFontResult::Unavailable => None,
        }
    }
}

impl FontMetricsResolver for CSSFontSelector {
    fn WillUseFont(&self, description: &FontDescription) {
        // Announce a miss without consuming a provisional metric.
        if let Some(metrics) = &self.metrics {
            let _ = metrics.GetMetrics(description);
        }
    }

    fn Metrics(&self, description: &FontDescription) -> Option<FontMetrics> {
        self.Consume(self.metrics.as_ref()?.GetMetrics(description))
    }

    fn MathScriptScales(&self, description: &FontDescription) -> Option<(f32, f32)> {
        self.Consume(self.metrics.as_ref()?.MathScriptScales(description))
            .flatten()
    }

    fn SystemFontSettings(
        &self,
    ) -> Option<std::sync::Arc<font_contracts::system::SystemFontSettings>> {
        self.metrics.as_ref()?.SystemFontSettings()
    }
}

/// text_utils.cc:14-24. Use the original style before the child inherits it.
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
        let result = self.measurement.TextWidth(
            original.GetFontDescription(),
            text,
            original.RtlOrdering() == style_values::EOrder::kVisual,
        );
        // Even a successful fallback width needs remeasurement if completing
        // outstanding requests changes the admitted faces.
        let width = match result {
            StyleFontResult::Ready(width) => Ok(width),
            StyleFontResult::Pending => Err(E::FontPending),
            StyleFontResult::Unavailable => return Err(E::FontUnavailable),
        };
        self.selector.metrics_pending.set(true);
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct PendingMetrics;

    impl IFontMetricsEngine for PendingMetrics {
        fn GetMetrics(&self, _: &FontDescription) -> StyleFontResult<FontMetrics> {
            StyleFontResult::Pending
        }
    }

    #[test]
    fn only_consumed_misses_require_a_retry_and_detach_releases_the_service() {
        let metrics = Rc::new(PendingMetrics);
        let mut selector = CSSFontSelector::new(Some(metrics.clone()), None);
        let description = FontDescription::default();
        selector.WillUseFont(&description);
        assert!(!selector.TakeMetricsPending());
        assert!(selector.Metrics(&description).is_none());
        assert!(selector.TakeMetricsPending());
        assert!(!selector.TakeMetricsPending());
        assert!(selector.TextMeasurement().is_none());
        selector.Detach();
        assert!(selector.Resolver().is_none());
        assert_eq!(Rc::strong_count(&metrics), 1);
    }
}
