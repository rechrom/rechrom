//! The UI sequence selects the monitor for a window. Native providers supply
//! the work area and device capabilities unavailable through MonitorHandle.
use platform::display::{DisplayProvider, ScreenInfo, ScreenRect};
use std::sync::Arc;
use winit::window::Window;

pub(crate) struct DesktopDisplay {
    window: Arc<Window>,
    #[cfg(target_os = "linux")]
    x11: Option<platform_linux::display::X11Display>,
}

impl DesktopDisplay {
    pub fn new(window: Arc<Window>) -> Self {
        #[cfg(target_os = "linux")]
        let x11 = {
            use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
            window
                .display_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawDisplayHandle::Xlib(d) => {
                        platform_linux::display::X11Display::open(d.screen)
                    }
                    RawDisplayHandle::Xcb(d) => platform_linux::display::X11Display::open(d.screen),
                    _ => None,
                })
        };
        Self {
            window,
            #[cfg(target_os = "linux")]
            x11,
        }
    }
}

impl DisplayProvider for DesktopDisplay {
    fn screen_info(&self) -> Option<ScreenInfo> {
        let monitor = self.window.current_monitor()?;
        let scale = monitor.scale_factor();
        let size = monitor.size();
        let pos = monitor.position();
        let physical = ScreenRect::new(pos.x, pos.y, size.width as i32, size.height as i32);
        let mut info = ScreenInfo::new(physical.to_dip(scale), scale);
        info.refresh_rate_millihertz = monitor.refresh_rate_millihertz().filter(|rate| *rate != 0);

        #[cfg(target_os = "linux")]
        if let Some(x11) = &self.x11 {
            use winit::platform::x11::MonitorHandleExtX11;
            x11.populate(monitor.native_id(), physical, &mut info);
        }
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::MonitorHandleExtMacOS;
            platform_macos::display::populate(monitor.native_id(), &mut info);
        }
        #[cfg(target_os = "windows")]
        {
            use winit::platform::windows::MonitorHandleExtWindows;
            platform_windows::display::populate(monitor.hmonitor() as isize, &mut info);
        }

        info.valid().then_some(info)
    }
}
