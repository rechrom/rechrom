//! Process stack samples. The embedder runs its own session and formats reports.
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
use std::{
    sync::{atomic::AtomicBool, Arc},
    thread::JoinHandle,
};

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod windows;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub use windows::{start as start_sampler, Symbolizer};

/// Samples of one thread. Each sample is a leaf-first run of program
/// counters in `frames`; return addresses are already moved back into their
/// call instruction so they symbolize to the calling function.
#[cfg_attr(
    not(all(target_os = "windows", target_arch = "x86_64")),
    allow(dead_code)
)]
pub struct ThreadSamples {
    pub name: String,
    pub tid: u64,
    /// Samples with a recorded stack.
    pub samples: u64,
    /// Ticks skipped because the thread used no CPU since its last sample.
    pub idle_samples: u64,
    /// Ticks whose stack could not be captured.
    pub failed_samples: u64,
    pub frames: Vec<u64>,
    /// End index in `frames` of each sample.
    pub stack_ends: Vec<usize>,
}

#[cfg_attr(
    not(all(target_os = "windows", target_arch = "x86_64")),
    allow(dead_code)
)]
pub struct Capture {
    pub threads: Vec<ThreadSamples>,
    /// Sampling rounds run.
    pub ticks: u64,
    /// The frame budget filled up and later samples were dropped.
    pub truncated: bool,
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
pub fn start_sampler(
    _patterns: Vec<String>,
    _interval_us: u64,
    _include_idle: bool,
    _stop: Arc<AtomicBool>,
) -> Result<JoinHandle<Capture>, String> {
    Err("the native sampling profiler is unsupported on this platform (Windows x86-64 only)".into())
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
pub struct Symbolizer;

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
impl Symbolizer {
    pub fn new() -> Result<Self, String> {
        Err("the native sampling profiler is unsupported on this platform".into())
    }
    pub fn symbol(&mut self, address: u64) -> String {
        format!("0x{address:x}")
    }
    pub fn line(&mut self, _address: u64) -> Option<String> {
        None
    }
}

/// Thread-name pattern match; `*` matches any run of characters.
#[cfg_attr(
    not(all(target_os = "windows", target_arch = "x86_64")),
    allow(dead_code)
)]
pub(crate) fn pattern_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.as_bytes();
    let name = name.as_bytes();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<usize> = None;
    let mut mark = 0;
    while n < name.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some(p);
            mark = n;
            p += 1;
        } else if p < pattern.len() && pattern[p] == name[n] {
            p += 1;
            n += 1;
        } else if let Some(star) = star {
            p = star + 1;
            mark += 1;
            n = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}
