//! Borrowed computations over the same FontCache. CSS font-relative units
//! need primary metrics. Only callers measuring actual text need the bidi
//! and shaping path in PlainTextPainter.
use super::{
    FontCompute, FontDescription, FontEngine, FontError, FontMetrics, StyleTextMeasurement,
};
use std::rc::Rc;

/// Style's font computations. The document keeps its own cache binding and
/// pending flag. These instances can be shared across document replacements.
#[derive(Clone)]
pub struct StyleFontComponents {
    /// Omit for description-only CSS. Font-dependent lengths then use
    /// the existing unresolved-font fallback until a face is available.
    pub metrics: Option<Rc<dyn IFontMetricsEngine>>,
    pub measurement: Option<Rc<dyn ITextMeasurementEngine>>,
}

impl Default for StyleFontComponents {
    fn default() -> Self {
        Self {
            metrics: Some(Rc::new(FontMetricsEngine)),
            measurement: Some(Rc::new(TextMeasurementEngine)),
        }
    }
}

/// A pure lookup. CSSFontSelector queues misses for the Page to resolve.
pub trait IFontMetricsEngine {
    fn GetMetrics(
        &self,
        cache: &mut FontEngine,
        description: &FontDescription,
    ) -> FontCompute<FontMetrics>;

    /// OpenType MATH script and scriptscript scale factors for the primary
    /// font. Description-only hosts use the CSS fallback.
    fn MathScriptScales(
        &self,
        _cache: &mut FontEngine,
        _description: &FontDescription,
    ) -> FontCompute<Option<(f32, f32)>> {
        FontCompute::Ready(None)
    }
}

pub struct FontMetricsEngine;

impl IFontMetricsEngine for FontMetricsEngine {
    fn GetMetrics(
        &self,
        cache: &mut FontEngine,
        description: &FontDescription,
    ) -> FontCompute<FontMetrics> {
        cache.GetMetrics(description, cache.Query().ContextVersion())
    }

    // Blink core/css/resolver/style_builder_converter.cc:858-885.
    fn MathScriptScales(
        &self,
        cache: &mut FontEngine,
        description: &FontDescription,
    ) -> FontCompute<Option<(f32, f32)>> {
        use crate::shaping::{MathConstants, OpenTypeMathSupport};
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
    }
}

/// core/layout/text_utils.cc:14-24. The text is borrowed for this call.
/// Return outstanding requests even when a fallback supplied a width.
pub trait ITextMeasurementEngine {
    fn TextWidth(
        &self,
        cache: &mut FontEngine,
        description: &FontDescription,
        text: &[u16],
        directional_override: bool,
    ) -> Result<StyleTextMeasurement, FontError>;
}

pub struct TextMeasurementEngine;

impl ITextMeasurementEngine for TextMeasurementEngine {
    fn TextWidth(
        &self,
        cache: &mut FontEngine,
        description: &FontDescription,
        text: &[u16],
        directional_override: bool,
    ) -> Result<StyleTextMeasurement, FontError> {
        let direction = crate::plain_text_painter::PlainTextPainter::BaseDirection(text);
        cache.MeasureTextForStyle(description, text, direction, directional_override)
    }
}
