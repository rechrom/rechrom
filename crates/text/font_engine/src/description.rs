//! `font_engine::description`: font description and resolved-font values
//! (third_party/blink/renderer/platform/fonts at Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Style builds FontDescription
//! from the cascade; Layout and Paint read Font, metrics and SimpleFontData.

pub use font_contracts::description::*;
/// The resolved Font (FontEngine::ResolveFont). Layout and Paint read it.
pub use crate::fonts::font::Font;
/// Blink's FontSelector, which `Font::new_with_selector` resolves through.
/// The layout pass implements it on its font resolvers and installs the
/// current one with `FontSelectorScope`.
pub use crate::fonts::font_selector::{FontSelector, FontSelectorScope};
/// Fallback role and priority of a face. Browser's system font provider
/// and Layout read them.
pub use crate::fonts::font_fallback_metadata::{FontFallbackMetadata, FontFallbackRole};
pub use crate::fonts::font_fallback_priority::FontFallbackPriority;
/// Glyph id. Layout and Paint read it.
pub use crate::fonts::glyph::Glyph;
/// SimpleFontData, borrowed from the engine through a resolved Font.
/// Layout, Paint and Raster read it; they never own one.
pub use crate::fonts::simple_font_data::SimpleFontData;
/// A face's variation axis values. Raster and Paint read them.
pub use crate::fonts::font_backend::FontVariation;
/// Smoothing request of a FontRequest. Layout passes it.
pub use crate::resolver::FontSmoothing;
/// Decoded faces, their unicode-range and the resolved catalog. Document
/// resources build faces; Layout, Paint and Raster read the catalog.
pub use crate::resolver::{FontFace, FontFaceCatalog, FontUnicodeRange};
/// `FontEngine::ResolveFont`'s request. Layout's font adapter builds it.
pub use crate::resolver::FontRequest;
