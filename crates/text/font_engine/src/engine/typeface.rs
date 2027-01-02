//! A catalog face is opened once. Sized instances share its backing and
//! identity, while a platform strike remains an independent raster service.
use crate::resolver::FontFace;
use crate::text::implementation::opentype_font::{FontMetric, GlyphExtents};
use crate::{FontVariation, SharedFontBytes};
use std::{any::Any, sync::Arc};

/// Called on first use of a validated, admitted catalog entry. The returned
/// instance is the prototype for all requested sizes and axis locations.
pub trait ITypefaceEngine: Send + Sync {
    fn Open(&self, face: &FontFace) -> Arc<dyn ITypeface>;
}

/// Immutable face at one CSS size and variation location. Use a stable,
/// nonzero identity across sizes, unique among admitted faces. Horizontal
/// advances are positive to the right, vertical advances are negative down.
/// Tables and coordinates are borrowed for the lifetime of this instance.
pub trait ITypeface: Any + Send + Sync {
    fn Instance(
        &self,
        size: f64,
        specified_size: f64,
        variations: &[FontVariation],
    ) -> Arc<dyn ITypeface>;
    fn Source(&self) -> &SharedFontBytes;
    fn FaceIndex(&self) -> u32;
    fn FaceIdentity(&self) -> u32;
    fn Size(&self) -> f64;
    fn SpecifiedSize(&self) -> f64;
    fn Variations(&self) -> &[FontVariation];
    fn FamilyName(&self) -> String;
    fn PostScriptName(&self) -> String {
        String::new()
    }
    fn UnitsPerEm(&self) -> u32;
    fn GlyphCount(&self) -> u32;
    fn GlyphForCharacter(&self, scalar: u32) -> Option<u32>;
    fn Metric(&self, metric: FontMetric) -> Option<f64>;
    fn HorizontalAdvance(&self, glyph: u32) -> f64;
    fn VerticalAdvance(&self, glyph: u32) -> f64;
    /// A platform strike, when present, supplies ink bounds first.
    fn Extents(&self, _glyph: u32) -> Option<GlyphExtents> {
        None
    }
    /// Streamless platform typefaces may have no OpenType tables.
    fn Table(&self, _tag: &[u8; 4]) -> Option<&[u8]> {
        None
    }
    /// SkTypeface::getVariationDesignParameters, for an axis of a
    /// variable typeface. Opaque platform faces may expose no design data.
    fn VariationAxisRange(&self, _tag: u32) -> Option<crate::description::FontSelectionRange> {
        None
    }
    /// Default design coordinate, independent of the selected instance.
    fn VariationAxisDefault(&self, _tag: u32) -> Option<f32> {
        None
    }
    fn HasVariationAxis(&self, _tag: u32) -> bool {
        false
    }
    fn HasVariationSequence(&self, _base: u32, _selector: u32) -> bool {
        false
    }
    fn UsesOpenTypeHorizontalAdvances(&self) -> bool {
        false
    }
}
