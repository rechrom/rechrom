//! ScreenWin reads rcMonitor and rcWork in the same virtual desktop.
use platform::display::{ScreenInfo, ScreenRect};

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
impl Rect {
    fn pixels(self) -> ScreenRect {
        ScreenRect::new(
            self.left,
            self.top,
            self.right - self.left,
            self.bottom - self.top,
        )
    }
}

#[repr(C)]
struct MonitorInfo {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
    device: [u16; 32],
}

// DEVMODEW with its display union selected.
#[repr(C)]
struct DisplayMode {
    name: [u16; 32],
    spec: u16,
    driver: u16,
    size: u16,
    extra: u16,
    fields: u32,
    position: [i32; 2],
    orientation: u32,
    fixed_output: u32,
    print: [i16; 5],
    form: [u16; 32],
    log_pixels: u16,
    bits_per_pixel: u32,
    width: u32,
    height: u32,
    flags: u32,
    frequency: u32,
    remaining: [u32; 8],
}

#[link(name = "user32")]
extern "system" {
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    fn EnumDisplaySettingsW(device: *const u16, mode: u32, output: *mut DisplayMode) -> i32;
}

pub fn populate(handle: isize, info: &mut ScreenInfo) {
    // SAFETY: all-zero initialized integer fields are valid. Win32 checks
    // the supplied structure sizes and copies the data synchronously.
    let mut monitor: MonitorInfo = unsafe { std::mem::zeroed() };
    monitor.size = std::mem::size_of::<MonitorInfo>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut monitor) } == 0 {
        return;
    }
    info.rect = monitor.monitor.pixels().to_dip(info.device_scale_factor);
    info.available_rect = monitor.work.pixels().to_dip(info.device_scale_factor);
    let mut mode: DisplayMode = unsafe { std::mem::zeroed() };
    mode.size = std::mem::size_of::<DisplayMode>() as u16;
    if unsafe { EnumDisplaySettingsW(monitor.device.as_ptr(), u32::MAX, &mut mode) } != 0 {
        info.orientation_angle = ((mode.orientation % 4) * 90) as u16;
        if mode.bits_per_pixel == 16 {
            info.depth = 16;
            info.depth_per_component = 5;
        }
        if info.refresh_rate_millihertz.is_none() && mode.frequency > 1 {
            info.refresh_rate_millihertz = mode.frequency.checked_mul(1000);
        }
    }
}
