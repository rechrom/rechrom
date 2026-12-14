//! ui/base/pointer/pointer_device.{h,cc}: the host's pointer devices as the
//! browser asks them when it computes WebPreferences
//! (SlowWebPreferenceCache::Update, slow_web_preference_cache.cc:179-186).
//! The per-OS halves follow Chromium's split (ui/base/BUILD.gn:434-447):
//! pointer_device_win.cc on Windows, pointer_device_linux.cc on Linux and
//! pointer_device_default.cc everywhere else, macOS included.
//!
//! The values are the ui::PointerType / ui::HoverType bit fields, which are
//! identical to Blink's mojom PointerType / HoverType (pointer_device.h:
//! 46-68); the browser turns them into the Page's Settings.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod default;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
use default as platform;
#[cfg(target_os = "windows")]
use windows as platform;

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

/// ui::GetAvailablePointerAndHoverTypes (pointer_device.cc:40-44): the
/// available pointer types and hover types as bit fields.
pub fn GetAvailablePointerAndHoverTypes() -> (i32, i32) {
    platform::GetAvailablePointerAndHoverTypesImpl()
}

/// ui::GetPrimaryPointerType (pointer_device.cc:47-57).
pub fn GetPrimaryPointerType() -> i32 {
    let available_pointer_types = GetAvailablePointerAndHoverTypes().0;
    if available_pointer_types & POINTER_TYPE_FINE != 0 {
        return POINTER_TYPE_FINE;
    }
    if available_pointer_types & POINTER_TYPE_COARSE != 0 {
        return POINTER_TYPE_COARSE;
    }
    debug_assert_eq!(available_pointer_types, POINTER_TYPE_NONE);
    POINTER_TYPE_NONE
}

/// ui::GetPrimaryHoverType (pointer_device.cc:59-66).
pub fn GetPrimaryHoverType() -> i32 {
    let available_hover_types = GetAvailablePointerAndHoverTypes().1;
    if available_hover_types & HOVER_TYPE_HOVER != 0 {
        return HOVER_TYPE_HOVER;
    }
    debug_assert_eq!(available_hover_types, HOVER_TYPE_NONE);
    HOVER_TYPE_NONE
}

/// ui::GetTouchScreensAvailability.
pub fn GetTouchScreensAvailability() -> TouchScreensAvailability {
    platform::GetTouchScreensAvailability()
}

/// ui::MaxTouchPoints: the largest number of simultaneous touch contacts any
/// one digitizer supports; 0 without a touch screen.
pub fn MaxTouchPoints() -> i32 {
    platform::MaxTouchPoints()
}
