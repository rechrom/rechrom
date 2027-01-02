//! Skia's strike for FontEngine. Measurement and replay share typeface
//! creation, render settings, collection indices and variation coordinates.

use crate::commands::{self as command, DrawCommand};
use crate::replay::{create_raster_typeface, needs_sized_typeface, FontRenderSettings};
use skia::src::core::SkFont::SkFont;
use std::sync::Arc;

/// Source: third_party/blink/renderer/platform/fonts/simple_font_data.cc and
/// third_party/blink/renderer/platform/fonts/skia/skia_text_metrics.cc.
///
/// Blink shapes text with widths from the same configured
/// SkFont strike that later rasterizes it.  The immutable font-engine package
/// keeps this host implementation behind IFontRasterEngine so Layout does not
/// acquire a dependency on Raster or Skia.
pub struct FontRasterBackendFactory {
    // FontEngine is Document-scoped, while Chromium's FontPlatformData cache
    // survives Document replacement. Keep the platform backend cache on this
    // Page-domain factory so navigation neither copies the same multi-megabyte
    // system fonts nor constructs another retained CoreText/Skia typeface.
    // Bound it like Chromium's purgeable font cache so unrelated web fonts do
    // not accumulate for the lifetime of a tab.
    backends: std::sync::Mutex<std::collections::VecDeque<Arc<SkiaFontBackend>>>,
    // The QuerySystemForRenderStyle inputs every strike this factory creates
    // is configured with, so metrics use the SkFont that later rasterizes.
    render_settings: FontRenderSettings,
}

impl FontRasterBackendFactory {
    pub fn new(render_settings: FontRenderSettings) -> Self {
        Self {
            backends: Default::default(),
            render_settings,
        }
    }
}

struct SkiaFontBackend {
    render_settings: FontRenderSettings,
    bytes: font_engine::embedder::SharedFontBytes,
    face_index: u32,
    resolved_family: Arc<str>,
    variations: Vec<font_engine::description::FontVariation>,
    typeface: Option<skia::src::core::SkTypeface::SkTypefaceRef>,
    size_dependent_typefaces:
        Arc<std::sync::Mutex<Vec<(u32, skia::src::core::SkTypeface::SkTypefaceRef)>>>,
}

impl SkiaFontBackend {
    fn CreateTypeface(
        bytes: &font_engine::embedder::SharedFontBytes,
        face_index: u32,
        resolved_family: &str,
        variations: &[font_engine::description::FontVariation],
        size: f32,
    ) -> skia::src::core::SkTypeface::SkTypefaceRef {
        let mut item = DrawCommand::default();
        item.font_size = f64::from(size);
        item.font_variations = variations
            .iter()
            .map(|axis| command::FontVariation {
                tag: axis.tag,
                value: axis.value,
            })
            .collect();
        let face = command::FontFace {
            family: "",
            resolved_family,
            weight: 400.0,
            italic: false,
            bytes: &bytes[..],
            // The typeface shares the selected face's bytes (FontPlatformData
            // retains its SkTypeface over the same font data).
            bytes_owner: Some(Arc::new(bytes.clone())),
            face_index,
            variations: Vec::new(),
        };
        create_raster_typeface(&item, &face, &item.font_variations)
            .expect("font selection admitted an invalid Skia typeface")
    }

