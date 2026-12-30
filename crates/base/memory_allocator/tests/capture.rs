#![feature(allocator_api)]

// No global allocator hook in this binary. The host owns the measurement.
use memory_allocator::{HeapUsage, MemoryAllocator};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc,
};

#[test]
fn capture_is_optional_root_local_and_read_only_on_demand() {
    let plain = MemoryAllocator::new("Browser");
    assert!(plain.stats_with_capture().1.is_none());

    let calls = Arc::new(AtomicUsize::new(0));
    let root = MemoryAllocator::with_heap_capture("Browser", {
        let calls = calls.clone();
        move || {
            calls.fetch_add(1, Relaxed);
            HeapUsage {
                live_bytes: 64,
                peak_bytes: 128,
            }
        }
    });
    let page = root.child("Page");
    let bytes = Vec::<u8, _>::with_capacity_in(48, page.clone());
    assert_eq!(root.stats().unwrap().live_bytes, 48);
    assert!(page.stats_with_capture().1.is_none());
    assert_eq!(calls.load(Relaxed), 0);

    let (tree, captured) = root.clone().stats_with_capture();
    let captured = captured.unwrap();
    assert_eq!(calls.load(Relaxed), 1);
    assert_eq!(tree.unwrap().live_bytes, 48);
    assert_eq!(captured.other_bytes, Some(16));
    assert_eq!(captured.peak_bytes, 128);

    // A concurrent change can make the sampled outer total too small.
    // It must not wrap or be reported as a measured zero.
    let extra = Vec::<u8, _>::with_capacity_in(17, page);
    assert!(root.stats_with_capture().1.unwrap().other_bytes.is_none());
    drop((extra, bytes));
    assert_eq!(root.stats_with_capture().1.unwrap().other_bytes, Some(64));
    assert_eq!(calls.load(Relaxed), 3);
}
