//! The Window's view values: inner/outer size, devicePixelRatio and the
//! injected media preferences, and matchMedia's evaluation over them
//! (core/frame/local_dom_window.cc, core/css/media_query_list.cc,
//! core/css/media_values_cached.cc). Moved from
//! crates/webapi/webapi/src/window_bindings.rs. The bindings never query
//! platform APIs; Page injects every value through `WebApiMutation`.

use style::media_queries::forced_colors::ForcedColors;
use style::PreferredColorScheme;

/// A parsed media query list (core/css/media_list.h MediaQuerySet), as
/// MediaQuerySet::Create / ParseMediaQuerySet produces it.
pub type MediaQuerySet = style::media_queries::media_query_set::MediaQuerySet<
    style::css_numeric_literal_value::CSSNumericLiteralValue,
>;

#[derive(Clone)]
pub struct WindowViewport {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub preferred_color_scheme: PreferredColorScheme,
    pub prefers_reduced_motion: bool,
    pub forced_colors: ForcedColors,
}

impl Default for WindowViewport {
    fn default() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            preferred_color_scheme: PreferredColorScheme::kLight,
            prefers_reduced_motion: false,
            forced_colors: ForcedColors::kNone,
        }
    }
}

impl WindowViewport {
    pub fn SetViewport(&mut self, width: f64, height: f64, scale: f64) {
        self.width = width;
        self.height = height;
        self.scale = scale;
    }

    /// MediaQueryList::matches for `query` against this Window's media
    /// values (the screen is the viewport).
    pub fn MediaQueryMatches(&self, query: &str) -> bool {
        use style::media_queries::media_query_backend::ParseMediaQuerySet;
        self.Evaluate(&ParseMediaQuerySet(query))
    }

    /// MediaQueryMatcher::Evaluate (core/css/media_query_matcher.cc): a
    /// parsed media query set against this Window's media values.
    pub fn Evaluate(&self, queries: &MediaQuerySet) -> bool {
        use style::media_queries::media_query_backend::ForMediaValues;
        use style::media_queries::{MediaValuesCached, MediaValuesCachedData};
        let values = MediaValuesCached::new(&MediaValuesCachedData {
            viewport_width: self.width,
            viewport_height: self.height,
            small_viewport_width: self.width,
            small_viewport_height: self.height,
            large_viewport_width: self.width,
            large_viewport_height: self.height,
            dynamic_viewport_width: self.width,
            dynamic_viewport_height: self.height,
            device_width: self.width as i32,
            device_height: self.height as i32,
            device_pixel_ratio: self.scale as f32,
            media_type: foundation::String::from("screen"),
            preferred_color_scheme: self.preferred_color_scheme,
            prefers_reduced_motion: self.prefers_reduced_motion,
            forced_colors: self.forced_colors,
            scripting: style::media_queries::scripting::Scripting::kEnabled,
            ..Default::default()
        });
        ForMediaValues(&values).Eval(queries)
    }
}
