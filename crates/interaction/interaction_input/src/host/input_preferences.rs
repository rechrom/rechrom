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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollPreferences {
    pub touch_thresholds: Option<TouchScrollThresholds>,
    pub fling_deceleration_rate: FlingDecelerationRate,
    pub native_shift_wheel: bool,
    pub handle_wheel_modifiers: bool,
    pub page_overlap_limit: Option<u32>,
    pub center_on_middle_click: bool,
    pub disable_thumb_snap_back: bool,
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
