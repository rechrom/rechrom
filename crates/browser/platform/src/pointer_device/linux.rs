//! ui/base/pointer/pointer_device_linux.cc over the kernel's evdev devices.
//!
//! Chromium asks ui::DeviceDataManager, which its Ozone evdev input factory
//! fills from /dev/input/event* (InputDeviceFactoryEvdev,
//! input_device_factory_evdev.cc:533-545, 610-690), classifying each node
//! with EventDeviceInfo (ui/events/ozone/evdev/event_device_info.cc). The
//! embedding reads the same capability bits from sysfs
//! (/sys/class/input/eventN/device/capabilities and properties, which the
//! kernel fills from the bitmaps EVIOCGBIT / EVIOCGPROP return), so every
//! user can read them, and asks the event node for ABS_MT_SLOT's range
//! (EVIOCGABS) for the touch-point count.

use super::{
    TouchScreensAvailability, HOVER_TYPE_HOVER, HOVER_TYPE_NONE, POINTER_TYPE_COARSE,
    POINTER_TYPE_FINE, POINTER_TYPE_NONE,
};
use std::os::fd::AsRawFd;

// linux/input-event-codes.h
const REL_X: usize = 0x00;
const REL_Y: usize = 0x01;
const ABS_X: usize = 0x00;
const ABS_Y: usize = 0x01;
const ABS_Z: usize = 0x02;
const ABS_MT_SLOT: usize = 0x2f;
const BTN_LEFT: usize = 0x110;
const BTN_TOOL_PEN: usize = 0x140;
const BTN_TOOL_FINGER: usize = 0x145;
const BTN_TOUCH: usize = 0x14a;
const BTN_STYLUS: usize = 0x14b;
const BTN_STYLUS2: usize = 0x14c;
const INPUT_PROP_POINTER: usize = 0x00;
const INPUT_PROP_DIRECT: usize = 0x01;
const INPUT_PROP_POINTING_STICK: usize = 0x05;

/// kNumTouchEvdevSlots (ui/events/ozone/evdev/touch_evdev_types.h): the
/// slots TouchEventConverterEvdev tracks.
const K_NUM_TOUCH_EVDEV_SLOTS: i32 = 20;

/// One sysfs capability bitmap: hexadecimal `unsigned long` words, most
/// significant first (the kernel's input_print_bitmap).
#[derive(Default)]
struct Bitmap(Vec<u64>);

impl Bitmap {
    fn Read(path: &std::path::Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut words: Vec<u64> = text
            .split_whitespace()
            .map(|word| u64::from_str_radix(word, 16).unwrap_or(0))
            .collect();
        words.reverse();
        Self(words)
    }
    fn Has(&self, bit: usize) -> bool {
        let word_bits = usize::BITS as usize;
        self.0
            .get(bit / word_bits)
            .is_some_and(|word| word & (1u64 << (bit % word_bits)) != 0)
    }
}

/// EventDeviceInfo's capability bits for one event node.
struct EventDeviceInfo {
    node: std::path::PathBuf,
    key: Bitmap,
    rel: Bitmap,
    abs: Bitmap,
    props: Bitmap,
}

impl EventDeviceInfo {
    fn Read(sysfs: &std::path::Path, node: std::path::PathBuf) -> Self {
        let capabilities = sysfs.join("device").join("capabilities");
        Self {
            node,
            key: Bitmap::Read(&capabilities.join("key")),
            rel: Bitmap::Read(&capabilities.join("rel")),
            abs: Bitmap::Read(&capabilities.join("abs")),
            props: Bitmap::Read(&sysfs.join("device").join("properties")),
        }
    }
    // cpp: event_device_info.cc:715-725
    fn HasAbsXY(&self) -> bool {
        self.abs.Has(ABS_X) && self.abs.Has(ABS_Y)
    }
    fn HasRelXY(&self) -> bool {
        self.rel.Has(REL_X) && self.rel.Has(REL_Y)
    }
    // cpp: event_device_info.cc:727-729
    fn HasMultitouch(&self) -> bool {
        self.abs.Has(ABS_MT_SLOT)
    }
    // cpp: event_device_info.cc:769-772
    fn HasStylus(&self) -> bool {
        self.key.Has(BTN_TOOL_PEN) || self.key.Has(BTN_STYLUS) || self.key.Has(BTN_STYLUS2)
    }
    /// EventDeviceInfo::ProbeLegacyAbsoluteDevice for a node that reports
    /// neither INPUT_PROP_DIRECT nor INPUT_PROP_POINTER: Some(true) for a
    /// touchscreen, Some(false) for a touchpad or tablet, None otherwise.
    /// sysfs does not say whether a stylus device is internal, so every
    /// stylus device is classified as Chromium classifies an external one
    /// (a tablet).
    fn ProbeLegacyAbsoluteDevice(&self) -> Option<bool> {
        if !self.HasAbsXY() {
            return None;
        }
        if self.HasStylus() {
            return Some(false);
        }
        if self.key.Has(BTN_TOOL_FINGER) && self.key.Has(BTN_TOUCH) {
            return Some(false);
        }
        if self.key.Has(BTN_TOUCH) {
            return Some(true);
        }
        // ABS_Z mitigation for an extra device on some Elo devices.
        if self.key.Has(BTN_LEFT) && !self.abs.Has(ABS_Z) {
            return Some(true);
        }
        None
    }
    // cpp: event_device_info.cc:731-748
    fn HasDirect(&self) -> bool {
        let has_direct = self.props.Has(INPUT_PROP_DIRECT);
        if has_direct || self.props.Has(INPUT_PROP_POINTER) {
            return has_direct;
        }
        self.ProbeLegacyAbsoluteDevice() == Some(true)
    }
    // cpp: event_device_info.cc:750-767
    fn HasPointer(&self) -> bool {
        let has_pointer = self.props.Has(INPUT_PROP_POINTER);
        if self.props.Has(INPUT_PROP_DIRECT) || has_pointer {
            return has_pointer;
        }
        self.ProbeLegacyAbsoluteDevice() == Some(false)
    }
    // cpp: event_device_info.cc:860-880 (the vendor-specific gamepad and
    // virtual-device exclusions need the input id and are not applied)
    fn HasMouse(&self) -> bool {
        self.HasRelXY() && !self.props.Has(INPUT_PROP_POINTING_STICK)
    }
    // cpp: event_device_info.cc:882-884
    fn HasPointingStick(&self) -> bool {
        self.HasRelXY() && self.props.Has(INPUT_PROP_POINTING_STICK)
    }
    // cpp: event_device_info.cc:886-888
    fn HasTouchpad(&self) -> bool {
        self.HasAbsXY() && self.HasPointer() && !self.HasStylus()
    }
    // cpp: event_device_info.cc:898-900
    fn HasTouchscreen(&self) -> bool {
        self.HasAbsXY() && self.HasDirect()
    }
    /// TouchEventConverterEvdev::GetTouchPoints
    /// (touch_event_converter_evdev.cc:288-289, 316): ABS_MT_SLOT's maximum
    /// plus one, at most kNumTouchEvdevSlots, for a multitouch device; 1
    /// otherwise. A node this user cannot open counts as single-touch.
    fn TouchPoints(&self) -> i32 {
        if !self.HasMultitouch() {
            return 1;
        }
        AbsMaximum(&self.node, ABS_MT_SLOT)
            .map_or(1, |maximum| (maximum + 1).min(K_NUM_TOUCH_EVDEV_SLOTS))
    }
}

