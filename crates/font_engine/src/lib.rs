#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
//! FontEngine: Chromium platform/fonts (font selection, fallback, shaping
//! caches) as one retained engine.
//!
//! Outside code names only the root doors and the topics:
//! - root: `FontEngine` (doors `Apply`, `Query`, `Shape`, `GetMetrics`,
//!   `MeasureTextForStyle`, `ResolveFont`, `ResolvedFaces`,
//!   `PrepareSystemQuery`, `TakeMetrics`), `FontEngineQuery`,
//!   `FontEngineHandle`, `FontEngineMetrics`, `FontCompute`, `FontPending`,
//!   `FontError`;
//! - `mutation`: the `Apply` inputs;
//! - `shaping`: the shaping outputs Layout reads;
//! - `description`: FontDescription, Font and the font value types;
//! - `system`: the platform discovery contract;
//! - `embedder`: injected backends and browser-side font services;
//! - `testing`: test fixtures.
//!
//! Every other module is crate-private.

pub mod description;
pub mod embedder;
pub mod mutation;
pub mod shaping;
pub mod system;
#[doc(hidden)]
pub mod testing;

pub use engine::{
    FontCompute, FontEngine, FontEngineHandle, FontEngineMetrics, FontEngineQuery, FontError,
    FontPending,
};

pub(crate) mod clip_text_outline;
pub(crate) mod engine;
pub(crate) mod font_family_names;
pub(crate) mod fonts;
pub(crate) mod minimal_font;
pub(crate) mod plain_text_painter;
pub(crate) mod resolver;
pub(crate) mod shared_font_bytes;
pub(crate) mod string_truncator;
pub(crate) mod system_fonts;
pub(crate) mod text;
pub(crate) mod text_shaper;
mod web_fonts;
// Ports of Chromium's platform/fonts shaping unit tests (crate internals).
#[cfg(test)]
mod tests;

// Crate-internal shorthands for the root paths the translated modules use.
pub(crate) use engine::FontShapeRequest;
pub(crate) use resolver::{FontFace, FontUnicodeRange};
pub(crate) use shared_font_bytes::SharedFontBytes;
pub(crate) use system_fonts::{FontQueryCollector, SystemFontFace, SystemFontFaceId};
pub(crate) use text::implementation::opentype_font::{OpenTypeFont, OpenTypeVariation};
pub(crate) use text_break::layout_locale::LayoutLocale;
pub(crate) use text_shaper::TextDirection;
pub(crate) use web_fonts::WebFontFace;

pub(crate) use fonts::font::Font;
pub(crate) use fonts::font_backend::{
    FontBackend, FontBackendFactory, FontBackendGlyphMetrics, FontBackendMetrics, FontVariation,
};
pub(crate) use fonts::font_description::FontDescription;
pub(crate) use fonts::font_fallback_metadata::{FontFallbackMetadata, FontFallbackRole};
pub(crate) use fonts::font_fallback_priority::FontFallbackPriority;
pub(crate) use fonts::font_family::{FontFamily, FontFamilyType, SharedFontFamily};
pub(crate) use fonts::font_metrics::FontMetrics;
pub(crate) use fonts::font_orientation::FontOrientation;
pub(crate) use fonts::font_platform_data::FontPlatformData;
pub(crate) use fonts::font_selection_types::FontSelectionValue;
pub(crate) use fonts::font_smoothing_mode::FontSmoothingMode;
pub(crate) use fonts::resolved_font_features::ResolvedFontFeatures;
pub(crate) use fonts::shaping::font_features::FontFeatureValue;
pub(crate) use fonts::shaping::forward::HarfBuzzShaper;
pub(crate) use fonts::shaping::run_segmenter_types::RunSegmenterRange;
pub(crate) use fonts::shaping::shape_options::ShapeOptions;
pub(crate) use fonts::shaping::shape_result::ShapeResult;
pub(crate) use fonts::simple_font_data::SimpleFontData;
