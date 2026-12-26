// Copyright 2014 The Chromium Authors. BSD-style license.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: ui/events/gesture_detection/gesture_configuration.h:206-275.
use crate::host::input_preferences::ScrollPreferences;

#[derive(Clone, Debug)]
pub struct GestureProviderConfig {
    pub display_size: (i32, i32),
    pub use_scroll_view_gestures: bool,
    pub velocity_from_deliveries: bool,
    pub touch_slop: f32,
    pub stylus_slop: f32,
    pub double_tap_slop: f32,
    pub showpress_timeout_us: i64,
    pub shortpress_timeout_us: i64,
    pub longpress_timeout_us: i64,
    pub double_tap_timeout_us: i64,
    pub double_tap_min_time_us: i64,
    pub minimum_fling_velocity: f32,
    pub maximum_fling_velocity: f32,
    pub double_tap_enabled: bool,
    pub single_tap_repeat_interval: i32,
    pub span_slop: f32,
    pub min_scaling_span: f32,
    pub min_pinch_update_span_delta: f32,
}
impl Default for GestureProviderConfig {
    // gesture_configuration.h:206-275: generic desktop configuration.
    fn default() -> Self {
        Self {
            display_size: (0, 0),
            use_scroll_view_gestures: false,
            velocity_from_deliveries: false,
            touch_slop: 15.,
            stylus_slop: 20.,
            double_tap_slop: 20.,
            showpress_timeout_us: 150_000,
            shortpress_timeout_us: 400_000,
            longpress_timeout_us: 500_000,
            double_tap_timeout_us: 300_000,
            double_tap_min_time_us: 40_000,
            minimum_fling_velocity: 30.,
            maximum_fling_velocity: 17000.,
            double_tap_enabled: false,
            single_tap_repeat_interval: 3,
            span_slop: 30.,
            min_scaling_span: 125.,
            min_pinch_update_span_delta: 0.,
        }
    }
}

impl GestureProviderConfig {
    // gesture_provider_config_helper.cc:30-40, gesture_configuration_android.cc:47-66.
    pub(crate) fn ForWidget(scroll: ScrollPreferences) -> Self {
        let mut config = Self {
            use_scroll_view_gestures: scroll.use_scroll_view_gestures,
            velocity_from_deliveries: scroll.velocity_from_deliveries,
            ..Self::default()
        };
        if let Some(settings) = scroll.touch_thresholds {
            config.touch_slop = settings.touch_slop as f32;
            config.span_slop = config.touch_slop * 2.0;
            config.stylus_slop = config.touch_slop * 1.5;
            config.minimum_fling_velocity = settings.minimum_fling_velocity as f32;
            config.maximum_fling_velocity = settings.maximum_fling_velocity as f32;
        }
        config
    }
}