/// struct input_absinfo (linux/input.h).
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // The kernel writes every field; only maximum is read.
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
}

/// EVIOCGABS(abs) (linux/input.h): _IOR('E', 0x40 + abs, input_absinfo).
fn AbsMaximum(node: &std::path::Path, abs: usize) -> Option<i32> {
    const IOC_READ: std::ffi::c_ulong = 2;
    let request = (IOC_READ << 30)
        | ((std::mem::size_of::<InputAbsinfo>() as std::ffi::c_ulong) << 16)
        | ((b'E' as std::ffi::c_ulong) << 8)
        | (0x40 + abs as std::ffi::c_ulong);
    let file = std::fs::File::open(node).ok()?;
    let mut info = InputAbsinfo::default();
    // SAFETY: EVIOCGABS writes one input_absinfo into `info`, which lives for
    // the call; `file` keeps the descriptor open.
    let result = unsafe { ioctl(file.as_raw_fd(), request, &mut info as *mut InputAbsinfo) };
    (result >= 0).then_some(info.maximum)
}

/// DeviceDataManager's device lists as InputDeviceFactoryEvdev fills them:
/// every evdev node with its capability bits.
fn InputDevices() -> Vec<EventDeviceInfo> {
    let Ok(entries) = std::fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("event"))
        .map(|entry| {
            EventDeviceInfo::Read(
                &entry.path(),
                std::path::Path::new("/dev/input").join(entry.file_name()),
            )
        })
        .collect()
}

// cpp: ui/base/pointer/pointer_device_linux.cc:17-19
fn IsTouchDevicePresent(devices: &[EventDeviceInfo]) -> bool {
    devices.iter().any(EventDeviceInfo::HasTouchscreen)
}

// cpp: ui/base/pointer/pointer_device_linux.cc:21-29 (every evdev device is
// enabled: InputDevice::enabled is cleared only by ChromeOS input policy)
fn IsMouseOrTouchpadPresent(devices: &[EventDeviceInfo]) -> bool {
    devices
        .iter()
        .any(|device| device.HasTouchpad() || device.HasMouse() || device.HasPointingStick())
}

// cpp: ui/base/pointer/pointer_device_linux.cc:33-41
pub(super) fn GetAvailablePointerAndHoverTypesImpl() -> (i32, i32) {
    let devices = InputDevices();
    let mut pointer_types = if IsTouchDevicePresent(&devices) {
        POINTER_TYPE_COARSE
    } else {
        0
    };
    let mut hover_types = HOVER_TYPE_NONE;
    if IsMouseOrTouchpadPresent(&devices) {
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

// cpp: ui/base/pointer/pointer_device_linux.cc:43-51 (touchscreens are
// enabled unless ChromeOS disables them)
pub(super) fn GetTouchScreensAvailability() -> TouchScreensAvailability {
    if IsTouchDevicePresent(&InputDevices()) {
        TouchScreensAvailability::ENABLED
    } else {
        TouchScreensAvailability::NONE
    }
}

// cpp: ui/base/pointer/pointer_device_linux.cc:53-59
pub(super) fn MaxTouchPoints() -> i32 {
    InputDevices()
        .iter()
        .filter(|device| device.HasTouchscreen())
        .map(EventDeviceInfo::TouchPoints)
        .max()
        .unwrap_or(0)
}
