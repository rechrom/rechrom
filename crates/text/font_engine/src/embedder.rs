//! `font_engine::embedder`: services the embedding injects into the engine
//! and the small font services it calls outside a document lifecycle
//! (Chromium platform/fonts backends and gfx text helpers at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).

pub use crate::engine::typeface::{ITypeface, ITypefaceEngine};
pub use crate::text::implementation::opentype_font::{TypefaceEngine, TypefaceMetricsEngine};
pub use crate::engine::components::{
    FontComponents, FontFeatureRange, FontRun,
    IFontMatchingEngine, IFontShapingEngine, Utf16Glyph, Utf16Run,
};
pub use crate::engine::defaults::{FontMatchingEngine, FontShapingEngine};
pub use crate::engine::style::{FontMetricsEngine, TextMeasurementEngine};
pub use font_contracts::{IFontMetricsEngine, ITextMeasurementEngine, StyleFontResult};

/// The glyph backend the engine samples metrics through. Browser and Raster
/// implement it through `FontComponents::raster`.
pub use crate::fonts::font_backend::{
    FontBackend, IFontRasterEngine, FontBackendGlyphMetrics, FontBackendMetrics, FontMetricPolicy,
};
/// Face bytes shared by `Arc` (or mapped). Browser's providers and Raster
/// hold them.
pub use font_contracts::resources::{PlatformFont, SharedFontBytes};
/// Attach a platform typeface to validated, decoded font data. Return None
/// to keep the original face. The loader retains its unmodified resource.
pub type FontDataFactory = dyn Fn(&SharedFontBytes) -> Option<SharedFontBytes> + Send + Sync;

/// OpenType face parser and its metric values. Raster and Paint read glyph
/// outlines and metrics; Layout's boundary reads `FontMetric`.
pub use crate::text::implementation::opentype_font::{
    FontMetric, GlyphExtents, OpenTypeFont, OpenTypeVariation,
};
/// Clip-text outline API (background-clip: text glyph outlines). Prepaint
/// and Raster call it.
pub use crate::clip_text_outline::FontOutlineEngine;
pub use font_contracts::paint::{
    ClipTextRequest, IFontOutlineEngine, OutlineCommand, OutlineVerb, OutlinedGlyph,
};
/// Direction of a clip-text / plain shaping request. Prepaint and Raster pass it.
pub use crate::text::implementation::harfrust_shaper::TextDirection;
/// Plain text painting for browser UI (drag labels, tooltips), outside a
/// document. Browser calls it.
pub use crate::plain_text_painter::{DragLabelSystemFontFamily, PlainTextPainter};
pub use font_contracts::paint::{PlainTextGlyph, PlainTextGlyphRun, PlainTextPaint};
/// gfx::ElideText-style truncation. Browser chrome calls it.
pub use crate::string_truncator::{TruncateString, Truncation};

/// Validate decoded bytes entering the font subsystem.
///
/// WOFF/WOFF2 decoding and OTS sanitization happen at DecodeEngine's
/// WebFontDecoder boundary. FontEngine only accepts the resulting OpenType
/// data and verifies that its shaping implementation can open it. Document
/// resources call it before building a `FontFaceState::Ready` face.
pub fn AcceptDecodedWebFont(bytes: Vec<u8>) -> std::io::Result<std::sync::Arc<[u8]>> {
    validate_decoded_font(&bytes)?;
    Ok(bytes.into())
}

/// Publish a single shared backing for all users of this decoded face.
pub fn AcceptDecodedWebFontIn(
    bytes: Vec<u8>,
    owner: &memory_allocator::MemoryAllocator,
) -> std::io::Result<SharedFontBytes> {
    validate_decoded_font(&bytes)?;
    Ok(SharedFontBytes::from_decoded(bytes, owner))
}

fn validate_decoded_font(bytes: &[u8]) -> std::io::Result<()> {
    if bytes.is_empty() {
        return Err(std::io::Error::other("empty font resource"));
    }
    let validated = std::panic::catch_unwind(|| OpenTypeFont::new(bytes, 0, 1.0, &[]));
    match validated {
        Ok(_) => Ok(()),
        Err(error) => {
            let message = error
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| error.downcast_ref::<&str>().copied());
            match message {
                Some(
                    message @ ("invalid OpenType font request"
                    | "invalid OpenType font or face index"
                    | "font contains no glyphs"),
                ) => Err(std::io::Error::other(message.to_owned())),
                Some("HarfBuzz allocation failed") => Err(std::io::Error::other("std::bad_alloc")),
                _ => std::panic::resume_unwind(error),
            }
        }
    }
}
