//! ui/base/pointer/pointer_device_win.cc, with base::win::
//! IsDeviceUsedAsATablet (base/win/win_util.cc:862-933) it asks first.

use super::{
    TouchScreensAvailability, HOVER_TYPE_HOVER, HOVER_TYPE_NONE, POINTER_TYPE_COARSE,
    POINTER_TYPE_FINE, POINTER_TYPE_NONE,
};

// winuser.h GetSystemMetrics indices.
const SM_MOUSEPRESENT: i32 = 19;
const SM_DIGITIZER: i32 = 94;
const SM_MAXIMUMTOUCHES: i32 = 95;
const SM_CONVERTIBLESLATEMODE: i32 = 0x2003;
const SM_SYSTEMDOCKED: i32 = 0x2004;
// winuser.h SM_DIGITIZER flags.
const NID_INTEGRATED_TOUCH: i32 = 0x01;
const NID_EXTERNAL_TOUCH: i32 = 0x02;
const NID_READY: i32 = 0x80;
// winuser.h AR_STATE flags.
const AR_NOSENSOR: i32 = 0x10;
const AR_NOT_SUPPORTED: i32 = 0x20;
const AR_LAPTOP: i32 = 0x80;
// powerbase.h / winnt.h POWER_PLATFORM_ROLE.
const POWER_PLATFORM_ROLE_V2: u32 = 2;
const PLATFORM_ROLE_MOBILE: i32 = 2;
const PLATFORM_ROLE_SLATE: i32 = 8;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
    // Windows 8+; Rechrom's Windows floor is Windows 10, so it is linked
    // directly where Chromium resolves it from user32 at run time.
    fn GetAutoRotationState(state: *mut i32) -> i32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn PowerDeterminePlatformRoleEx(version: u32) -> i32;
}

fn SystemMetric(index: i32) -> i32 {
    // SAFETY: GetSystemMetrics takes a plain index and has no preconditions.
    unsafe { GetSystemMetrics(index) }
}

// cpp: ui/base/pointer/pointer_device_win.cc:20-24
fn IsTouchDevicePresent() -> bool {
    let value = SystemMetric(SM_DIGITIZER);
    (value & NID_READY) != 0
        && ((value & NID_INTEGRATED_TOUCH) != 0 || (value & NID_EXTERNAL_TOUCH) != 0)
}

/// base::win::IsDeviceUsedAsATablet(nullptr) (win_util.cc:862-933): a touch
/// device that is not docked, supports rotation and whose platform role is
/// mobile or slate while in slate mode. The Windows 10 tablet mode is not
/// consulted: it does not reflect the input configuration.
fn IsDeviceUsedAsATablet() -> bool {
    if SystemMetric(SM_MAXIMUMTOUCHES) == 0 {
        return false;
    }
    // If the device is docked, the user is treating the device as a PC.
    if SystemMetric(SM_SYSTEMDOCKED) != 0 {
        return false;
    }
    // A device that does not support rotation is unlikely to be a tablet, a
    // convertible or a detachable.
    let mut rotation_state = 0i32;
    // SAFETY: `rotation_state` is a valid AR_STATE out-pointer.
    if unsafe { GetAutoRotationState(&mut rotation_state) } != 0
        && (rotation_state & (AR_NOT_SUPPORTED | AR_LAPTOP | AR_NOSENSOR)) != 0
    {
        return false;
    }
    // SAFETY: PowerDeterminePlatformRoleEx takes a version constant.
    let role = unsafe { PowerDeterminePlatformRoleEx(POWER_PLATFORM_ROLE_V2) };
    if role == PLATFORM_ROLE_MOBILE || role == PLATFORM_ROLE_SLATE {
        return SystemMetric(SM_CONVERTIBLESLATEMODE) == 0;
    }
    false
}

// cpp: ui/base/pointer/pointer_device_win.cc:50-68
pub(super) fn GetAvailablePointerAndHoverTypesImpl() -> (i32, i32) {
    // IsDeviceUsedAsATablet() guarantees that the device has a touch screen
    // and no keyboard; SM_MOUSEPRESENT then rarely reports 0 even without an
    // external mouse, so it is not asked.
    if IsDeviceUsedAsATablet() {
        return (POINTER_TYPE_COARSE, HOVER_TYPE_NONE);
    }
    let mut pointer_types = if IsTouchDevicePresent() {
        POINTER_TYPE_COARSE
    } else {
        0
    };
    let mut hover_types = HOVER_TYPE_NONE;
    if SystemMetric(SM_MOUSEPRESENT) != 0 {
        pointer_types |= POINTER_TYPE_FINE;
        hover_types = HOVER_TYPE_HOVER;
    }
    (
        if pointer_types != 0 {
            pointer_types
        } else {
            POINTER_TYPE_NONE
        },
        hover_types,
    )
}

// cpp: ui/base/pointer/pointer_device_win.cc:70-73
pub(super) fn GetTouchScreensAvailability() -> TouchScreensAvailability {
    if IsTouchDevicePresent() {
        TouchScreensAvailability::ENABLED
    } else {
        TouchScreensAvailability::NONE
    }
}

// cpp: ui/base/pointer/pointer_device_win.cc:75-77
pub(super) fn MaxTouchPoints() -> i32 {
    if IsTouchDevicePresent() {
        SystemMetric(SM_MAXIMUMTOUCHES)
    } else {
        0
    }
}
