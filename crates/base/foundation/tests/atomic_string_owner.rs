// Separate test binary so this test owns the process-wide table.
use foundation::{atomic_string::set_table_allocator, AtomicString};
use memory_allocator::MemoryAllocator;

#[test]
fn an_atom_has_one_shared_owner_until_the_last_cross_thread_drop() {
    let owner = MemoryAllocator::new("AtomicStrings");
    assert!(set_table_allocator(owner.clone()).is_ok());
    let live = || owner.stats().unwrap().live_bytes;
    let atom = AtomicString::from_str("shared-name");
    let first = live();
    assert!(first > 0);
    assert!(set_table_allocator(MemoryAllocator::new("unrelated")).is_err());
    let same = std::thread::spawn(|| AtomicString::from_str("shared-name"))
        .join()
        .unwrap();
    assert_eq!(atom, same);
    assert_eq!(live(), first);
    drop(atom);
    assert_eq!(live(), first);
    std::thread::spawn(move || drop(same)).join().unwrap();
    // Interned data and key are gone. The table retains its bucket capacity.
    let retained = live();
    assert!(retained < first);
    let utf16 = AtomicString::from_str("跨线程");
    assert!(live() > retained);
    drop(utf16);
    assert_eq!(live(), retained);
}
