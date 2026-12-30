//! Named Rust allocators for an embedder, its Pages and their modules.
//! Attribution follows the allocator retained by the collection, even if
//! the collection moves to another thread. No current-thread owner or tags
//! in individual allocations are needed. Each request updates one node.
//! Only a snapshot visits children and adds up their live bytes.
#![feature(allocator_api)]

mod global;
pub use global::{GlobalHeap, GlobalUsage};
use serde::Serialize;
use std::{
    alloc::{AllocError, Allocator, Global, Layout},
    ptr::NonNull,
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Arc, Mutex, Weak,
    },
};

struct Counters {
    live: AtomicUsize,
    peak: AtomicUsize,
}

impl Counters {
    const fn new() -> Self {
        Self {
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn record_peak(&self, bytes: usize) -> usize {
        let peak = self.peak.load(Relaxed);
        if bytes > peak {
            self.peak.fetch_max(bytes, Relaxed).max(bytes)
        } else {
            peak
        }
    }

    #[inline]
    fn resize(&self, old: usize, new: usize) {
        if new > old {
            let delta = new - old;
            let live = self.live.fetch_add(delta, Relaxed).wrapping_add(delta);
            self.record_peak(live);
        } else if old > new {
            self.live.fetch_sub(old - new, Relaxed);
        }
    }
}

/// Requested bytes. Subtree totals are assembled from the same snapshot
/// as the returned children, without pausing allocation on other threads.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStats {
    pub id: usize,
    pub name: String,
    pub live_bytes: usize,
    /// Direct peaks are tracked on allocation. A subtree retains the largest
    /// observed total or individual peak. Overlap between samples can be missed.
    pub peak_bytes: usize,
    /// Bytes allocated through this node itself. Samples race with producers.
    pub direct_bytes: usize,
    pub children: Vec<MemoryStats>,
}

// Only injected backends need a vtable. The default path calls Global directly.
type Backend = Arc<dyn Allocator + Send + Sync>;

struct Node {
    id: usize,
    name: String,
    // Keep the path visible while a descendant survives its original owner.
    // Allocation and release never follow this link.
    _parent: MemoryAllocator,
    children: Mutex<Vec<Weak<Node>>>,
    counters: Counters,
    next_id: Arc<AtomicUsize>,
    custom_backend: Option<Backend>,
}

/// A clone shares one node. Default forwards directly to the host global
/// allocator with no tree. A named root tracks explicit allocations only,
/// independent of any optional process-wide observer.
#[derive(Clone, Default)]
pub struct MemoryAllocator(Option<Arc<Node>>);

impl MemoryAllocator {
    pub fn new(name: impl Into<String>) -> Self {
        Self::default().attach(name.into(), None)
    }

    pub fn with_backend(
        name: impl Into<String>,
        backend: impl Allocator + Send + Sync + 'static,
    ) -> Self {
        Self::default().child_with_backend(name, backend)
    }

    /// Equal names are independent owners, e.g. two Pages on one thread.
    pub fn child(&self, name: impl Into<String>) -> Self {
        let Some(parent) = &self.0 else {
            return Self::default();
        };
        self.attach(name.into(), parent.custom_backend.clone())
    }

    /// Aggregate this branch in the same tree while routing its allocations
    /// to a different backend. Pass the underlying allocator, not another
    /// accounted handle. A disabled parent starts an independent tree.
    pub fn child_with_backend(
        &self,
        name: impl Into<String>,
        backend: impl Allocator + Send + Sync + 'static,
    ) -> Self {
        self.attach(name.into(), Some(Arc::new(backend)))
    }

    fn attach(&self, name: String, custom_backend: Option<Backend>) -> Self {
        let next_id = match &self.0 {
            Some(parent) => parent.next_id.clone(),
            None => Arc::new(AtomicUsize::new(1)),
        };
        let node = Arc::new(Node {
            id: next_id.fetch_add(1, Relaxed),
            name,
            _parent: self.clone(),
            children: Mutex::default(),
            counters: Counters::new(),
            next_id,
            custom_backend,
        });
        if let Some(parent) = &self.0 {
            let mut children = parent.children.lock().unwrap();
            children.retain(|entry| entry.strong_count() != 0);
            children.push(Arc::downgrade(&node));
        }
        Self(Some(node))
    }

