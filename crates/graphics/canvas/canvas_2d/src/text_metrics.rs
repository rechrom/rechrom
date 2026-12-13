//! Blink's TextMetrics values (third_party/blink/renderer/core/html/canvas/
//! text_metrics.h/.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15), as
//! CanvasRenderingContext2D::measureText computes them.
#![allow(non_snake_case)]

use crate::canvas_rendering_context_2d_state::TextBaseline;

/// What the font engine reports for one shaped string: its advance and the
/// primary font's ascent / descent (FontMetrics::FloatAscent /
/// FloatDescent, both positive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Canvas2DTextExtent {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
}

/// TextMetrics' attributes (text_metrics.idl).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub width: f64,
    pub actualBoundingBoxLeft: f64,
    pub actualBoundingBoxRight: f64,
    pub fontBoundingBoxAscent: f64,
    pub fontBoundingBoxDescent: f64,
    pub actualBoundingBoxAscent: f64,
    pub actualBoundingBoxDescent: f64,
    pub emHeightAscent: f64,
    pub emHeightDescent: f64,
    pub hangingBaseline: f64,
    pub alphabeticBaseline: f64,
    pub ideographicBaseline: f64,
}

/// TextMetrics::GetFontBaseline (text_metrics.cc:40-80) over the primary
/// font's ascent and descent. Blink reads the normalized typo metrics and
/// the font's BASE table baselines when present; Rechrom's shaping result
/// carries the FontMetrics ascent / descent, so top / bottom / middle use
/// those and hanging takes Blink's 80%-of-ascent fallback.
pub fn GetFontBaseline(baseline: TextBaseline, ascent: f32, descent: f32) -> f32 {
    match baseline {
        TextBaseline::Top => ascent,
        // kHangingAsPercentOfAscent.
        TextBaseline::Hanging => ascent * 80.0 / 100.0,
        TextBaseline::Ideographic => -descent,
        TextBaseline::Bottom => -descent,
        TextBaseline::Middle => (ascent - descent) / 2.0,
        TextBaseline::Alphabetic => 0.0,
    }
}

impl TextMetrics {
    /// TextMetrics::Update (text_metrics.cc:82-180). `text_align_dx` is the
    /// horizontal offset textAlign applies (0, width / 2 or width). The
    /// glyph bounds are the advance box over the font's ascent / descent.
    pub fn Update(extent: Canvas2DTextExtent, baseline: TextBaseline, text_align_dx: f32) -> Self {
        let baseline_y = GetFontBaseline(baseline, extent.ascent, extent.descent);
        let ascent = extent.ascent;
        let descent = extent.descent;
        let width = extent.width;
        Self {
            width: f64::from(width),
            actualBoundingBoxLeft: f64::from(text_align_dx),
            actualBoundingBoxRight: f64::from(width - text_align_dx),
            fontBoundingBoxAscent: f64::from(ascent - baseline_y),
            fontBoundingBoxDescent: f64::from(descent + baseline_y),
            actualBoundingBoxAscent: f64::from(ascent - baseline_y),
            actualBoundingBoxDescent: f64::from(descent + baseline_y),
            // Normalized em height (ascent + descent scaled to 1em) is
            // approximated by the font's own ascent / descent.
            emHeightAscent: f64::from(ascent - baseline_y),
            emHeightDescent: f64::from(descent + baseline_y),
            hangingBaseline: f64::from(ascent * 80.0 / 100.0 - baseline_y),
            alphabeticBaseline: f64::from(-baseline_y),
            ideographicBaseline: f64::from(-descent - baseline_y),
        }
    }
}
