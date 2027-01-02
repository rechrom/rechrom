//! The full assembly is the sole place that selects built-in implementations.
use super::components::{
    FontComponents, FontRun, IFontMatchingEngine, IFontShapingEngine, Utf16Run,
};
use crate::resolver::{FontFace, FontRequest};
use font_contracts::matching::FontSelectionAlgorithm;
use crate::text::implementation::harfrust_shaper::shape_utf16;
use std::{cmp::Ordering, sync::Arc};

impl Default for FontComponents {
    fn default() -> Self {
        Self {
            typefaces: Some(Arc::new(crate::embedder::TypefaceEngine)),
            matching: Some(Arc::new(FontMatchingEngine)),
            shaping: Some(Arc::new(FontShapingEngine)),
            raster: None,
            outlines: foundation::WEB_MODULES
                .svg
                .map(|_| Arc::new(crate::embedder::FontOutlineEngine) as _),
        }
    }
}

pub struct FontMatchingEngine;

impl IFontMatchingEngine for FontMatchingEngine {
    fn Compare(&self, request: &FontRequest<'_>, a: &FontFace, b: &FontFace) -> Ordering {
        use crate::description::{kNormalWidthValue, FontSelectionRange};
        let stretch = request
            .base_description
            .map_or(kNormalWidthValue, |d| d.Stretch());
        let selection = FontSelectionAlgorithm::new(stretch, request.weight, request.italic);
        let rank = |face: &FontFace| {
            let width = face
                .width_range
                .unwrap_or(FontSelectionRange::single(kNormalWidthValue));
            match face.weight_range {
                Some(range) => selection.RankRange(width, range, face.italic),
                None => selection.RankWeight(width, face.weight, face.italic),
            }
        };
        // Both the catalog and the request validate finite CSS weights.
        rank(a).partial_cmp(&rank(b)).expect("finite font weight")
    }
}

pub struct FontShapingEngine;

impl FontShapingEngine {
    // Native faces already carry their HarfRust instance. For another
    // provider, open its shared source lazily, once per sized face.
    fn ShapingFont(
        face: &crate::fonts::shaping::harfbuzz_face::HarfBuzzFace,
    ) -> &crate::OpenTypeFont {
        use crate::OpenTypeFont;
        use std::any::Any;
        let raw = face.Font();
        if let Some(native) = (raw as &dyn Any).downcast_ref::<OpenTypeFont>() {
            return native;
        }
        face.shaping_font
            .get_or_init(|| {
                let mut font = OpenTypeFont::try_new_shared(
                    raw.Source().clone(),
                    raw.FaceIndex(),
                    raw.Size(),
                    raw.Variations(),
                )
                .expect("HarfRust requires a compatible typeface source");
                font.SetSpecifiedSize(raw.SpecifiedSize());
                Box::new(font)
            })
            .downcast_ref::<OpenTypeFont>()
            .expect("HarfRust face cache")
    }
}

impl IFontShapingEngine for FontShapingEngine {
    fn Shape(&self, run: &FontRun<'_>) -> Utf16Run {
        // harfbuzz_shaper.cc ShapeRange / HarfBuzzFace::GetScaledFont.
        let face = unsafe { run.platform.GetHarfBuzzFace().as_ref() }
            .expect("HarfBuzz face allocation failed");
        let font = Self::ShapingFont(face);
        let (scale, funcs) = if run.use_parent {
            (font.Scale(), None)
        } else {
            (face.ScaledFontScale(), face.ScaledFontFuncs())
        };
        let mut result = shape_utf16(
            font,
            scale,
            funcs,
            run.text,
            run.range.start,
            run.range.end,
            run.direction,
            run.language,
            run.script,
            run.features,
        );
        if !face.ShouldSubpixelPosition() {
            crate::fonts::shaping::harfbuzz_shaper::RoundHarfBuzzBufferPositions(&mut result);
        }
        result
    }
}
