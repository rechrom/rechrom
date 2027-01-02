//! Document-scoped font services. Only the adapters know how to borrow the
//! cache and enqueue misses. Consumers never receive cache or request handles.
use super::{FontCompute, FontDescription, FontEngine, FontEngineHandle, FontMetrics};
use crate::system::SystemFontSettings;
use std::{cell::OnceCell, rc::Rc, sync::Arc};

use font_contracts::{IFontMetricsEngine, ITextMeasurementEngine, StyleFontResult};

/// A Page creates its initial engines before the frame supplies its catalog.
/// The slot is filled once and is never reused for another document.
pub struct FontMetricsEngine {
    cache: Rc<OnceCell<FontEngineHandle>>,
}

impl FontMetricsEngine {
    pub fn new(cache: Rc<OnceCell<FontEngineHandle>>) -> Self {
        Self { cache }
    }

    fn Lookup<T>(
        &self,
        query: impl FnOnce(&mut FontEngine) -> FontCompute<T>,
    ) -> StyleFontResult<T> {
        let Some(cache) = self.cache.get() else {
            return StyleFontResult::Unavailable;
        };
        cache.with_mut(|engine| match query(engine) {
            FontCompute::Ready(value) => StyleFontResult::Ready(value),
            FontCompute::Pending(pending) => {
                engine.QueueSystemQueries(&pending);
                StyleFontResult::Pending
            }
            FontCompute::Error(_) => StyleFontResult::Unavailable,
        })
    }
}

impl IFontMetricsEngine for FontMetricsEngine {
    fn GetMetrics(&self, description: &FontDescription) -> StyleFontResult<FontMetrics> {
        self.Lookup(|cache| cache.GetMetrics(description, cache.ContextVersion()))
    }

    fn SystemFontSettings(&self) -> Option<Arc<SystemFontSettings>> {
        self.cache
            .get()?
            .with_mut(|cache| Some(cache.SystemFontSettings().clone()))
    }

    // Blink core/css/resolver/style_builder_converter.cc:858-885.
    fn MathScriptScales(
        &self,
        description: &FontDescription,
    ) -> StyleFontResult<Option<(f32, f32)>> {
        use crate::shaping::{MathConstants, OpenTypeMathSupport};
        self.Lookup(|cache| {
            cache.PrimaryMetric(description, cache.ContextVersion(), |data| {
                let face = data.PlatformData().GetHarfBuzzFace();
                if !OpenTypeMathSupport::HasMathData(face) {
                    return None;
                }
                let value = |key| OpenTypeMathSupport::MathConstant(face, key).unwrap_or_default();
                Some((
                    value(MathConstants::kScriptPercentScaleDown),
                    value(MathConstants::kScriptScriptPercentScaleDown),
                ))
            })
        })
    }
}

pub struct TextMeasurementEngine {
    cache: Rc<OnceCell<FontEngineHandle>>,
}

impl TextMeasurementEngine {
    pub fn new(cache: Rc<OnceCell<FontEngineHandle>>) -> Self {
        Self { cache }
    }
}

impl ITextMeasurementEngine for TextMeasurementEngine {
    fn TextWidth(
        &self,
        description: &FontDescription,
        text: &[u16],
        directional_override: bool,
    ) -> StyleFontResult<f32> {
        let Some(cache) = self.cache.get() else {
            return StyleFontResult::Unavailable;
        };
        let direction = crate::plain_text_painter::PlainTextPainter::BaseDirection(text);
        cache.with_mut(|engine| {
            let Ok(measurement) =
                engine.MeasureTextForStyle(description, text, direction, directional_override)
            else {
                return StyleFontResult::Unavailable;
            };
            engine.QueueSystemQueries(&measurement.pending);
            match measurement.width {
                Some(width) => StyleFontResult::Ready(width),
                None => StyleFontResult::Pending,
            }
        })
    }
}