    pub fn is_enabled(&self) -> bool {
        self.0.is_some()
    }

    pub fn id(&self) -> Option<usize> {
        self.0.as_ref().map(|node| node.id)
    }

    pub fn stats(&self) -> Option<MemoryStats> {
        self.0.as_deref().map(Node::stats)
    }

    #[inline]
    fn custom_backend(&self) -> Option<&(dyn Allocator + Send + Sync)> {
        self.0.as_deref()?.custom_backend.as_deref()
    }

    #[inline]
    fn resize(&self, old: usize, new: usize) {
        if let Some(node) = &self.0 {
            node.counters.resize(old, new);
        }
    }
}

impl Node {
    fn stats(&self) -> MemoryStats {
        let owners: Vec<_> = self
            .children
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        let direct_bytes = self.counters.live.load(Relaxed);
        let mut live_bytes = direct_bytes;
        let mut child_peak = 0;
        let mut children = Vec::with_capacity(owners.len());
        for owner in owners {
            let child = owner.stats();
            live_bytes = live_bytes.saturating_add(child.live_bytes);
            // Siblings need not peak together. Never add their peaks.
            child_peak = child_peak.max(child.peak_bytes);
            children.push(child);
        }
        let peak_bytes = self.counters.record_peak(live_bytes.max(child_peak));
        MemoryStats {
            id: self.id,
            name: self.name.clone(),
            live_bytes,
            peak_bytes,
            direct_bytes,
            children,
        }
    }
}

// SAFETY: all clones share the original backend, pointer and layout. Report
// successful size changes only. Limit usable length to the requested size so
// the layout on release always matches the requested-byte accounting.
unsafe impl Allocator for MemoryAllocator {
    #[inline]
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let block = match self.custom_backend() {
            None => Global.allocate(layout),
            Some(backend) => backend.allocate(layout),
        }?;
        self.resize(0, layout.size());
        Ok(NonNull::slice_from_raw_parts(block.cast(), layout.size()))
    }

    #[inline]
    fn allocate_zeroed(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let block = match self.custom_backend() {
            None => Global.allocate_zeroed(layout),
            Some(backend) => backend.allocate_zeroed(layout),
        }?;
        self.resize(0, layout.size());
        Ok(NonNull::slice_from_raw_parts(block.cast(), layout.size()))
    }

    #[inline]
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        self.resize(layout.size(), 0);
        match self.custom_backend() {
            None => unsafe { Global.deallocate(ptr, layout) },
            Some(backend) => unsafe { backend.deallocate(ptr, layout) },
        }
    }

    #[inline]
    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        let block = match self.custom_backend() {
            None => unsafe { Global.grow(ptr, old, new) },
            Some(backend) => unsafe { backend.grow(ptr, old, new) },
        }?;
        self.resize(old.size(), new.size());
        Ok(NonNull::slice_from_raw_parts(block.cast(), new.size()))
    }

    #[inline]
    unsafe fn grow_zeroed(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        let block = match self.custom_backend() {
            None => unsafe { Global.grow_zeroed(ptr, old, new) },
            Some(backend) => unsafe { backend.grow_zeroed(ptr, old, new) },
        }?;
        self.resize(old.size(), new.size());
        Ok(NonNull::slice_from_raw_parts(block.cast(), new.size()))
    }

    #[inline]
    unsafe fn shrink(
        &self,
        ptr: NonNull<u8>,
        old: Layout,
        new: Layout,
    ) -> Result<NonNull<[u8]>, AllocError> {
        let block = match self.custom_backend() {
            None => unsafe { Global.shrink(ptr, old, new) },
            Some(backend) => unsafe { backend.shrink(ptr, old, new) },
        }?;
        self.resize(old.size(), new.size());
        Ok(NonNull::slice_from_raw_parts(block.cast(), new.size()))
    }
}
