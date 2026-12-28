//! Widget preferences supplied before the first frame attaches. No native
//! handles, document state or target detection are needed to consume them.

/// EditingBehavior::InterpretKeyEvent command tables (editing_behavior.cc:
/// 48-337). A host can choose a table independently of selection behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyBindings {
    #[default]
    Standard,
    Mac,
    Windows,
    Linux,
    Android,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyboardPreferences {
    pub bindings: KeyBindings,
    pub meta_accelerator: bool,
    pub control_alt_access_keys: bool,
    pub allow_alt_tab: bool,
    pub filter_private_function_keys: bool,
    pub reserve_control_home_end: bool,
    pub control_alt_document_scroll: bool,
    pub native_process_key: bool,
    pub touch_password_echo: bool,
    pub smart_replace_character_sets: bool,
    pub read_native_modifiers: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragPreferences {
    pub max_image_size_dip: u32,
    pub copy_with_alt: bool,
    pub selection_crlf: bool,
}

impl Default for DragPreferences {
    fn default() -> Self {
        Self {
            max_image_size_dip: 200,
            copy_with_alt: false,
            selection_crlf: false,
        }
    }
}

/// Velocity retained per millisecond. The common default follows
/// UIScrollView.DecelerationRate.normal (Apple WWDC18, session 803).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlingDecelerationRate(f64);

impl FlingDecelerationRate {
    pub fn new(rate: f64) -> Option<Self> {
        (rate > 0.0 && rate < 1.0).then_some(Self(rate))
    }

    pub fn value(self) -> f64 {
        self.0
    }
}

impl Default for FlingDecelerationRate {
    fn default() -> Self {
        Self(0.998)
    }
}

// Construction excludes NaN.
impl Eq for FlingDecelerationRate {}

/// Native gesture thresholds in widget DIPs and DIPs/second. The platform
/// supplies them together, before the widget admits its first touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchScrollThresholds {
    pub touch_slop: u32,
    pub minimum_fling_velocity: u32,
    pub maximum_fling_velocity: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollPreferences {
    /// Device-independent scroll-view thresholds and pan/fling policy for touch only.
    pub use_scroll_view_gestures: bool,
    /// Use the final real contact in each delivery for scroll velocity.
    /// Coalesced history still travels with the event to the document.
    pub velocity_from_deliveries: bool,
    pub touch_thresholds: Option<TouchScrollThresholds>,
    pub fling_deceleration_rate: FlingDecelerationRate,
    /// GestureConfiguration::fling_max_cancel_to_down_time_in_ms.
    /// None leaves touchscreen tap suppression disabled.
    pub fling_tap_suppression: Option<std::time::Duration>,
    pub native_shift_wheel: bool,
    pub handle_wheel_modifiers: bool,
    pub page_overlap_limit: Option<u32>,
    pub center_on_middle_click: bool,
    pub disable_thumb_snap_back: bool,
}

impl Default for ScrollPreferences {
    fn default() -> Self {
        Self {
            // A touchscreen can be attached to any host. The recognizer
            // selects this path by pointer type, independently of wheel input.
            use_scroll_view_gestures: true,
            velocity_from_deliveries: false,
            touch_thresholds: None,
            fling_deceleration_rate: Default::default(),
            fling_tap_suppression: None,
            native_shift_wheel: false,
            handle_wheel_modifiers: false,
            page_overlap_limit: None,
            center_on_middle_click: false,
            disable_thumb_snap_back: false,
        }
    }
}

impl ScrollPreferences {
    /// Shared touch policy in DIPs and DIPs/s. UIScrollView (iOS 18.6,
    /// 22G86), gesture_configuration_ios.cc:26-31 and gesture_configuration.h:209-216.
    pub fn mobile() -> Self {
        Self {
            touch_thresholds: Some(TouchScrollThresholds {
                touch_slop: 10,
                minimum_fling_velocity: 250,
                maximum_fling_velocity: 17_000,
            }),
            fling_tap_suppression: Some(std::time::Duration::from_millis(400)),
            ..Self::default()
        }
    }
}

/// Platform defaults for WebPreferences and WebFrameWidgetImpl, shared
/// by the widget's LocalFrames. EditingBehavior is a separate live setting.
/// settings.json5:431-432,805, web_preferences.h:64, web_frame_widget_impl.cc:
/// 1061-1150,1202-1210, mouse_event_manager.cc:114-123.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputPreferences {
    pub keyboard: KeyboardPreferences,
    pub drag: DragPreferences,
    pub scroll: ScrollPreferences,
    pub use_touch_select_menu: bool,
    pub open_select_with_arrows: bool,
    pub page_popup_copy_paste: bool,
    pub left_click_to_handle_suggestion: bool,
    pub touch_drag_on_short_press: bool,
    pub text_fragment_tap_opens_context_menu: bool,
    pub use_system_repeat_timing: bool,
    pub artificial_pointer_event_fallback: bool,
    pub select_trailing_whitespace: bool,
    pub context_menu_on_mouse_up: bool,
    pub control_click_context_menu: bool,
    pub menu_key_on_key_up: bool,
    pub shift_f10_context_menu: bool,
    pub fade_scrollbar_on_wheel_may_begin: bool,
    pub drag_threshold: u32,
    pub text_drag_delay: std::time::Duration,
    pub pen_drag_enabled: bool,
}

impl Default for InputPreferences {
    fn default() -> Self {
        Self {
            keyboard: Default::default(),
            drag: Default::default(),
            scroll: Default::default(),
            use_touch_select_menu: false,
            open_select_with_arrows: false,
            page_popup_copy_paste: true,
            left_click_to_handle_suggestion: false,
            touch_drag_on_short_press: false,
            text_fragment_tap_opens_context_menu: false,
            use_system_repeat_timing: false,
            artificial_pointer_event_fallback: false,
            select_trailing_whitespace: false,
            context_menu_on_mouse_up: false,
            control_click_context_menu: false,
            menu_key_on_key_up: false,
            shift_f10_context_menu: true,
            fade_scrollbar_on_wheel_may_begin: false,
            drag_threshold: 4,
            text_drag_delay: std::time::Duration::ZERO,
            pen_drag_enabled: true,
        }
    }
}
