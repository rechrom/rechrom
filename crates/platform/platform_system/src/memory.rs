//! The embedding samples OS facts only when a report is requested. A sandbox
//! may withhold individual fields even on otherwise supported systems.
#[cfg(any(target_os = "linux", target_os = "android"))]
mod procfs;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) use procfs::sample;

#[cfg(target_vendor = "apple")]
mod apple;
#[cfg(target_vendor = "apple")]
pub(super) use apple::sample;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::sample;

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
pub(super) fn sample() -> platform::memory::MemoryInfo {
    Default::default()
}
