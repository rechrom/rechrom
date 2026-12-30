use super::Counters;
use std::{
    alloc::{GlobalAlloc, Layout},
    sync::atomic::Ordering::Relaxed,
};

/// Requested bytes observed at one Rust global entry point. This includes
/// any explicitly owned allocations backed by Global. Never add the two.
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalUsage {
    pub live_bytes: usize,
    pub peak_bytes: usize,
}

/// Install once at link time. One Rust global heap covers the whole process
/// (one shared memory on Web), including allocations before Options exists.
pub struct GlobalHeap<A> {
    backend: A,
    counters: Counters,
}

impl<A: GlobalAlloc> GlobalHeap<A> {
    pub const fn new(backend: A) -> Self {
        Self {
            backend,
            counters: Counters::new(),
        }
    }

    /// The host can sample its fallback without access to any browser.
    /// The allocation hook never chooses an owner, backend or policy.
    pub fn usage(&self) -> GlobalUsage {
        let live_bytes = self.counters.live.load(Relaxed);
        GlobalUsage {
            live_bytes,
            peak_bytes: self.counters.peak.load(Relaxed).max(live_bytes),
        }
    }

    /// Only during single-threaded startup, after a temporary reservation.
    pub fn reset_peak(&self) {
        self.counters
            .peak
            .store(self.counters.live.load(Relaxed), Relaxed);
    }
}

// SAFETY: preserve the backend's layout, alignment, failure and ownership
// contracts. The hook only touches static atomics and cannot re-enter alloc.
unsafe impl<A: GlobalAlloc> GlobalAlloc for GlobalHeap<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { self.backend.alloc(layout) };
        if !ptr.is_null() {
            self.counters.resize(0, layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { self.backend.alloc_zeroed(layout) };
        if !ptr.is_null() {
            self.counters.resize(0, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.counters.resize(layout.size(), 0);
        unsafe { self.backend.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = unsafe { self.backend.realloc(ptr, layout, size) };
        if !new.is_null() {
            self.counters.resize(layout.size(), size);
        }
        new
    }
}
