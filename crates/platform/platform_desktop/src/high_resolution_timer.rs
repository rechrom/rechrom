//! Process timer resolution, corresponding to Chromium's
//! `base::HighResolutionTimerManager` (base/timer/hi_res_timer_manager_win.cc,
//! base/timer/hi_res_timer_manager_posix.cc) and
//! `base::Time::ActivateHighResolutionTimer` (base/time/time_win.cc).
//!
//! On Windows, waits and timers round up to the system clock tick (15.6 ms by
//! default). Chromium raises the process timer period to
//! `kMinTimerIntervalHighResMs` (1 ms) while on AC power so that frame-rate
//! wake-ups such as the BeginFrame time source fire on time. Without it the
//! headless/timer BeginFrame source and the threads it wakes deliver frames
//! several milliseconds late and miss their deadlines. POSIX hosts need no
//! action: their timers are already high resolution.

/// Keeps the high-resolution timer active for its lifetime.
pub struct HighResolutionTimer {
    #[cfg(target_os = "windows")]
    active: bool,
}

impl HighResolutionTimer {
    pub fn activate() -> Self {
        #[cfg(target_os = "windows")]
        {
            // UseHiResClock(!PowerMonitor::IsOnBatteryPower())
            let active = !windows::is_on_battery_power() && windows::begin_period();
            Self { active }
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self {}
        }
    }
}

impl Drop for HighResolutionTimer {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if self.active {
            windows::end_period();
        }
    }
}

#[cfg(target_os = "windows")]
use platform_windows::high_resolution_timer as windows;
