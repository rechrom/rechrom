#[cfg(windows)]
pub use platform_windows::cursor_screen_info::{current, subscribe};

#[cfg(not(windows))]
use platform::host::{CursorChanged, CursorSubscription, SystemCursorSize};

#[cfg(not(windows))]
pub fn current() -> SystemCursorSize {
    SystemCursorSize {
        width_dip: 0,
        height_dip: 0,
    }
}

#[cfg(not(windows))]
pub(crate) fn subscribe(_: CursorChanged, _: SystemCursorSize) -> CursorSubscription {
    CursorSubscription::new(|| {})
}