    fn New(
        render_settings: FontRenderSettings,
        bytes: font_engine::embedder::SharedFontBytes,
        face_index: u32,
        resolved_family: Arc<str>,
        variations: Vec<font_engine::description::FontVariation>,
    ) -> Self {
        let size_dependent = needs_sized_typeface(&bytes, face_index, Some(&bytes));
        let typeface = (!size_dependent)
            .then(|| Self::CreateTypeface(&bytes, face_index, &resolved_family, &variations, 12.0));
        Self {
            render_settings,
            bytes,
            face_index,
            resolved_family,
            variations,
            typeface,
            size_dependent_typefaces: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    fn Typeface(&self, size: f32) -> skia::src::core::SkTypeface::SkTypefaceRef {
        if let Some(typeface) = &self.typeface {
            return typeface.clone();
        }
        let key = size.to_bits();
        let mut entries = self
            .size_dependent_typefaces
            .lock()
            .expect("size-dependent typeface cache poisoned");
        if let Some((_, typeface)) = entries.iter().find(|(bits, _)| *bits == key) {
            return typeface.clone();
        }
        let typeface = Self::CreateTypeface(
            &self.bytes,
            self.face_index,
            &self.resolved_family,
            &self.variations,
            size,
        );
        if entries.len() >= 8 {
            entries.remove(0);
        }
        entries.push((key, typeface.clone()));
        typeface
    }

    fn Font(&self, size: f32, synthetic_bold: bool, synthetic_italic: bool) -> SkFont {
        let mut font = SkFont::with_size(Some(self.Typeface(size)), size);
        font.setEmbolden(synthetic_bold);
        font.setSkewX(if synthetic_italic { -0.25 } else { 0.0 });
        self.render_settings.ConfigureFont(&mut font, None);
        #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
        if let Some(subpixel) = self.bytes.subpixel_positioning(self.face_index) {
            font.setSubpixel(subpixel);
        }
        font
    }
}

impl font_engine::embedder::IFontRasterEngine for FontRasterBackendFactory {
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
    fn Supports(&self, face: &font_engine::description::FontFace) -> bool {
        face.bytes.platform_font().is_some()
    }

    #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
    fn Supports(&self, face: &font_engine::description::FontFace) -> bool {
        // Match create_raster_typeface's retained selection, including
        // downloaded fonts. Only opaque system fonts have a platform cmap.
        face.bytes
            .platform_typeface::<skia::src::core::SkTypeface::SkTypefaceRef>(face.face_index)
            .is_some()
    }

    fn Create(
        &self,
        face: &font_engine::description::FontFace,
    ) -> Arc<dyn font_engine::embedder::FontBackend> {
        let bytes = &face.bytes;
        let face_index = face.face_index;
        let resolved_family = face.resolved_family.as_str();
        let variations = face.variations.as_slice();
        const CAPACITY: usize = 128;
        let mut backends = self.backends.lock().expect("font backend cache poisoned");
        if let Some(index) = backends.iter().position(|backend| {
            font_engine::embedder::SharedFontBytes::ptr_eq(&backend.bytes, bytes)
                && backend.face_index == face_index
                && backend.resolved_family.as_ref() == resolved_family
                && backend.variations == variations
        }) {
            let backend = backends.remove(index).expect("font backend cache index");
            backends.push_back(backend.clone());
            return backend;
        }
        let backend = Arc::new(SkiaFontBackend::New(
            self.render_settings,
            bytes.clone(),
            face_index,
            Arc::from(resolved_family),
            variations.to_vec(),
        ));
        if backends.len() == CAPACITY {
            backends.pop_front();
        }
        backends.push_back(backend.clone());
        backend
    }
}

impl font_engine::embedder::FontBackend for SkiaFontBackend {
    fn MetricPolicy(&self) -> font_engine::embedder::FontMetricPolicy {
        self.render_settings.metric_policy
    }

    #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
    fn UseStrikeAdvances(&self, rendering: font_engine::description::TextRenderingMode) -> bool {
        // Blink font_platform_data.cc:240-252 disables hinting for
        // geometricPrecision. The Canvas strike uses the host's default
        // hinting. Use the file's linear advances for this style only.
        self.bytes.platform_font().is_some()
            || rendering != font_engine::description::TextRenderingMode::kGeometricPrecision
    }

    fn ShouldSubpixelPosition(&self, size: f32, bold: bool, italic: bool) -> bool {
        self.Font(size, bold, italic).isSubpixel()
    }

    fn Metrics(
        &self,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> font_engine::embedder::FontBackendMetrics {
        let font = self.Font(size, synthetic_bold, synthetic_italic);
        let mut metrics =
            unsafe { std::mem::zeroed::<skia::include::core::SkFontMetrics::SkFontMetrics>() };
        unsafe { font.getMetrics(Some(&mut metrics)) }
            .expect("Skia font strike metrics must be available");
        let mut underline_position = 0.0;
        let mut underline_thickness = 0.0;
        // On Windows the strike is SkScalerContext_DW, whose
        // generateFontMetrics (src/ports/SkScalerContext_win_dw.cpp:1848-1922)
        // reports fMaxCharWidth = fXMax - fXMin and no fAvgCharWidth itself.
        let (avg_char_width, max_char_width) = (metrics.fAvgCharWidth, metrics.fMaxCharWidth);
        // On Windows the strike's metrics already come from
        // SkScalerContext_DW::generateFontMetrics (DWRITE_FONT_METRICS scaled
        // by fTextSizeRender / designUnitsPerEm).
        let (ascent, descent, leading) = (-metrics.fAscent, metrics.fDescent, metrics.fLeading);
        font_engine::embedder::FontBackendMetrics {
            avg_char_width,
            max_char_width,
            x_min: metrics.fXMin,
            x_max: metrics.fXMax,
            ascent,
            descent,
            leading,
            x_height: metrics.fXHeight,
            cap_height: metrics.fCapHeight,
            has_underline_position: metrics.hasUnderlinePosition(&mut underline_position),
            has_underline_thickness: metrics.hasUnderlineThickness(&mut underline_thickness),
            underline_position,
            underline_thickness,
        }
    }

    fn GlyphMetrics(
        &self,
        glyph: u16,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> font_engine::embedder::FontBackendGlyphMetrics {
        // Source: skia/ext/skia_text_metrics.cc SkFontGetBoundsForGlyph.
        // Chromium measures ink bounds from the glyph outline only on Apple
        // platforms (and caches them there, SimpleFontData::BoundsForGlyph);
        // elsewhere it reads the strike's cached glyph bounds and rounds them
        // out for non-subpixel fonts. Building an outline per query made every
        // ink-overflow recalculation of SVG text rebuild glyph paths.
        let font = self.Font(size, synthetic_bold, synthetic_italic);
        #[cfg(target_vendor = "apple")]
        let (advance, bounds) = {
            let advance =
                unsafe { font.getWidth(glyph) }.expect("Skia glyph width must be available");
            let bounds = unsafe { font.getPath(glyph) }
                .expect("Skia glyph path query must succeed")
                .map(|path| *path.getBounds())
                .unwrap_or_else(|| {
                    unsafe { font.getGlyphBounds(glyph, None) }
                        .expect("Skia bitmap glyph bounds must be available")
                });
            (advance, bounds)
        };
        #[cfg(not(target_vendor = "apple"))]
        let (advance, bounds) = {
            let mut advance = 0.0;
            let mut bounds = skia::src::core::SkRect::SkRect::MakeEmpty();
            unsafe {
                font.getWidthsBounds(
                    &[glyph],
                    std::slice::from_mut(&mut advance),
                    std::slice::from_mut(&mut bounds),
                    None,
                )
            }
            .expect("Skia glyph metrics must be available");
            if !font.isSubpixel() {
                let mut rounded = bounds;
                bounds.roundOutRectTo(&mut rounded);
                bounds = rounded;
            }
            (advance, bounds)
        };
        font_engine::embedder::FontBackendGlyphMetrics {
            x: bounds.fLeft,
            y: bounds.fTop,
            width: bounds.width(),
            height: bounds.height(),
            advance,
        }
    }

    fn GlyphWidth(
        &self,
        glyph: u16,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> f32 {
        // Source: skia_text_metrics.cc:198-205 SkFontGetWidthForGlyph. Only the
        // advance; no outline is drawn for ink bounds.
        let font = self.Font(size, synthetic_bold, synthetic_italic);
        let width = unsafe { font.getWidth(glyph) }.expect("Skia glyph width must be available");
        if font.isSubpixel() {
            width
        } else {
            width.round()
        }
    }

    fn GlyphAdvanceForShaping(
        &self,
        glyph: u16,
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
    ) -> f32 {
        let font = self.Font(size, synthetic_bold, synthetic_italic);
        // Chromium skia_text_metrics.cc:17-35 reads the cached strike, not
        // SkFont's convenience width path.
        let width = unsafe { font.makeStrikeRef() }
            .expect("Skia shaping strike must be available")
            .getWidth(glyph);
        if font.isSubpixel() {
            width
        } else {
            width.round()
        }
    }

    fn GlyphAdvancesForShaping(
        &self,
        glyphs: &[u16],
        size: f32,
        synthetic_bold: bool,
        synthetic_italic: bool,
        advances: &mut [f32],
    ) {
        assert_eq!(glyphs.len(), advances.len());
        let font = self.Font(size, synthetic_bold, synthetic_italic);
        // Chromium skia_text_metrics.cc:38-72 and harfbuzz_face.cc:254-269:
        // resolve the entire HarfBuzz request against one strike before its
        // widths are converted in place to 16.16 positions.
        unsafe { font.makeStrikeRef() }
            .expect("Skia shaping strike must be available")
            .getWidths(glyphs, advances);
        if !font.isSubpixel() {
            for advance in advances {
                *advance = advance.round();
            }
        }
    }

    fn WithVariations(
        &self,
        variations: &[font_engine::description::FontVariation],
    ) -> Arc<dyn font_engine::embedder::FontBackend> {
        // FontPlatformData retains the selected SkTypeface when the resolved
        // axis coordinates are unchanged. In particular, system font catalog
        // defaults pass through ResolveFontVariations unchanged; rebuilding
        // the same CTFont here blocks first layout on another full font open.
        if variations == self.variations {
            return Arc::new(Self {
                render_settings: self.render_settings,
                bytes: self.bytes.clone(),
                face_index: self.face_index,
                resolved_family: self.resolved_family.clone(),
                variations: self.variations.clone(),
                typeface: self.typeface.clone(),
                size_dependent_typefaces: self.size_dependent_typefaces.clone(),
            });
        }
        Arc::new(Self::New(
            self.render_settings,
            self.bytes.clone(),
            self.face_index,
            self.resolved_family.clone(),
            variations.to_vec(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_backend_factory_reuses_a_shared_face_across_documents() {
        let bytes = font_engine::embedder::SharedFontBytes::from(
            include_bytes!("../../../../../../assets/fonts/Roboto-Regular.ttf").as_slice(),
        );
        let factory = FontRasterBackendFactory::new(FontRenderSettings::default());
        let face = font_engine::description::FontFace {
            bytes,
            resolved_family: "Roboto".into(),
            metrics_family: "Roboto".into(),
            ..Default::default()
        };
        let create = || font_engine::embedder::IFontRasterEngine::Create(&factory, &face);

        let first = create();
        let second = create();
        assert!(Arc::ptr_eq(&first, &second));
    }
}
