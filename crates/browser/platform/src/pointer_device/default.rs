//! ui/base/pointer/pointer_device_default.cc: the implementation Chromium
//! builds on every platform without its own (ui/base/BUILD.gn:444-447),
//! macOS included: a fine pointer that can hover and no touch screen.

use super::{TouchScreensAvailability, HOVER_TYPE_HOVER, POINTER_TYPE_FINE};

// cpp: ui/base/pointer/pointer_device_default.cc:13-15
pub(super) fn GetAvailablePointerAndHoverTypesImpl() -> (i32, i32) {
    (POINTER_TYPE_FINE, HOVER_TYPE_HOVER)
}

// cpp: ui/base/pointer/pointer_device_default.cc:17-19
pub(super) fn GetTouchScreensAvailability() -> TouchScreensAvailability {
    TouchScreensAvailability::NONE
}

// cpp: ui/base/pointer/pointer_device_default.cc:21-23
pub(super) fn MaxTouchPoints() -> i32 {
    0
}
