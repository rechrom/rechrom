// MainThreadSchedulerImpl keeps a presentation ThreadType lease on its page
// thread. PlatformThreadApple maps that type to USER_INTERACTIVE; an ordinary
// std::thread otherwise inherits default QoS, even while composing a window.
// Windows and Linux map ThreadType::kPresentation as well:
// base/threading/platform_thread_win.cc:386-387 (THREAD_PRIORITY_ABOVE_NORMAL)
// and platform_thread_linux.cc:296-298 (nice -8, which an unprivileged
// process may be refused; Chromium only logs that failure).
#[cfg(target_os = "linux")]
pub use platform_linux::thread_priority::set_presentation_thread_priority;
#[cfg(target_os = "macos")]
pub use platform_macos::thread_priority::set_presentation_thread_priority;
#[cfg(target_os = "windows")]
pub use platform_windows::thread_priority::set_presentation_thread_priority;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn set_presentation_thread_priority() {}
