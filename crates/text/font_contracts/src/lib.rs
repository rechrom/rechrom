//! Font values, CSS matching, shared face resources and service contracts.
//! FontEngine owns selection caches, shaping and outline extraction.
#![feature(allocator_api)]
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use description::{FontDescription, FontMetrics};
use std::sync::Arc;
use system::SystemFontSettings;
use text_properties::layout_locale::LayoutLocale;

pub mod description;
pub mod font_baseline;
pub mod font_description;
pub mod font_family;
pub mod font_features;
pub mod font_height;
pub mod font_metrics;
pub mod font_optical_sizing;
pub mod font_orientation;
pub mod font_palette;
pub mod font_selection_types;
pub mod font_settings;
pub mod font_size_adjust;
pub mod font_smoothing_mode;
pub mod font_variant_alternates;
pub mod font_variant_east_asian;
pub mod font_variant_emoji;
pub mod font_variant_numeric;
pub mod font_vertical_position_type;
pub mod font_width_variant;
pub mod matching;
pub mod paint;
pub mod resources;
mod shared_font_bytes;
pub mod resolved_font_features;
mod style_font;
pub use style_font::IStyleFont;
pub mod system;
pub mod text_rendering_mode;
pub mod text_spacing_trim;
pub mod typesetting_features;

/// A pending answer is retried after the provider admits new faces.
pub enum StyleFontResult<T> {
    Ready(T),
    Pending,
    Unavailable,
}

pub trait IFontMetricsEngine {
    fn GetMetrics(&self, description: &FontDescription) -> StyleFontResult<FontMetrics>;

    fn MathScriptScales(
        &self,
        _description: &FontDescription,
    ) -> StyleFontResult<Option<(f32, f32)>> {
        StyleFontResult::Ready(None)
    }

    fn SystemFontSettings(&self) -> Option<Arc<SystemFontSettings>> {
        None
    }
}

/// core/layout/text_utils.cc:14-24. Borrow the original UTF-16 text.
pub trait ITextMeasurementEngine {
    fn TextWidth(
        &self,
        description: &FontDescription,
        text: &[u16],
        directional_override: bool,
    ) -> StyleFontResult<f32>;
}
