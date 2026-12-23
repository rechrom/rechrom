//! ui/base/pointer/pointer_device.h pointer types and touch availability.
// cpp: ui/base/pointer/pointer_device.h:46-68
pub const POINTER_TYPE_NONE: i32 = 1 << 0;
pub const POINTER_TYPE_COARSE: i32 = 1 << 1;
pub const POINTER_TYPE_FINE: i32 = 1 << 2;
pub const HOVER_TYPE_NONE: i32 = 1 << 0;
pub const HOVER_TYPE_HOVER: i32 = 1 << 1;

/// ui::TouchScreensAvailability (pointer_device.h:27-31).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum TouchScreensAvailability {
    /// No touch screens are present.
    NONE,
    /// Touch screens are present and enabled.
    ENABLED,
    /// Touch screens are present and disabled.
    DISABLED,
}

/// Pointer facts for one WebPreferences update, in ui::PointerType and
/// ui::HoverType units. Blink converts these values to its own enums.
#[derive(Clone, Copy, Debug)]
pub struct PointerDevices {
    pub pointer_types: i32,
    pub hover_types: i32,
    pub primary_pointer: i32,
    pub primary_hover: i32,
    pub max_touch_points: i32,
}

impl Default for PointerDevices {
    fn default() -> Self {
        Self {
            pointer_types: POINTER_TYPE_FINE,
            hover_types: HOVER_TYPE_HOVER,
            primary_pointer: POINTER_TYPE_FINE,
            primary_hover: HOVER_TYPE_HOVER,
            max_touch_points: 0,
        }
    }
}
