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
/// Platform font settings the embedding queries once (FontCache statics on
/// Windows: menu/caption/status fonts, ANSI code page, antialias/LCD).
/// Style reads the system fonts, Raster the text rendering flags.
pub use crate::fonts::font_cache_win::{SystemFontMetrics, SystemFontSettings};
