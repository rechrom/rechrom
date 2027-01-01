//! `font_engine::system`: the platform font discovery contract. The
//! embedding (browser's per-OS system font providers) implements
//! `SystemFontProvider` and answers the engine's versioned requests; the
//! engine itself makes no OS call (Chromium FontCache's platform lookups,
//! third_party/blink/renderer/platform/fonts/font_cache.h at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15, done outside compute).

/// The host provider. Browser implements it per OS.
pub use crate::system_fonts::SystemFontProvider;
/// Requests the engine emits in `FontPending`, and their answers. Browser's
/// font session routes them to the provider.
pub use crate::system_fonts::{
    FontContextVersion, FontPresentation, SystemFontAnswer, SystemFontFace, SystemFontFaceId,
    SystemFontQuery, SystemFontRequest, SystemFontResponse,
};
/// Shared collector of glyph fallback misses and web-font requests. Page
/// binds it; Layout's synchronous adapter records into it.
pub use crate::system_fonts::FontQueryCollector;
/// The result of `FontEngine::CompleteSystemQueries`, the door through which
/// the embedding completes those misses with its provider.
pub use crate::system_fonts::FontCompletion;
/// A document web font registered with the collector. Document resources
/// build it.
pub use crate::web_fonts::WebFontFace;
/// The family match and FontSelectionAlgorithm weight rank of the
/// FontFaceCache (core/css/font_face_cache.cc:203-254), which the Document's
/// FontFaceSet::load / check select its faces with (dom's font_loading),
/// as the engine selects the registered web fonts.
pub use crate::resolver::{EqualFamilyName, FontWeightRangeRank, FontWeightRank};
/// Platform font settings the embedding queries once (FontCache statics on
/// Windows: menu/caption/status fonts, ANSI code page, antialias/LCD).
/// Style reads the system fonts, Raster the text rendering flags.
pub use crate::fonts::font_cache_win::{SystemFontMetrics, SystemFontSettings};

impl FontPresentation {
    /// Single-scalar lookup for platforms whose font cascade is queried by
    /// character. Keep the whole UTF-16 slice for shaping and contextual hosts.
    /// FontFallbackIterator::FallbackPriorityFont / UniqueSystemFontForHintList
    /// (font_fallback_iterator.cc:231-281).
    pub fn FallbackCharacter(self, text: &[u16]) -> Option<char> {
        use crate::fonts::font_fallback_iterator::FontFallbackIterator;
        let mut characters = char::decode_utf16(text.iter().copied())
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER) as u32);
        if self == Self::Emoji || text.len() == 1 {
            return char::from_u32(characters.next()?);
        }
        let hints: Vec<_> = characters.collect();
        if hints.is_empty() {
            return None;
        }
        char::from_u32(hints[FontFallbackIterator::ChooseHintIndex(&hints)])
    }
}
