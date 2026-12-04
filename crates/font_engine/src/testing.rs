//! `font_engine::testing`: test fixtures only. Production code never names
//! this topic.

/// Builds a minimal valid OpenType face with one rectangle glyph (optional
/// name, MATH and web-font tables). Tests load it as a deterministic face.
pub use crate::minimal_font::Build as BuildMinimalFont;
