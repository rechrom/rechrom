//! Named Rust allocators for an embedder, its Pages and their modules.
//! Attribution follows the allocator retained by the collection, even if
//! the collection moves to another thread. No current-thread owner or tags
//! in individual allocations are needed. Each request updates one node.
//! Only a snapshot visits children and adds up their live bytes.
#![feature(allocator_api)]

mod byte_buffer;
pub use byte_buffer::ByteBuffer;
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

/// Only report an explicit host signal. A large heap alone says nothing
/// about system pressure or the allocator's reusable free blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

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
    /// The owner's latest display title, independent of its stable name and ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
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

/// Requested heap bytes from a host-selected counter for one scope.
/// The peak and current value must cover the same enclosing heap.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeapUsage {
    pub live_bytes: usize,
    pub peak_bytes: usize,
}

/// Inclusive host counters for this root. Only other_bytes is additional
/// to the explicitly attributed tree. None indicates a skewed sample or
/// a branch whose custom backend can bypass the observed heap.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedHeap {
    pub live_bytes: usize,
    pub peak_bytes: usize,
    pub other_bytes: Option<usize>,
}

type Capture = Box<dyn Fn() -> HeapUsage + Send + Sync>;

struct Tree {
    next_id: AtomicUsize,
    capture: Option<Capture>,
}

struct NodeDetails {
    title: Option<Box<str>>,
    children: Vec<Weak<Node>>,
}

struct Node {
    id: usize,
    name: String,
    // Keep the path visible while a descendant survives its original owner.
    // Allocation and release never follow this link.
    parent: MemoryAllocator,
    details: Mutex<NodeDetails>,
    counters: Counters,
    tree: Arc<Tree>,
    custom_backend: Option<Backend>,
}

/// A clone shares one node. Default forwards directly to the host global
/// allocator with no tree. A named root tracks explicit allocations only,
/// independent of any optional process-wide observer.
#[derive(Clone, Default)]
pub struct MemoryAllocator(Option<Arc<Node>>);

impl MemoryAllocator {
    pub fn new(name: impl Into<String>) -> Self {
        Self::default().attach(name.into(), None, None, None)
    }

    /// Provide the enclosing heap's requested bytes at report time. Use one
    /// root per observation domain. For a process shared by several browsers,
    /// pass each browser a separate child and sample the root in the host.
    pub fn with_heap_capture(
        name: impl Into<String>,
        read: impl Fn() -> HeapUsage + Send + Sync + 'static,
    ) -> Self {
        Self::default().attach(name.into(), None, Some(Box::new(read)), None)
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
        self.attach(name.into(), parent.custom_backend.clone(), None, None)
    }

    /// Set the title before the child is visible to concurrent samplers.
    pub fn child_with_title(&self, name: impl Into<String>, title: &str) -> Self {
        let Some(parent) = &self.0 else {
            return Self::default();
        };
        self.attach(name.into(), parent.custom_backend.clone(), None, Some(title.into()))
    }

    /// Aggregate this branch in the same tree while routing its allocations
    /// to a different backend. Pass the underlying allocator, not another
    /// accounted handle. A disabled parent starts an independent tree.
    pub fn child_with_backend(
        &self,
        name: impl Into<String>,
        backend: impl Allocator + Send + Sync + 'static,
    ) -> Self {
        self.attach(name.into(), Some(Arc::new(backend)), None, None)
    }

    fn attach(
        &self,
        name: String,
        custom_backend: Option<Backend>,
        capture: Option<Capture>,
        title: Option<Box<str>>,
    ) -> Self {
        let tree = match &self.0 {
            Some(parent) => parent.tree.clone(),
            None => Arc::new(Tree {
                next_id: AtomicUsize::new(1),
                capture,
            }),
        };
        let node = Arc::new(Node {
            id: tree.next_id.fetch_add(1, Relaxed),
            name,
            parent: self.clone(),
            details: Mutex::new(NodeDetails { title, children: Vec::new() }),
            counters: Counters::new(),
            tree,
            custom_backend,
        });
        if let Some(parent) = &self.0 {
            let children = &mut parent.details.lock().unwrap().children;
            children.retain(|entry| entry.strong_count() != 0);
            children.push(Arc::downgrade(&node));
        }
        Self(Some(node))
    }

