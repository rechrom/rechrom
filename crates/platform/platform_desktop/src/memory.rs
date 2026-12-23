#[cfg(target_os = "linux")]
pub use platform_linux::memory::{report_allocator, resident_memory_lines};

#[cfg(not(target_os = "linux"))]
pub fn report_allocator(_time_ns: u128, _phase: &str) {}

#[cfg(not(target_os = "linux"))]
pub fn resident_memory_lines() -> Vec<String> {
    Vec::new()
}
