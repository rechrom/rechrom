//! The Window's view values: inner/outer size, devicePixelRatio and the
//! injected media preferences, and matchMedia's evaluation over them
//! (core/frame/local_dom_window.cc, core/css/media_query_list.cc,
//! core/css/media_values_cached.cc). Moved from
//! crates/script/webapi/webapi/src/window_bindings.rs. The bindings never query
//! platform APIs; Page injects every value through `WebApiMutation`.

use style::media_queries::forced_colors::ForcedColors;
use style::media_queries::web_preferences::PointerDeviceSettings;
use style::PreferredColorScheme;

/// A parsed media query list (core/css/media_list.h MediaQuerySet), as
/// MediaQuerySet::Create / ParseMediaQuerySet produces it.
pub type MediaQuerySet = style::media_queries::media_query_set::MediaQuerySet<
    style::css_numeric_literal_value::CSSNumericLiteralValue,
>;

#[derive(Clone)]
pub struct WindowViewport {
    pub screen_info: Option<display_values::ScreenInfo>,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub preferred_color_scheme: PreferredColorScheme,
    pub prefers_reduced_motion: bool,
    pub forced_colors: ForcedColors,
    /// The frame's pointer-device Settings (primary/available pointer and
    /// hover types, maxTouchPoints), injected by the Page.
    pub pointer_device: PointerDeviceSettings,
}

impl Default for WindowViewport {
    fn default() -> Self {
        Self {
            screen_info: None,
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            preferred_color_scheme: PreferredColorScheme::kLight,
            prefers_reduced_motion: false,
            forced_colors: ForcedColors::kNone,
            pointer_device: PointerDeviceSettings::default(),
        }
    }
}

impl WindowViewport {
    /// Only an unbound Window lacks a widget. A viewport resize never
    /// changes an installed display, including in a nested LocalFrame.
    pub fn ScreenInfo(&self) -> display_values::ScreenInfo {
        self.screen_info.unwrap_or_else(|| display_values::ScreenInfo::new(
            display_values::ScreenRect::new(0, 0, self.width.round() as i32, self.height.round() as i32),
            self.scale,
        ))
    }

    pub fn SetViewport(&mut self, width: f64, height: f64, scale: f64) {
        self.width = width;
        self.height = height;
        self.scale = scale;
    }

    /// MediaQueryList::matches for `query` against this Window's media
    /// values and the widget's screen information.
    pub fn MediaQueryMatches(&self, query: &str) -> bool {
        use style::parser::media_query_parser::ParseMediaQuerySet;
        self.Evaluate(&ParseMediaQuerySet(query))
    }

    /// MediaQueryMatcher::Evaluate (core/css/media_query_matcher.cc): a
    /// parsed media query set against this Window's media values.
    /// Blink evaluates MediaValues::CreateDynamicIfFrameExists over the
    /// frame, the same MediaValues::Calculate* readers Style's
    /// MediaValuesCachedData(Document&) uses; build the values through that
    /// one constructor (FromFrame) so script and style agree on every
    /// feature (pointer, hover, scripting, ...).
    pub fn Evaluate(&self, queries: &MediaQuerySet) -> bool {
        use style::media_queries::MediaQueryEvaluator;
        use style::media_queries::{FrameMediaFacts, MediaValuesCached, MediaValuesCachedData};
        let values = MediaValuesCached::new(&MediaValuesCachedData::FromFrame(&FrameMediaFacts {
            screen_info: self.screen_info,
            viewport_width: self.width,
            viewport_height: self.height,
            device_pixel_ratio: self.scale as f32,
            preferred_color_scheme: self.preferred_color_scheme,
            prefers_reduced_motion: self.prefers_reduced_motion,
            forced_colors: self.forced_colors,
            pointer_device: self.pointer_device,
            ..Default::default()
        }));
        MediaQueryEvaluator::new(&values).Eval(queries)
    }
}