    /// Move a Global-backed buffer into this owner. Its capacity is already
    /// in the host heap, so only the new owner needs a charge. Never pass a
    /// Global pointer to a different backend, even on later growth or drop.
    pub fn adopt_vec<T>(&self, buffer: Vec<T>) -> Vec<T, Self> {
        if self.custom_backend().is_some() {
            let mut owned = Vec::with_capacity_in(buffer.len(), self.clone());
            owned.extend(buffer);
            return owned;
        }
        let (ptr, len, cap) = buffer.into_raw_parts();
        self.resize(0, cap * size_of::<T>());
        // SAFETY: this handle forwards every operation to Global. The
        // original Vec supplies the identical pointer, layout and length.
        unsafe { Vec::from_raw_parts_in(ptr, len, cap, self.clone()) }
    }

    pub fn is_enabled(&self) -> bool {
        self.0.is_some()
    }

    pub fn id(&self) -> Option<usize> {
        self.0.as_ref().map(|node| node.id)
    }

    /// Publish text only. Snapshots must never call back into an owner or
    /// prolong its lifetime, even when a child survives its original scope.
    pub fn set_title(&self, title: &str) {
        if let Some(node) = &self.0 {
            let mut details = node.details.lock().unwrap();
            if details.title.as_deref() != Some(title) {
                details.title = Some(title.into());
            }
        }
    }

    pub fn stats(&self) -> Option<MemoryStats> {
        self.0.as_deref().map(|node| node.stats(&mut false))
    }

    /// Sample the host before allocating the snapshot. Children see only
    /// their own tree, even when they request a report independently.
    pub fn stats_with_capture(&self) -> (Option<MemoryStats>, Option<CapturedHeap>) {
        let Some(root) = self.0.as_deref() else {
            return (None, None);
        };
        let usage = if root.parent.is_enabled() {
            None
        } else {
            root.tree.capture.as_ref().map(|read| read())
        };
        let mut custom = false;
        let stats = root.stats(&mut custom);
        let captured = usage.map(|total| CapturedHeap {
            live_bytes: total.live_bytes,
            peak_bytes: total.peak_bytes,
            other_bytes: if custom {
                None
            } else {
                total.live_bytes.checked_sub(stats.live_bytes)
            },
        });
        (Some(stats), captured)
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
    fn stats(&self, custom: &mut bool) -> MemoryStats {
        *custom |= self.custom_backend.is_some();
        let (title, owners) = {
            let details = self.details.lock().unwrap();
            let title = details.title.as_deref().map(str::to_owned);
            let owners: Vec<_> = details.children.iter().filter_map(Weak::upgrade).collect();
            (title, owners)
        };
        let direct_bytes = self.counters.live.load(Relaxed);
        let mut live_bytes = direct_bytes;
        let mut child_peak = 0;
        let mut children = Vec::with_capacity(owners.len());
        for owner in owners {
            let child = owner.stats(custom);
            live_bytes = live_bytes.saturating_add(child.live_bytes);
            // Siblings need not peak together. Never add their peaks.
            child_peak = child_peak.max(child.peak_bytes);
            children.push(child);
        }
        let peak_bytes = self.counters.record_peak(live_bytes.max(child_peak));
        MemoryStats {
            id: self.id,
            name: self.name.clone(),
            title,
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

/// UTF-8 storage for retained strings. String itself cannot take an Allocator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocatedString(Vec<u8, MemoryAllocator>);

impl From<&str> for AllocatedString {
    fn from(value: &str) -> Self {
        Self::copy_in(value, &MemoryAllocator::default())
    }
}

impl PartialEq<&str> for AllocatedString {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl AllocatedString {
    pub fn as_str(&self) -> &str {
        self
    }

    pub fn copy_in(text: &str, owner: &MemoryAllocator) -> Self {
        Self(text.as_bytes().to_vec_in(owner.clone()))
    }

    pub fn new_in(text: String, owner: &MemoryAllocator) -> Self {
        Self(owner.adopt_vec(text.into_bytes()))
    }

    pub fn allocator(&self) -> &MemoryAllocator {
        self.0.allocator()
    }

    pub fn push_str(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }
}

impl std::ops::Deref for AllocatedString {
    type Target = str;

    fn deref(&self) -> &str {
        // SAFETY: only String and str can supply bytes, always in full.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}
