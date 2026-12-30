#![feature(allocator_api)]

use memory_allocator::{GlobalHeap, MemoryAllocator};
use std::alloc::System;

#[global_allocator]
static HEAP: GlobalHeap<System> = GlobalHeap::new(System);

// Keep this integration binary to one test. The global counter covers the
// test harness too, so compare deltas only before starting another thread.
#[test]
fn global_requests_are_counted_once_and_follow_their_original_owner() {
    assert_eq!(size_of::<MemoryAllocator>(), size_of::<usize>());
    let root = MemoryAllocator::with_heap_capture("Group", || HEAP.usage());
    let first = root.child("Page");
    let second = root.child("Page");
    let module = first.child("Module");
    // Only the owner changes when attaching an existing Global buffer.
    // Charge spare capacity too, with no second allocation or nested charge.
    let mut incoming = Vec::with_capacity(128);
    incoming.extend_from_slice(&[1u16, 2, 3]);
    let raw = incoming.as_ptr();
    let before = HEAP.usage().live_bytes;
    let owned = module.adopt_vec(incoming);
    assert_eq!(owned.as_ptr(), raw);
    assert_eq!(HEAP.usage().live_bytes, before);
    assert_eq!(module.stats().unwrap().live_bytes, 256);
    drop(owned);
    let zero = module.adopt_vec(vec![(); 8]);
    assert_eq!(zero.len(), 8);
    assert_eq!(module.stats().unwrap().live_bytes, 0);
    drop(zero);

    let baseline = HEAP.usage().live_bytes;
    let mut bytes = Vec::<u8, _>::with_capacity_in(4096, module.clone());
    bytes.resize(4096, 7);
    assert_eq!(HEAP.usage().live_bytes, baseline + 4096);
    // The host is sampled before the tree allocates snapshot storage.
    let (sample, capture) = root.stats_with_capture();
    let capture = capture.unwrap();
    assert_eq!(capture.live_bytes, baseline + 4096);
    assert_eq!(capture.other_bytes, Some(baseline));
    let sample = sample.unwrap();
    assert_eq!(sample.live_bytes, 4096);
    assert_eq!(sample.direct_bytes, 0);
    assert_ne!(sample.children[0].id, sample.children[1].id);
    assert_eq!(sample.children[0].live_bytes, 4096);
    assert_eq!(sample.children[0].direct_bytes, 0);
    assert_eq!(sample.children[0].children[0].direct_bytes, 4096);
    assert_eq!(sample.children[1].live_bytes, 0);

    bytes.reserve_exact(4096);
    bytes.truncate(512);
    bytes.shrink_to_fit();
    assert_eq!(first.stats().unwrap().peak_bytes, 8192);
    assert_eq!(module.stats().unwrap().live_bytes, 512);
    std::thread::spawn(move || {
        assert_eq!(bytes[511], 7);
        drop(bytes);
    })
    .join()
    .unwrap();
    assert_eq!(first.stats().unwrap().live_bytes, 0);
    drop(first);
    // A still-owned module retains its ancestors. The registry alone does not.
    assert_eq!(root.stats().unwrap().children.len(), 2);
    drop(module);
    assert_eq!(root.stats().unwrap().children.len(), 1);
    drop(second);
    assert!(root.stats().unwrap().children.is_empty());

    // Only the host retains the group. The two injected handles can see
    // their own Pages but cannot traverse to the group or a sibling.
    let first = root.child("Browser");
    let second = root.child("Browser");
    let left = Vec::<u8, _>::with_capacity_in(1024, first.child("Page"));
    let right = Vec::<u8, _>::with_capacity_in(2048, second.child("Page"));
    let (tree, capture) = root.stats_with_capture();
    let tree = tree.unwrap();
    let capture = capture.unwrap();
    assert_eq!(capture.other_bytes, Some(capture.live_bytes - 3072));
    assert!(first.stats_with_capture().1.is_none());
    assert!(second.stats_with_capture().1.is_none());
    assert_eq!(tree.children.len(), 2);
    assert_ne!(first.id(), second.id());
    assert_eq!(Some(tree.children[1].id), second.id());
    assert_eq!(tree.live_bytes, 3072);
    assert_eq!(first.stats().unwrap().live_bytes, 1024);
    assert_eq!(second.stats().unwrap().live_bytes, 2048);
    drop((first, left));
    assert_eq!(root.stats().unwrap().children.len(), 1);
    assert_eq!(root.stats().unwrap().live_bytes, 2048);
    drop((second, right));
    assert!(root.stats().unwrap().children.is_empty());

    let isolated = root.child_with_backend("Browser", Limited);
    // System cannot release a pointer transferred from an arbitrary host.
    let incoming = vec![3u8; 48];
    let old = incoming.as_ptr();
    let moved = isolated.adopt_vec(incoming);
    assert_ne!(old, moved.as_ptr());
    assert_eq!(moved.as_slice(), &[3; 48]);
    assert_eq!(isolated.stats().unwrap().live_bytes, 48);
    drop(moved);
    assert_eq!(isolated.stats().unwrap().live_bytes, 0);
    let unrestricted = root.child("Browser");
    let mut other = Vec::<u8, _>::with_capacity_in(64, unrestricted.child("Page"));
    let mut buffer = Vec::with_capacity_in(64, isolated.child("Page").child("Buffer"));
    buffer.resize(64, 1u8);
    assert!(buffer.try_reserve_exact(1024).is_err());
    other.try_reserve_exact(1024).unwrap();
    assert_eq!(unrestricted.stats().unwrap().live_bytes, 1024);
    assert_eq!(root.stats().unwrap().live_bytes, 1088);
    assert!(root.stats_with_capture().1.unwrap().other_bytes.is_none());
    assert_eq!(buffer[63], 1);
    assert_eq!(isolated.stats().unwrap().live_bytes, 64);
    assert_eq!(isolated.stats().unwrap().peak_bytes, 64);
    drop(buffer);
    assert_eq!(isolated.stats().unwrap().live_bytes, 0);
    assert_eq!(unrestricted.stats().unwrap().live_bytes, 1024);
    std::thread::spawn(move || drop(other)).join().unwrap();
    assert_eq!(unrestricted.stats().unwrap().live_bytes, 0);
    assert_eq!(root.stats().unwrap().live_bytes, 0);
    assert!(MemoryAllocator::default().child("Page").stats().is_none());

    // Subtree totals are assembled during a sample. Preserve observed
    // overlap after a child disappears, without adding independent peaks.
    let group = MemoryAllocator::new("Browser");
    let page = group.child("Page");
    let direct = Vec::<u8, _>::with_capacity_in(32, group.clone());
    let first = Vec::<u8, _>::with_capacity_in(512, page.clone());
    let second = Vec::<u8, _>::with_capacity_in(256, group.child("Page"));
    let snapshot = group.stats().unwrap();
    assert_eq!(snapshot.direct_bytes, 32);
    assert_eq!(snapshot.live_bytes, 800);
    assert_eq!(snapshot.peak_bytes, 800);
    drop((direct, first, second));
    let other = Vec::<u8, _>::with_capacity_in(640, group.child("Page"));
    let snapshot = group.stats().unwrap();
    assert_eq!(snapshot.live_bytes, 640);
    assert_eq!(snapshot.peak_bytes, 800);
    drop(other);
    assert_eq!(group.stats().unwrap().live_bytes, 0);
    assert_eq!(group.stats().unwrap().peak_bytes, 800);
}

// An injected backend must be respected at every depth. Reject growth
// deterministically without depending on host memory limits.
struct Limited;
unsafe impl std::alloc::Allocator for Limited {
    fn allocate(
        &self,
        layout: std::alloc::Layout,
    ) -> Result<std::ptr::NonNull<[u8]>, std::alloc::AllocError> {
        if layout.size() > 128 {
            return Err(std::alloc::AllocError);
        }
        System.allocate(layout)
    }

    unsafe fn deallocate(&self, ptr: std::ptr::NonNull<u8>, layout: std::alloc::Layout) {
        unsafe { System.deallocate(ptr, layout) }
    }
}
