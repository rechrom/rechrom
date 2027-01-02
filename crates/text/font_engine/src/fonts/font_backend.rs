// C++: font_engine/fonts/font_backend.h. FontVariation is the shared
// Layout/Paint boundary record from layoutng/internal/layout_input.h.
use std::sync::Arc;

// cpp: layoutng/internal/layout_input.h:1018-1023
pub use foundation::FontVariation;

// cpp: font_engine/fonts/font_backend.h:13-23
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontBackendMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub leading: f32,
    pub x_height: f32,
    pub cap_height: f32,
    pub underline_position: f32,
    pub underline_thickness: f32,
    pub has_underline_position: bool,
    pub has_underline_thickness: bool,
    /// SkFontMetrics::fAvgCharWidth of the platform port Chromium uses: 0
    /// when the port reports none (SkScalerContext_DW never sets it), so
    /// SimpleFontData::PlatformInit falls back to the 'x' glyph advance.
    pub avg_char_width: f32,
    /// SkFontMetrics::fMaxCharWidth of the platform port Chromium uses
    /// (SkScalerContext_DW: fXMax - fXMin), read by SimpleFontData's
    /// Windows branch.
    pub max_char_width: f32,
    /// SkFontMetrics::fXMin / fXMax, the font bounding box, read by
    /// SimpleFontData's non-Windows, non-Apple branch.
    pub x_min: f32,
    pub x_max: f32,
}

// cpp: font_engine/fonts/font_backend.h:25-32
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontBackendGlyphMetrics {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub advance: f32,
}

/// Strike metrics and smoothing conventions. These follow the injected
/// backend even if several font backends coexist in one process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontMetricPolicy {
    #[default]
    OpenType,
    CoreText,
    DirectWrite,
}

// cpp: font_engine/fonts/font_backend.h:34-45
// Kept: embedder service. The glyph metrics and advances Chromium reads from
// the platform SkTypeface/SkFont (skia_text_metrics.cc); Raster implements it
// over Skia so font_engine names no Skia.
pub trait FontBackend: Send + Sync {
    fn MetricPolicy(&self) -> FontMetricPolicy {
        FontMetricPolicy::default()
    }
    /// Whether this strike supplies advances for the requested render style.
    /// A file-backed face can instead use its unhinted OpenType advances.
    fn UseStrikeAdvances(&self, _rendering: crate::description::TextRenderingMode) -> bool {
        true
    }
    /// Mirrors the configured strike's SkFont::isSubpixel().
    fn ShouldSubpixelPosition(&self, _size: f32, _bold: bool, _italic: bool) -> bool {
        true
    }
    fn Metrics(
        &self,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> FontBackendMetrics;
    fn GlyphMetrics(
        &self,
        glyph: u16,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> FontBackendGlyphMetrics;
    /// Source: skia/skia_text_metrics.cc:198-205 SkFontGetWidthForGlyph.
    ///
    /// A glyph's advance for SimpleFontData::WidthForGlyph, without the ink
    /// bounds GlyphMetrics also computes. Skia backends override this.
    fn GlyphWidth(
        &self,
        glyph: u16,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> f32 {
        self.GlyphMetrics(glyph, size, synthetic_bold, synthetic_italic)
            .advance
    }
    /// Source: skia/skia_text_metrics.cc SkFontGetGlyphWidthForHarfBuzz.
    ///
    /// Shaping asks the selected platform strike for advances before GPOS is
    /// applied. Backends that can query width without computing ink bounds
    /// should override this hot path.
    fn GlyphAdvanceForShaping(
        &self,
        glyph: u16,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> f32 {
        self.GlyphMetrics(glyph, size, synthetic_bold, synthetic_italic)
            .advance
    }
    /// Source: skia/skia_text_metrics.cc:38-72.
    ///
    /// HarfBuzz normally requests a whole glyph run at once. Keep that batch
    /// boundary in the platform abstraction so Skia can resolve every width
    /// from one strike, exactly as Blink does. Non-Skia backends retain the
    /// scalar fallback.
    fn GlyphAdvancesForShaping(
        &self,
        glyphs: &[u16],
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
        advances: &mut [f32],
    ) {
        assert_eq!(glyphs.len(), advances.len());
        for (advance, glyph) in advances.iter_mut().zip(glyphs) {
            *advance = self.GlyphAdvanceForShaping(*glyph, size, synthetic_bold, synthetic_italic);
        }
    }
    fn WithVariations(&self, variations: &[FontVariation]) -> Arc<dyn FontBackend>;
}

// cpp: font_engine/fonts/font_backend.h:47-56
// Kept: embedder service. Creates the FontBackend for an admitted face;
// the embedding passes it to FontEngine::new (Raster implements it).
pub trait IFontRasterEngine: Send + Sync {
    /// A platform typeface belongs to one collection entry. The backing
    /// bytes alone do not identify the strike selected for this face.
    fn Supports(&self, _face: &crate::FontFace) -> bool {
        true
    }

    /// The face is borrowed from the active catalog. A retained strike
    /// may share its backing bytes across documents.
    fn Create(&self, face: &crate::FontFace) -> Arc<dyn FontBackend>;
}
