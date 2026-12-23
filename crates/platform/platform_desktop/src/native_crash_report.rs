#[cfg(windows)]
pub use platform_windows::native_crash_report::install;

#[cfg(not(windows))]
pub fn install() {}
