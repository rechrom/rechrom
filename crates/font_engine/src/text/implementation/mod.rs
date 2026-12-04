//! The HarfRust shaping and OpenType table readers that back
//! platform/fonts. Chromium platform/text (break iterators, bidi, character
//! properties, hyphenation, LayoutLocale) lives in the `text_break` crate.
pub mod harfrust_shaper;
pub mod harfbuzz_shaper;
pub mod opentype_font;
pub(crate) mod opentype_layout;
