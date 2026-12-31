// C++: foundation/blink_base/heap/{heap.h,heap.cc,visitor.h,persistent.h,garbage_collected.h}.
// This is the single-thread-owned layout heap. Marking is atomic outside engine
// scopes; the Page host schedules incremental sweeping on the same owner.
use crate::{kMemberDeletedValue, Member, TrustedIdentityHashMap, UntracedMember, WeakMember};
use memory_allocator::MemoryAllocator;
use std::alloc::{handle_alloc_error, Allocator, Layout};
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

pub trait Traceable {
    fn Trace(&self, visitor: &mut Visitor<'_>);
}

// cpp: foundation/blink_base/heap/trace_traits.h:20-28
// Rust requires the trace policy to be explicit on each value type. Types
// without heap edges implement Traceable as a no-op; member-bearing types
// visit their edges.
pub fn TraceIfNeeded<T: Traceable + ?Sized>(visitor: &mut Visitor<'_>, value: &T) {
    visitor.Trace(value);
}

// C++: foundation/blink_base/heap/trace_traits.h:20-28. These scalar and
// independently owned values contain no layout-heap pointer edges.
macro_rules! impl_untraced_value {
    ($($type:ty),* $(,)?) => {
        $(impl Traceable for $type {
            fn Trace(&self, _visitor: &mut Visitor<'_>) {}
        })*
    };
}
impl_untraced_value!(
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    usize,
    i8,
    i16,
    i32,
    i64,
    isize,
    f32,
    f64,
    std::string::String,
    crate::BlinkString,
    crate::Length,
    crate::LengthBox,
    crate::LengthPoint,
    crate::LengthSize,
    crate::Color,
    crate::AtomicString,
    crate::LayoutUnit,
    crate::TabSize,
    crate::PhysicalOffset,
    gfx::Size,
    gfx::SizeF,
    gfx::Vector2dF,
    crate::DynamicRangeLimit,
    crate::HangingPunctuation,
    crate::ImageAnimationEnum,
    crate::TouchAction,
    crate::TextJustify,
    crate::UnicodeBidi,
    crate::LineCap,
    crate::LineJoin,
    crate::WindRule
);

impl<T: ?Sized> Traceable for Member<T> {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        if let Some(pointer) = self.GetNonNull() {
            visitor.heap.mark(pointer.as_ptr() as *const u8);
        }
    }
}

impl<T: ?Sized> Traceable for WeakMember<T> {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        let slot = self as *const Self as *const ();
        visitor.heap.weak_slots.push(WeakSlot {
            slot,
            get: |slot| {
                unsafe { &*(slot as *const Self) }
                    .GetNonNull()
                    .map_or(std::ptr::null(), |p| p.as_ptr() as *const u8)
            },
            clear: |slot| unsafe { &*(slot as *const Self) }.ClearForCollection(),
        });
    }
}

// A borrowed traceable object has the same GC edges as its referent.
impl<T: Traceable + ?Sized> Traceable for &T {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        <T as Traceable>::Trace(*self, visitor);
    }
}

impl<T: ?Sized> Traceable for UntracedMember<T> {
    fn Trace(&self, _visitor: &mut Visitor<'_>) {}
}

impl<T: Traceable> Traceable for Vec<T> {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        for item in self {
            item.Trace(visitor);
        }
    }
}

impl<T: Traceable> Traceable for Option<T> {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        if let Some(item) = self {
            item.Trace(visitor);
        }
    }
}

impl<T: ?Sized> Traceable for *const T {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.heap.mark(*self as *const u8);
    }
}

impl<T: ?Sized> Traceable for *mut T {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.heap.mark(*self as *const u8);
    }
}

type TraceFn = unsafe fn(*const u8, &mut Visitor<'_>);
type DestroyFn = unsafe fn(*mut u8);

// Collection-local dispatch data, copied from validated immutable metadata.
// It retains no pointer/reference to BTree-owned Allocation storage.
struct TraceWorkItem {
    address: *const u8,
    trace: TraceFn,
}

// Page-backed objects share one owner per page. Only an individually
// allocated large object needs to retain the allocator itself.
enum Storage {
    Page(PooledSlot),
    Large(MemoryAllocator),
}

impl Storage {
    fn pooled(&self) -> Option<PooledSlot> {
        match self {
            Self::Page(slot) => Some(*slot),
            Self::Large(_) => None,
        }
    }
}

struct Allocation {
    address: NonNull<u8>,
    layout: Layout,
    storage: Storage,
    trace: Option<TraceFn>,
    destroy: Option<DestroyFn>,
    marked: bool,
    strongly_marked: bool,
}

// Owns raw storage until a completely initialized payload has been published
// in HeapState.  This is the Rust RAII equivalent of cppgc's allocation guard;
// it keeps unwind cleanup without putting catch_unwind on every allocation.
struct PendingAllocation {
    allocation: Option<Allocation>,
}

impl Drop for PendingAllocation {
    fn drop(&mut self) {
        if let Some(block) = &self.allocation {
            // Only a fully initialized payload has a destructor installed.
            if let Some(destroy) = block.destroy {
                unsafe { destroy(block.address.as_ptr()) };
            }
            if let Some(pooled) = block.storage.pooled() {
                HEAP.with(|heap| heap.borrow_mut().allocator.release(block.address, pooled));
            }
        }
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        if let Storage::Large(owner) = &self.storage {
            unsafe { owner.deallocate(self.address, self.layout) };
        }
    }
}

// cppgc allocates regular objects from fixed-size pages and segregated free
// lists. Keep the same pointer-stable ownership model here: objects retain
// individual trace/finalizer metadata, while their storage comes from a page.
const REGULAR_PAGE_SIZE: usize = 128 * 1024;
const REGULAR_PAGE_ALIGNMENT: usize = 16;
const REGULAR_PAGE_CACHE_SIZE: usize = 1024;
const REGULAR_SIZE_CLASSES: [usize; 31] = [
    16, 32, 48, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 640, 768, 896, 1024,
    1280, 1536, 1792, 2048, 2304, 2560, 2816, 3072, 3584, 4096, 4608,
];

struct RegularPage {
    address: NonNull<u8>,
    next_offset: usize,
    owner: MemoryAllocator,
    object_indices: Vec<Option<usize>, MemoryAllocator>,
}

impl Drop for RegularPage {
    fn drop(&mut self) {
        let layout = Layout::from_size_align(REGULAR_PAGE_SIZE, REGULAR_PAGE_SIZE).unwrap();
        unsafe { self.owner.deallocate(self.address, layout) };
    }
}

struct RegularSizeClass {
    slot_size: usize,
    pages: Vec<RegularPage, MemoryAllocator>,
    free: Vec<(NonNull<u8>, u32, u16), MemoryAllocator>,
}

#[derive(Clone, Copy)]
struct PooledSlot {
    class: u8,
    slot: u16,
    page: u32,
}

impl RegularSizeClass {
    fn new(slot_size: usize, metadata: &MemoryAllocator) -> Self {
        Self {
            slot_size,
            pages: Vec::new_in(metadata.clone()),
            free: Vec::new_in(metadata.clone()),
        }
    }

    fn allocate(&mut self, owner: &MemoryAllocator) -> (NonNull<u8>, u32, u16, bool) {
        if let Some((address, page, slot)) = self.free.pop() {
            return (address, page, slot, false);
        }
        let needs_page = self
            .pages
            .last()
            .is_none_or(|page| page.next_offset + self.slot_size > REGULAR_PAGE_SIZE);
        if needs_page {
            // cppgc regular pages are aligned, which lets an arbitrary managed
            // address resolve its page before consulting per-slot metadata.
            let layout = Layout::from_size_align(REGULAR_PAGE_SIZE, REGULAR_PAGE_SIZE).unwrap();
            let slots = REGULAR_PAGE_SIZE / self.slot_size;
            let mut object_indices = Vec::with_capacity_in(slots, self.pages.allocator().clone());
            object_indices.resize(slots, None);
            let address = owner.allocate(layout).unwrap_or_else(|_| handle_alloc_error(layout)).cast();
            self.pages.push(RegularPage {
                address,
                owner: owner.clone(),
                next_offset: 0,
                object_indices,
            });
        }
        let page_index = self.pages.len() - 1;
        let page = self.pages.last_mut().unwrap();
        let slot = page.next_offset / self.slot_size;
        let address =
            unsafe { NonNull::new_unchecked(page.address.as_ptr().add(page.next_offset)) };
        page.next_offset += self.slot_size;
        (
            address,
            u32::try_from(page_index).expect("too many regular pages"),
            u16::try_from(slot).expect("too many slots in a regular page"),
            needs_page,
        )
    }

    fn release(&mut self, address: NonNull<u8>, page: u32, slot: u16) {
        self.free.push((address, page, slot));
    }
}

struct HeapAllocator {
    pages: MemoryAllocator,
    large: MemoryAllocator,
    regular: Vec<RegularSizeClass>,
    regular_pages: TrustedIdentityHashMap<usize, (usize, usize)>,
    regular_page_cache: Box<[RegularPageCacheEntry; REGULAR_PAGE_CACHE_SIZE], MemoryAllocator>,
}

#[derive(Clone, Copy, Default)]
struct RegularPageCacheEntry {
    base: usize,
    class: u8,
    page: u32,
}

enum PooledAddress {
    NotPooled,
    Vacant,
    Object(usize),
}

impl HeapAllocator {
    fn new(owner: MemoryAllocator, metadata: &MemoryAllocator) -> Self {
        Self {
            pages: owner.child("Pages"),
            large: owner.child("LargeObjects"),
            regular: REGULAR_SIZE_CLASSES
                .into_iter()
                .map(|size| RegularSizeClass::new(size, metadata))
                .collect(),
            regular_pages: TrustedIdentityHashMap::default(),
            regular_page_cache: Box::new_in(
                [RegularPageCacheEntry::default(); REGULAR_PAGE_CACHE_SIZE],
                metadata.clone(),
            ),
        }
    }

    #[inline(always)]
    fn page_cache_slot(base: usize) -> usize {
        debug_assert!(REGULAR_PAGE_CACHE_SIZE.is_power_of_two());
        ((base >> 17) ^ (base >> 29)) & (REGULAR_PAGE_CACHE_SIZE - 1)
    }

    fn allocate(&mut self, layout: Layout) -> (NonNull<u8>, Storage) {
        if layout.align() <= REGULAR_PAGE_ALIGNMENT {
            // cppgc maps regular allocations to a segregated size class
            // without walking every free list. Keep the ordered class table as
            // the single source of truth and locate its lower bound directly.
            let class = REGULAR_SIZE_CLASSES.partition_point(|&size| size < layout.size());
            if class < self.regular.len() {
                let (address, page, slot, new_page) = self.regular[class].allocate(&self.pages);
                if new_page {
                    let base = self.regular[class].pages[page as usize].address.as_ptr() as usize;
                    debug_assert_eq!(base & (REGULAR_PAGE_SIZE - 1), 0);
                    let old = self.regular_pages.insert(base, (class, page as usize));
                    debug_assert!(old.is_none());
                    self.regular_page_cache[Self::page_cache_slot(base)] = RegularPageCacheEntry {
                        base,
                        class: class as u8,
                        page,
                    };
                }
                return (
                    address,
                    Storage::Page(PooledSlot {
                        class: class as u8,
                        slot,
                        page,
                    }),
                );
            }
        }
        let address = self.large.allocate(layout).unwrap_or_else(|_| handle_alloc_error(layout));
        (address.cast(), Storage::Large(self.large.clone()))
    }

    fn release(&mut self, address: NonNull<u8>, pooled: PooledSlot) {
        let class = pooled.class as usize;
        let size_class = &mut self.regular[class];
        let page = &mut size_class.pages[pooled.page as usize];
        debug_assert_eq!(
            address.as_ptr() as usize,
            page.address.as_ptr() as usize + pooled.slot as usize * size_class.slot_size
        );
        page.object_indices[pooled.slot as usize] = None;
        size_class.release(address, pooled.page, pooled.slot);
    }

    fn bind(&mut self, pooled: PooledSlot, object_index: usize) {
        let previous = self.regular[pooled.class as usize].pages[pooled.page as usize]
            .object_indices[pooled.slot as usize]
            .replace(object_index);
        debug_assert!(previous.is_none());
    }

    fn clear_bindings(&mut self) {
        for size_class in &mut self.regular {
            for page in &mut size_class.pages {
                page.object_indices.fill(None);
            }
        }
    }

    fn find_index(&self, address: usize, objects: &[Option<Allocation>]) -> PooledAddress {
        let base = address & !(REGULAR_PAGE_SIZE - 1);
        let cached = self.regular_page_cache[Self::page_cache_slot(base)];
        let (class, page_index) = if base != 0 && cached.base == base {
            (cached.class as usize, cached.page as usize)
        } else {
            let Some(&(class, page_index)) = self.regular_pages.get(&base) else {
                return PooledAddress::NotPooled;
            };
            (class, page_index)
        };
        let size_class = &self.regular[class];
        let page = &size_class.pages[page_index];
        let offset = address - base;
        if offset >= page.next_offset {
            return PooledAddress::Vacant;
        }
        let slot = offset / size_class.slot_size;
        let Some(index) = page.object_indices[slot] else {
            return PooledAddress::Vacant;
        };
        let Some(object) = objects.get(index).and_then(Option::as_ref) else {
            return PooledAddress::Vacant;
        };
        let start = object.address.as_ptr() as usize;
        if address.wrapping_sub(start) < object.layout.size() {
            PooledAddress::Object(index)
        } else {
            PooledAddress::Vacant
        }
    }
}

struct WeakSlot {
    slot: *const (),
    get: fn(*const ()) -> *const u8,
    clear: fn(*const ()),
}

struct Ephemeron {
    key: *const u8,
    value: *const u8,
    trace: TraceFn,
    processed: bool,
}

struct WeakBacking {
    address: usize,
    owner: *const (),
    callback: fn(&LivenessBroker<'_>, *const ()),
}

enum PersistentNode {
    Used(Weak<RootCell>),
    Free(Option<usize>),
}

// cppgc/internal/persistent-node.h: PersistentRegionBase::{AllocateNode,FreeNode}.
// Slots have stable indices. Retired handles return their slot immediately;
// transient style/attachment handles must not grow the registry until GC.
struct PersistentRegion {
    nodes: Vec<PersistentNode, MemoryAllocator>,
    free: Option<usize>,
    used: usize,
}

struct IndexMergeSource {
    pending: bool,
    position: usize,
    end: usize,
}

struct IndexMergeState {
    sources: Vec<IndexMergeSource>,
    heap: BinaryHeap<Reverse<(usize, usize)>>,
    output: Vec<(usize, usize, usize), MemoryAllocator>,
    pending_count: usize,
}
impl PersistentRegion {
    fn allocate(&mut self, root: Weak<RootCell>) -> usize {
        self.used += 1;
        if let Some(index) = self.free {
            let PersistentNode::Free(next) = self.nodes[index] else {
                unreachable!()
            };
            self.free = next;
            self.nodes[index] = PersistentNode::Used(root);
            index
        } else {
            let index = self.nodes.len();
            self.nodes.push(PersistentNode::Used(root));
            index
        }
    }
    fn release(&mut self, index: usize) {
        assert!(matches!(self.nodes[index], PersistentNode::Used(_)));
        self.nodes[index] = PersistentNode::Free(self.free);
        self.free = Some(index);
        self.used -= 1;
    }
    fn live_roots(&mut self) -> Vec<Arc<RootCell>> {
        let mut roots = Vec::with_capacity(self.used);
        for index in 0..self.nodes.len() {
            if let PersistentNode::Used(root) = &self.nodes[index] {
                if let Some(root) = root.upgrade() {
                    roots.push(root);
                } else {
                    // A handle may retire during thread/heap teardown when
                    // its owner cannot borrow the heap. Normal Clear/Drop
                    // already returned their slots and never reach this path.
                    self.release(index);
                }
            }
        }
        roots
    }
    fn iter(&self) -> impl Iterator<Item = &Weak<RootCell>> {
        self.nodes.iter().filter_map(|node| match node {
            PersistentNode::Used(root) => Some(root),
            PersistentNode::Free(_) => None,
        })
    }
    fn len(&self) -> usize {
        self.nodes.len()
    }
    fn capacity(&self) -> usize {
        self.nodes.capacity()
    }
}

struct HeapState {
    scopes: usize,
    collecting: bool,
    activity_since_collection: bool,
    heap_bytes: usize,
    allocated_bytes_since_collection: usize,
    collection_requested: bool,
    collections_completed: u64,
    last_before_bytes: usize,
    last_after_bytes: usize,
    last_reclaimed_objects: usize,
    profile_collection: bool,
    profile_mark_edges: usize,
    profile_mark_cache_hits: usize,
    // Valid only during one collection, when allocation intervals are immutable
    // and strong marks are monotonic. Repeated edges need no tree lookup.
    strong_marked_ranges: [(usize, usize); 4],
    next_strong_marked_range: usize,
    // Revisited shared edges need not be among the four most recent intervals.
    // Exact-address hits are valid only within this collection; collisions miss.
    strong_marked_addresses: [usize; 1024],
    allocator: HeapAllocator,
    objects: Vec<Option<Allocation>, MemoryAllocator>,
    // New objects are appended without touching an address map on the hot
    // allocation path. A lifecycle boundary sorts only the new suffix into a
    // run; collection can query the immutable runs directly. Sweeping merges
    // them and removes tombstones once, after all finalizers have completed.
    sorted_object_ranges: Vec<(usize, usize, usize), MemoryAllocator>,
    pending_object_ranges: Vec<(usize, usize, usize), MemoryAllocator>,
    pending_sorted_runs: Vec<(usize, usize)>,
    pending_sorted_count: usize,
    index_merge: Option<IndexMergeState>,
    roots: PersistentRegion,
    worklist: Vec<TraceWorkItem, MemoryAllocator>,
    weak_slots: Vec<WeakSlot, MemoryAllocator>,
    weak_roots: Vec<Arc<RootCell>, MemoryAllocator>,
    weak_backings: Vec<WeakBacking, MemoryAllocator>,
    ephemerons: Vec<Ephemeron, MemoryAllocator>,
    sweep: Option<SweepState>,
}

impl HeapState {
    fn new() -> Self {
        Self::new_in(MemoryAllocator::default())
    }

    fn new_in(owner: MemoryAllocator) -> Self {
        let metadata = owner.child("Metadata");
        Self {
            scopes: 0,
            collecting: false,
            activity_since_collection: false,
            heap_bytes: 0,
            allocated_bytes_since_collection: 0,
            collection_requested: false,
            collections_completed: 0,
            last_before_bytes: 0,
            last_after_bytes: 0,
            last_reclaimed_objects: 0,
            profile_collection: false,
            profile_mark_edges: 0,
            profile_mark_cache_hits: 0,
            strong_marked_ranges: [(0, 0); 4],
            next_strong_marked_range: 0,
            strong_marked_addresses: [0; 1024],
            allocator: HeapAllocator::new(owner, &metadata),
            objects: Vec::new_in(metadata.clone()),
            sorted_object_ranges: Vec::new_in(metadata.clone()),
            pending_object_ranges: Vec::new_in(metadata.clone()),
            pending_sorted_runs: Vec::new(),
            pending_sorted_count: 0,
            index_merge: None,
            roots: PersistentRegion {
                nodes: Vec::new_in(metadata.clone()),
                free: None,
                used: 0,
            },
            worklist: Vec::new_in(metadata.clone()),
            weak_slots: Vec::new_in(metadata.clone()),
            weak_roots: Vec::new_in(metadata.clone()),
            weak_backings: Vec::new_in(metadata.clone()),
            ephemerons: Vec::new_in(metadata.clone()),
            sweep: None,
        }
    }

    fn find_index(&self, pointer: *const u8) -> Option<usize> {
        let address = pointer as usize;
        match self.allocator.find_index(address, &self.objects) {
            PooledAddress::Object(index) => return Some(index),
            PooledAddress::Vacant => return None,
            PooledAddress::NotPooled => {}
        }
        for &(start, size, index) in self.pending_object_ranges[self.pending_sorted_count..]
            .iter()
            .rev()
        {
            if address.wrapping_sub(start) < size && self.objects[index].is_some() {
                return Some(index);
            }
        }
        for &(begin, end) in self.pending_sorted_runs.iter().rev() {
            if let Some(index) =
                self.find_in_sorted_ranges(&self.pending_object_ranges[begin..end], address)
            {
                return Some(index);
            }
        }
        self.find_in_sorted_ranges(&self.sorted_object_ranges, address)
    }

    fn find_in_sorted_ranges(
        &self,
        ranges: &[(usize, usize, usize)],
        address: usize,
    ) -> Option<usize> {
        let mut position = ranges.partition_point(|&(start, _, _)| start <= address);
        while position != 0 {
            position -= 1;
            let (start, size, index) = ranges[position];
            if address.wrapping_sub(start) >= size {
                return None;
            }
            if self.objects[index].is_some() {
                return Some(index);
            }
            // A freed backing can be followed by a live allocation at the
            // same reused address. Continue only through that duplicate group.
        }
        None
    }

    fn find(&self, pointer: *const u8) -> Option<usize> {
        self.find_index(pointer)
            .map(|index| self.objects[index].as_ref().unwrap().address.as_ptr() as usize)
    }

    fn object(&self, address: usize) -> Option<&Allocation> {
        let index = self.find_index(address as *const u8)?;
        let object = self.objects[index].as_ref()?;
        (object.address.as_ptr() as usize == address).then_some(object)
    }

    fn object_mut(&mut self, address: usize) -> Option<&mut Allocation> {
        let index = self.find_index(address as *const u8)?;
        let object = self.objects[index].as_mut()?;
        (object.address.as_ptr() as usize == address).then_some(object)
    }

    fn object_count(&self) -> usize {
        self.objects
            .iter()
            .filter(|object| object.is_some())
            .count()
    }

    #[inline(always)]
    fn insert_object(&mut self, start: usize, object: Allocation) {
        assert_eq!(start, object.address.as_ptr() as usize);
        debug_assert!(self.find(start as *const u8).is_none());
        let size = object.layout.size();
        let pooled = object.storage.pooled();
        let index = self.objects.len();
        self.objects.push(Some(object));
        if let Some(pooled) = pooled {
            self.allocator.bind(pooled, index);
        } else {
            self.pending_object_ranges.push((start, size, index));
        }
    }

    fn remove_object(&mut self, start: usize) -> Option<Allocation> {
        let index = self.find_index(start as *const u8)?;
        if self.objects[index].as_ref()?.address.as_ptr() as usize != start {
            return None;
        }
        let object = self.objects[index].take();
        if object.is_some() {
            RECLAIM_EPOCH.with(|epoch| epoch.set(epoch.get() + 1));
        }
        object
    }

    fn prepare_pointer_queries(&mut self) {
        let begin = self.pending_sorted_count;
        let end = self.pending_object_ranges.len();
        if begin == end {
            return;
        }
        self.pending_object_ranges[begin..end].sort_unstable_by_key(|range| range.0);
        self.pending_sorted_runs.push((begin, end));
        self.pending_sorted_count = end;
    }

    fn rebuild_object_ranges(&mut self) {
        self.objects.retain(|object| object.is_some());
        self.allocator.clear_bindings();
        self.sorted_object_ranges.clear();
        for (index, object) in self.objects.iter().enumerate() {
            let object = object.as_ref().unwrap();
            if let Some(pooled) = object.storage.pooled() {
                self.allocator.bind(pooled, index);
            } else {
                self.sorted_object_ranges.push((
                    object.address.as_ptr() as usize,
                    object.layout.size(),
                    index,
                ));
            }
        }
        self.sorted_object_ranges
            .sort_unstable_by_key(|range| range.0);
        self.pending_object_ranges.clear();
        self.pending_sorted_runs.clear();
        self.pending_sorted_count = 0;
        self.index_merge = None;
    }

    fn indexed_range(&self, pending: bool, position: usize) -> (usize, usize, usize) {
        if pending {
            self.pending_object_ranges[position]
        } else {
            self.sorted_object_ranges[position]
        }
    }

    fn prepare_collection_index_until(&mut self, deadline: Option<std::time::Instant>) -> bool {
        let mut trace = browser_tracing::span("gc", "LayoutHeap.PrepareIndex");
        self.prepare_pointer_queries();
        if self.index_merge.is_none() {
            if self.pending_object_ranges.is_empty() {
                return true;
            }
            let pending_count = self.pending_object_ranges.len();
            let mut sources = Vec::with_capacity(1 + self.pending_sorted_runs.len());
            if !self.sorted_object_ranges.is_empty() {
                sources.push(IndexMergeSource {
                    pending: false,
                    position: 0,
                    end: self.sorted_object_ranges.len(),
                });
            }
            for &(begin, end) in &self.pending_sorted_runs {
                sources.push(IndexMergeSource {
                    pending: true,
                    position: begin,
                    end,
                });
            }
            let mut heap = BinaryHeap::with_capacity(sources.len());
            for (source_id, source) in sources.iter().enumerate() {
                let (start, _, _) = self.indexed_range(source.pending, source.position);
                heap.push(Reverse((start, source_id)));
            }
            self.index_merge = Some(IndexMergeState {
                sources,
                heap,
                output: Vec::with_capacity_in(
                    self.sorted_object_ranges.len() + pending_count,
                    self.sorted_object_ranges.allocator().clone(),
                ),
                pending_count,
            });
        }
        let mut state = self.index_merge.take().unwrap();
        let output_start = state.output.len();
        while deadline.is_none_or(|limit| std::time::Instant::now() < limit) {
            let Some(Reverse((_, source_id))) = state.heap.pop() else {
                break;
            };
            let source = &mut state.sources[source_id];
            let range = self.indexed_range(source.pending, source.position);
            if self.objects[range.2].is_some() {
                state.output.push(range);
            }
            source.position += 1;
            if source.position < source.end {
                let next = self.indexed_range(source.pending, source.position);
                state.heap.push(Reverse((next.0, source_id)));
            }
        }
        trace.set("ranges", (state.output.len() - output_start) as f64);
        if !state.heap.is_empty() {
            trace.set("complete", 0.0);
            self.index_merge = Some(state);
            return false;
        }

        let consumed = state.pending_count;
        self.sorted_object_ranges = state.output;
        self.pending_object_ranges.drain(..consumed);
        self.pending_sorted_runs.retain_mut(|(begin, end)| {
            if *end <= consumed {
                return false;
            }
            *begin -= consumed;
            *end -= consumed;
            true
        });
        self.pending_sorted_count -= consumed;
        trace.set("complete", 1.0);
        self.pending_object_ranges.is_empty()
    }

    fn alive(&self, pointer: *const u8) -> bool {
        if pointer.is_null() || pointer as usize == kMemberDeletedValue {
            return true;
        }
        if self.collecting && self.is_cached_strong_mark(pointer as usize) {
            return true;
        }
        let index = self
            .find_index(pointer)
            .expect("liveness query reached another heap");
        self.objects[index].as_ref().unwrap().marked
    }

    fn strong_mark_address_slot(address: usize) -> usize {
        // Fold allocation alignment and higher address bits. The full address,
        // rather than this slot or an unchecked interval, establishes a hit.
        ((address >> 4) ^ (address >> 16)) & 1023
    }

    fn is_cached_strong_mark(&self, address: usize) -> bool {
        (address != 0
            && self.strong_marked_addresses[Self::strong_mark_address_slot(address)] == address)
            || self
                .strong_marked_ranges
                .iter()
                .any(|&(start, size)| address.wrapping_sub(start) < size)
    }

    fn mark(&mut self, pointer: *const u8) {
        if pointer.is_null() || pointer as usize == kMemberDeletedValue {
            return;
        }
        if self.profile_collection {
            self.profile_mark_edges += 1;
        }
        if self.collecting && self.is_cached_strong_mark(pointer as usize) {
            if self.profile_collection {
                self.profile_mark_cache_hits += 1;
            }
            // An interval hit also establishes this exact interior address.
            self.strong_marked_addresses[Self::strong_mark_address_slot(pointer as usize)] =
                pointer as usize;
            return;
        }
        // Keep the interval lookup's Allocation instead of searching the same
        // BTree again by its base address. Interior pointers still mark the
        // whole allocation, and pointers beyond its end remain invalid.
        let index = self
            .find_index(pointer)
            .expect("Trace reached an object outside the layout heap");
        let object = self.objects[index].as_mut().unwrap();
        assert!(
            object.trace.is_some() && object.destroy.is_some(),
            "Trace reached an unfinished allocation"
        );
        if !object.strongly_marked {
            object.marked = true;
            object.strongly_marked = true;
            self.worklist.push(TraceWorkItem {
                address: object.address.as_ptr(),
                trace: object.trace.unwrap(),
            });
        }
        if self.collecting {
            // Store only after the original interval/finished-object checks and
            // a strong mark. Weak backing marks must never enter this cache.
            self.strong_marked_addresses[Self::strong_mark_address_slot(pointer as usize)] =
                pointer as usize;
            self.strong_marked_ranges[self.next_strong_marked_range] =
                (object.address.as_ptr() as usize, object.layout.size());
            self.next_strong_marked_range =
                (self.next_strong_marked_range + 1) % self.strong_marked_ranges.len();
        }
    }

    fn collect_marks(&mut self) -> Vec<usize> {
        assert_eq!(self.scopes, 0);
        assert!(!self.collecting);
        self.collecting = true;
        self.profile_collection = browser_tracing::profile_input();
        self.profile_mark_edges = 0;
        self.profile_mark_cache_hits = 0;
        let profile = self.profile_collection.then(std::time::Instant::now);
        self.strong_marked_ranges = [(0, 0); 4];
        self.next_strong_marked_range = 0;
        self.strong_marked_addresses.fill(0);
        self.activity_since_collection = false;
        self.allocated_bytes_since_collection = 0;
        self.collection_requested = false;
        let mut root_trace = browser_tracing::span("gc", "LayoutHeap.RootRegistry");
        root_trace.set("slots", self.roots.len() as f64);
        let roots = self.roots.live_roots();
        root_trace.set("live_cells", roots.len() as f64);
        drop(root_trace);
        let reset_trace = browser_tracing::span("gc", "LayoutHeap.ResetMarks");
        for object in self.objects.iter_mut().filter_map(Option::as_mut) {
            object.marked = false;
            object.strongly_marked = false;
        }
        self.worklist.clear();
        self.weak_slots.clear();
        self.weak_roots.clear();
        self.weak_backings.clear();
        self.ephemerons.clear();
        drop(reset_trace);
        let mut roots_trace = browser_tracing::span("gc", "LayoutHeap.MarkRoots");
        roots_trace.set("live_cells", roots.len() as f64);
        for root in roots {
            if root.weak {
                self.weak_roots.push(root);
            } else {
                self.mark(root.get());
            }
        }
        drop(roots_trace);
        let roots_done = profile.map(|start| start.elapsed());
        let mut mark_trace = browser_tracing::span("gc", "LayoutHeap.MarkGraph");
        let mut visitor = Visitor { heap: self };
        let mut traced_objects = 0;
        loop {
            while let Some(item) = visitor.heap.worklist.pop() {
                traced_objects += 1;
                // The payload stays allocated throughout mark/weak processing;
                // collection cannot allocate/free/cancel an object while tracing.
                // The callback was validated when this exact object was marked.
                unsafe { (item.trace)(item.address, &mut visitor) };
            }
            let mut processed = false;
            for index in 0..visitor.heap.ephemerons.len() {
                let edge = &visitor.heap.ephemerons[index];
                if !edge.processed && visitor.heap.alive(edge.key) {
                    let (value, trace) = (edge.value, edge.trace);
                    visitor.heap.ephemerons[index].processed = true;
                    unsafe { trace(value, &mut visitor) };
                    processed = true;
                }
            }
            if !processed && visitor.heap.worklist.is_empty() {
                break;
            }
        }
        mark_trace.set("traced_objects", traced_objects as f64);
        drop(mark_trace);
        let trace_done = profile.map(|start| start.elapsed());
        let weak_trace = browser_tracing::span("gc", "LayoutHeap.ProcessWeak");
        {
            let broker = LivenessBroker {
                heap: &*visitor.heap,
            };
            for backing in &visitor.heap.weak_backings {
                if !broker.heap.object(backing.address).unwrap().strongly_marked {
                    (backing.callback)(&broker, backing.owner);
                }
            }
            for slot in &visitor.heap.weak_slots {
                if !broker.IsHeapObjectAlive((slot.get)(slot.slot)) {
                    (slot.clear)(slot.slot);
                }
            }
        }
        for index in 0..visitor.heap.weak_roots.len() {
            let root = &visitor.heap.weak_roots[index];
            if !visitor.heap.alive(root.get()) {
                if let Some(slot) = root.clear() {
                    visitor.heap.roots.release(slot);
                }
            }
        }
        drop(weak_trace);
        let weak_done = profile.map(|start| start.elapsed());
        let dead_trace = browser_tracing::span("gc", "LayoutHeap.FindDead");
        let mut dead = Vec::new();
        for object in visitor.heap.objects.iter().flatten() {
            if !object.marked {
                dead.push(object.address.as_ptr() as usize);
            }
        }
        drop(dead_trace);
        if let Some(start) = profile {
            let elapsed = start.elapsed();
            eprintln!(
                "layout-gc-mark-profile objects={} roots={} traced={} dead={} edges={} cache_hits={} roots_ms={:.3} trace_ms={:.3} weak_ms={:.3} dead_scan_ms={:.3} total_ms={:.3}",
                visitor.heap.object_count(),
                visitor.heap.roots.len(),
                traced_objects,
                dead.len(),
                visitor.heap.profile_mark_edges,
                visitor.heap.profile_mark_cache_hits,
                roots_done.unwrap().as_secs_f64() * 1000.0,
                (trace_done.unwrap() - roots_done.unwrap()).as_secs_f64() * 1000.0,
                (weak_done.unwrap() - trace_done.unwrap()).as_secs_f64() * 1000.0,
                (elapsed - weak_done.unwrap()).as_secs_f64() * 1000.0,
                elapsed.as_secs_f64() * 1000.0,
            );
        }
        visitor.heap.profile_collection = false;
        dead
    }
}

// The renderer creates one layout arena for all documents assigned to it.
// The arena owns its handles for its entire life, never switching with the
// active Page. Standalone callers can keep lazy, uninstrumented construction.
struct LocalHeap(std::cell::OnceCell<RefCell<HeapState>>);

impl std::ops::Deref for LocalHeap {
    type Target = RefCell<HeapState>;
    fn deref(&self) -> &Self::Target {
        self.0.get_or_init(|| RefCell::new(HeapState::new()))
    }
}

/// Called once when constructing a renderer, before any document work.
pub fn InitializeLayoutHeap(owner: MemoryAllocator) {
    HEAP.with(|heap| {
        assert!(heap.0.set(RefCell::new(HeapState::new_in(owner))).is_ok(), "layout heap already initialized");
    });
}

thread_local! {
    static HEAP: LocalHeap = const { LocalHeap(std::cell::OnceCell::new()) };
    static SWEEPING: Cell<bool> = const { Cell::new(false) };
    // Incremented whenever an object leaves the heap. An address confirmed
    // live in the current epoch stays live until the next reclaim, so
    // IsManagedLayoutAddress can answer repeated queries for the same object
    // without searching the allocation index.
    static RECLAIM_EPOCH: Cell<u64> = const { Cell::new(0) };
    static LIVE_ADDRESS_CACHE: RefCell<[(usize, u64); LIVE_ADDRESS_CACHE_SIZE]> =
        const { RefCell::new([(0, u64::MAX); LIVE_ADDRESS_CACHE_SIZE]) };
}

const LIVE_ADDRESS_CACHE_SIZE: usize = 1024;

#[inline]
fn live_address_cache_slot(address: usize) -> usize {
    ((address >> 4) ^ (address >> 14)) & (LIVE_ADDRESS_CACHE_SIZE - 1)
}

// cppgc supports atomic marking with incremental sweeping. No mutation may
// interleave with mark/weak processing. After marking, only the fixed dead set
// is swept; new allocations and changes to surviving objects belong to the next
// collection. All finalizers finish before metadata/storage is released, since
// source destructors can inspect other dead allocations.
struct SweepState {
    dead: Vec<usize>,
    finalized: usize,
    released: usize,
    before_bytes: usize,
}

fn start_collection() {
    let mut trace = browser_tracing::span("gc", "LayoutHeap.StartCollection");
    HEAP.with(|heap| {
        let mut heap = heap.borrow_mut();
        assert!(
            heap.sweep.is_none(),
            "finish sweeping before starting another collection"
        );
        assert!(
            heap.index_merge.is_none() && heap.pending_object_ranges.is_empty(),
            "finish preparing the collection index before marking"
        );
        trace.set("objects", heap.object_count() as f64);
        trace.set("roots", heap.roots.used as f64);
        trace.set("root_slots", heap.roots.len() as f64);
        let before_bytes = heap.heap_bytes;
        let dead = heap.collect_marks();
        trace.set("reclaimed_objects", dead.len() as f64);
        heap.sweep = Some(SweepState {
            dead,
            finalized: 0,
            released: 0,
            before_bytes,
        });
        heap.collecting = false;
    });
}

fn sweep_until(deadline: Option<std::time::Instant>) {
    let mut state = HEAP.with(|heap| {
        let mut heap = heap.borrow_mut();
        assert_eq!(heap.scopes, 0);
        assert!(!heap.collecting);
        let state = heap.sweep.take().expect("pending sweep");
        heap.collecting = true;
        state
    });
    let has_time = || deadline.is_none_or(|limit| std::time::Instant::now() < limit);
    SWEEPING.set(true);
    {
        let mut trace = browser_tracing::span("gc", "LayoutHeap.Finalize");
        let started = state.finalized;
        while state.finalized < state.dead.len() && has_time() {
            let address = state.dead[state.finalized];
            let destroy = HEAP.with(|heap| {
                heap.borrow_mut()
                    .object_mut(address)
                    .unwrap()
                    .destroy
                    .take()
            });
            if let Some(destroy) = destroy {
                unsafe { destroy(address as *mut u8) };
            }
            state.finalized += 1;
        }
        trace.set("objects", (state.finalized - started) as f64);
    }
    {
        let mut trace = browser_tracing::span("gc", "LayoutHeap.Sweep");
        let started = state.released;
        if state.finalized == state.dead.len() {
            HEAP.with(|heap| {
                let mut heap = heap.borrow_mut();
                while state.released < state.dead.len() && has_time() {
                    let address = state.dead[state.released];
                    let object = heap.remove_object(address).unwrap();
                    heap.heap_bytes = heap.heap_bytes.saturating_sub(object.layout.size());
                    if let Some(pooled) = object.storage.pooled() {
                        heap.allocator.release(object.address, pooled);
                    }
                    drop(object);
                    state.released += 1;
                }
            });
        }
        trace.set("objects", (state.released - started) as f64);
    }
    HEAP.with(|heap| {
        let mut heap = heap.borrow_mut();
        if state.released == state.dead.len() {
            heap.rebuild_object_ranges();
            heap.weak_slots.clear();
            heap.weak_roots.clear();
            heap.weak_backings.clear();
            heap.ephemerons.clear();
            heap.collections_completed = heap.collections_completed.saturating_add(1);
            heap.last_before_bytes = state.before_bytes;
            heap.last_after_bytes = heap.heap_bytes;
            heap.last_reclaimed_objects = state.dead.len();
        } else {
            heap.sweep = Some(state);
        }
        heap.collecting = false;
    });
    SWEEPING.set(false);
}

fn collect() {
    let _trace = browser_tracing::span("gc", "LayoutHeap.Collect");
    if HEAP.with(|heap| heap.borrow().sweep.is_some()) {
        sweep_until(None);
    }
    while !HEAP.with(|heap| heap.borrow_mut().prepare_collection_index_until(None)) {}
    start_collection();
    sweep_until(None);
}

/// Run one non-nestable foreground GC task on the heap owner. This corresponds
/// to cppgc's atomic marking / incremental sweeping mode. The deadline covers
/// both mark and sweep; marking and an individual destructor remain atomic.
/// The owner reposts while IsLayoutHeapCollectionRequested() remains true.
pub fn CollectLayoutHeapIncrementally(budget: std::time::Duration) {
    let deadline = std::time::Instant::now() + budget;
    let mut trace = browser_tracing::span("gc", "LayoutHeap.CollectionTask");
    let (requested, sweeping) = HEAP.with(|heap| {
        let heap = heap.borrow();
        assert_eq!(heap.scopes, 0);
        assert!(!heap.collecting);
        (heap.collection_requested, heap.sweep.is_some())
    });
    trace.set("starts_collection", (requested && !sweeping) as u8 as f64);
    if !sweeping {
        if !requested {
            return;
        }
        let prepared = HEAP.with(|heap| {
            heap.borrow_mut()
                .prepare_collection_index_until(Some(deadline))
        });
        if !prepared {
            trace.set("pending", 1.0);
            return;
        }
        // Marking is the atomic phase. Once its pointer index is ready, finish
        // it even when this task's sweep budget has expired; sweep_until()
        // observes the deadline and yields before running any finalizer. This
        // also freezes the dead set before mutator work resumes, as cppgc does.
        start_collection();
    }
    sweep_until(Some(deadline));
    trace.set("pending", IsLayoutHeapCollectionRequested() as u8 as f64);
}

// cpp: foundation/blink_base/heap/heap.h:61-76
pub struct LayoutHeapScope {
    reuse_unchanged_heap: bool,
    defer_collection: bool,
}

impl LayoutHeapScope {
    // Report the scope's opener when a finalizer re-enters the heap during
    // a collection (the iteration profile carries no symbols).
    #[track_caller]
    pub fn new() -> Self {
        let caller = std::panic::Location::caller();
        HEAP.with(|heap| {
            let mut heap = heap.borrow_mut();
            assert!(
                !heap.collecting,
                "cannot enter a scope during collection (opened at {caller})"
            );
            heap.scopes += 1;
        });
        Self {
            reuse_unchanged_heap: false,
            defer_collection: false,
        }
    }

    /// An unchanged resident layout may reuse the last completed collection.
    /// Allocation or Persistent root changes still force collection at this
    /// scope exit. Other scopes keep their existing eager collection behavior.
    /// This is a conservative local adapter to cppgc allocation-driven GC;
    /// no incremental collector, growing thresholds or write barrier is added.
    pub fn AllowUnchangedReuse(&mut self) {
        self.reuse_unchanged_heap = true;
    }

    /// Keep a browser lifecycle operation free of stop-the-world collection.
    /// Allocations still raise the heap's collection request; the owner event
    /// loop services that request from a low-priority turn. This is the small
    /// synchronous collector's equivalent of cppgc scheduling collection from
    /// allocation pressure instead of collecting at every Blink API boundary.
    pub fn DeferCollection(&mut self) {
        self.defer_collection = true;
    }
}

impl Default for LayoutHeapScope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LayoutHeapScope {
    fn drop(&mut self) {
        let collect_now = HEAP.with(|heap| {
            let mut heap = heap.borrow_mut();
            assert!(heap.scopes > 0);
            heap.scopes -= 1;
            if heap.scopes != 0 {
                return false;
            }
            heap.prepare_pointer_queries();
            !self.defer_collection && (!self.reuse_unchanged_heap || heap.activity_since_collection)
        });
        if collect_now {
            collect();
        }
    }
}

pub struct Visitor<'a> {
    heap: &'a mut HeapState,
}

impl Visitor<'_> {
    pub fn IsConcurrent(&self) -> bool {
        false
    }
    pub fn Trace<T: Traceable + ?Sized>(&mut self, value: &T) {
        value.Trace(self);
    }
    pub fn TraceStrongly<T: ?Sized>(&mut self, value: &WeakMember<T>) {
        if let Some(pointer) = value.GetNonNull() {
            self.heap.mark(pointer.as_ptr() as *const u8);
        }
    }
    pub fn TraceEphemeron<K: ?Sized, V: Traceable>(&mut self, key: &WeakMember<K>, value: &V) {
        unsafe fn trace_value<V: Traceable>(pointer: *const u8, visitor: &mut Visitor<'_>) {
            (&*(pointer as *const V)).Trace(visitor);
        }
        let key = key
            .GetNonNull()
            .map_or(std::ptr::null(), |p| p.as_ptr() as *const u8);
        self.heap.ephemerons.push(Ephemeron {
            key,
            value: value as *const V as *const u8,
            trace: trace_value::<V>,
            processed: false,
        });
    }
    pub fn TraceWeakBacking<T: Traceable>(
        &mut self,
        backing: *const T,
        callback: fn(&LivenessBroker<'_>, *const ()),
        owner: *const (),
    ) {
        if backing.is_null() {
            return;
        }
        let address = self
            .heap
            .find(backing as *const u8)
            .expect("weak backing belongs to another heap");
        assert_eq!(address, backing as usize);
        self.heap.object_mut(address).unwrap().marked = true;
        self.heap.weak_backings.push(WeakBacking {
            address,
            owner,
            callback,
        });
        if !self.heap.object(address).unwrap().strongly_marked {
            backing.Trace(self);
        }
    }
}

pub struct LivenessBroker<'a> {
    heap: &'a HeapState,
}

impl LivenessBroker<'_> {
    pub fn IsHeapObjectAlive<T: ?Sized>(&self, pointer: *const T) -> bool {
        self.heap.alive(pointer as *const u8)
    }
}

// cpp: foundation/blink_base/heap/garbage_collected.h:34-70
pub fn MakeGarbageCollected<T: Traceable + 'static>(value: T) -> *mut T {
    unsafe { MakeGarbageCollectedWithAdditionalBytes(0, |pointer: *mut T| pointer.write(value)) }
}

/// Allocates and default-constructs a managed object directly in its final
/// heap slot. This is the Rust equivalent of
/// `MakeGarbageCollected<T>()`: large inline-capacity containers must not be
/// materialized on the stack and then copied into the managed heap.
pub fn MakeGarbageCollectedDefault<T: Traceable + Default + 'static>() -> *mut T {
    unsafe {
        MakeGarbageCollectedWithAdditionalBytes(0, |pointer: *mut T| pointer.write(T::default()))
    }
}

/// Allocates a managed object with trailing storage. `init` must initialize
/// exactly one `T` at `pointer` before returning, as C++ placement-new does.
///
/// # Safety
/// The caller must fully initialize `T` even if it uses the trailing bytes.
/// Those bytes must not be accessed after the allocation is collected.
pub unsafe fn MakeGarbageCollectedWithAdditionalBytes<T: Traceable + 'static>(
    additional: usize,
    init: impl FnOnce(*mut T),
) -> *mut T {
    unsafe fn trace_object<T: Traceable>(pointer: *const u8, visitor: &mut Visitor<'_>) {
        (&*(pointer as *const T)).Trace(visitor);
    }
    unsafe fn destroy_object<T>(pointer: *mut u8) {
        std::ptr::drop_in_place(pointer as *mut T);
    }
    let (address, mut pending) = allocate_pending(Layout::new::<T>(), additional);
    let pointer = address.as_ptr().cast::<T>();
    // The initializer may allocate other managed objects. Never hold a heap
    // borrow across it, or expose this object to tracing before it returns.
    init(pointer);
    publish_initialized(&mut pending, trace_object::<T>, destroy_object::<T>);
    pointer
}

// Keep the allocator and heap accounting out of each placement constructor.
#[inline(never)]
fn allocate_pending(payload: Layout, additional: usize) -> (NonNull<u8>, PendingAllocation) {
    let size = payload
        .size()
        .checked_add(additional)
        .expect("layout allocation size overflow")
        .max(1);
    let layout = Layout::from_size_align(size, payload.align()).expect("invalid layout allocation");
    #[cfg(debug_assertions)]
    HEAP.with(|heap| {
        let heap = heap.borrow();
        debug_assert!(
            heap.scopes > 0 && !heap.collecting,
            "layout allocation requires LayoutHeapScope"
        );
    });
    let (address, storage) = HEAP.with(|heap| heap.borrow_mut().allocator.allocate(layout));
    let pending = PendingAllocation {
        allocation: Some(Allocation {
            address,
            layout,
            storage,
            trace: None,
            destroy: None,
            marked: false,
            strongly_marked: false,
        }),
    };
    (address, pending)
}

// Safety: the guard must contain a fully initialized object matching both callbacks.
#[inline(never)]
unsafe fn publish_initialized(pending: &mut PendingAllocation, trace: TraceFn, destroy: DestroyFn) {
    let block = pending.allocation.as_mut().unwrap();
    block.trace = Some(trace);
    block.destroy = Some(destroy);
    let address = block.address;
    let layout = block.layout;
    HEAP.with(|heap| {
        let mut heap = heap.borrow_mut();
        // Registration follows complete initialization. Collection cannot run
        // inside LayoutHeapScope, so no trace can observe the object between
        // placement construction and this insertion.
        heap.activity_since_collection = true;
        heap.allocated_bytes_since_collection = heap
            .allocated_bytes_since_collection
            .saturating_add(layout.size());
        // cppgc grows the heap between collections and schedules GC from
        // allocation pressure. Our collector is currently synchronous, so a
        // moderately sized budget keeps it out of every layout while bounding
        // transient garbage until the owner services the request while idle.
        const MIN_ALLOCATION_BUDGET: usize = 4 * 1024 * 1024;
        let budget = MIN_ALLOCATION_BUDGET.max(heap.heap_bytes / 2);
        if heap.allocated_bytes_since_collection >= budget {
            heap.collection_requested = true;
        }
        heap.insert_object(
            address.as_ptr() as usize,
            pending.allocation.take().unwrap(),
        );
        heap.heap_bytes = heap.heap_bytes.saturating_add(layout.size());
    });
}

// The collector only needs an address. Tracing is dispatched by the allocation,
// so all typed handles can share one concrete registry entry.
struct RootCell {
    pointer: AtomicPtr<u8>,
    weak: bool,
    owner: std::thread::ThreadId,
    // Index + 1; zero means that this cleared cell owns no region slot.
    registration: AtomicUsize,
}
impl RootCell {
    fn get(&self) -> *mut u8 {
        self.pointer.load(Ordering::Relaxed)
    }
    fn clear(&self) -> Option<usize> {
        self.pointer.store(std::ptr::null_mut(), Ordering::Relaxed);
        self.registration.swap(0, Ordering::Relaxed).checked_sub(1)
    }
    fn check_thread(&self) {
        assert_eq!(
            self.owner,
            std::thread::current().id(),
            "Persistent belongs to another thread"
        );
    }
    fn assign(self: &Arc<Self>, pointer: *mut u8) {
        self.check_thread();
        if pointer.is_null() {
            self.clear_handle();
            return;
        }
        assert!(
            IsManagedLayoutAddress(pointer),
            "Persistent requires a managed layout object"
        );
        // cppgc BasicPersistent::Assign reuses a non-null handle's node;
        // assigning null/Clear/Drop returns it to the region's free list.
        HEAP.with(|heap| {
            let mut heap = heap.borrow_mut();
            assert!(!heap.collecting);
            if self.registration.load(Ordering::Relaxed) == 0 {
                let index = heap.roots.allocate(Arc::downgrade(self));
                self.registration.store(index + 1, Ordering::Relaxed);
            }
            if self.pointer.load(Ordering::Relaxed) != pointer {
                heap.activity_since_collection = true;
            }
        });
        self.pointer.store(pointer, Ordering::Relaxed);
    }
    fn clear_handle(&self) {
        if self.get().is_null() && self.registration.load(Ordering::Relaxed) == 0 {
            return;
        }
        HEAP.with(|heap| {
            let mut heap = heap.borrow_mut();
            if !self.get().is_null() {
                heap.activity_since_collection = true;
            }
            if let Some(index) = self.clear() {
                heap.roots.release(index);
            }
        });
    }
    fn release_on_drop(&self) {
        if self.owner == std::thread::current().id()
            && !self.pointer.load(Ordering::Relaxed).is_null()
        {
            let _ = HEAP.try_with(|heap| {
                if let Ok(mut heap) = heap.try_borrow_mut() {
                    heap.activity_since_collection = true;
                    if let Some(index) = self.clear() {
                        heap.roots.release(index);
                    }
                }
            });
        }
    }
}
// cpp: foundation/blink_base/heap/persistent.h:12-78
pub struct BasicPersistent<T, const WEAK: bool> {
    slot: Arc<RootCell>,
    // Keep T invariant like AtomicPtr<T>. Only the handle restores its type.
    marker: std::marker::PhantomData<fn(T) -> T>,
}
impl<T, const WEAK: bool> std::fmt::Debug for BasicPersistent<T, WEAK> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BasicPersistent")
            .field("pointer", &self.slot.pointer.load(Ordering::Relaxed))
            .field("weak", &WEAK)
            .finish()
    }
}
pub type Persistent<T> = BasicPersistent<T, false>;
pub type WeakPersistent<T> = BasicPersistent<T, true>;

impl<T: 'static, const WEAK: bool> BasicPersistent<T, WEAK> {
    pub fn new() -> Self {
        Self {
            marker: std::marker::PhantomData,
            slot: Arc::new(RootCell {
                pointer: AtomicPtr::new(std::ptr::null_mut()),
                weak: WEAK,
                owner: std::thread::current().id(),
                registration: AtomicUsize::new(0),
            }),
        }
    }
    pub fn from_ptr(pointer: *mut T) -> Self {
        let mut result = Self::new();
        result.Assign(pointer);
        result
    }
    pub fn Get(&self) -> *mut T {
        debug_assert_eq!(
            self.slot.owner,
            std::thread::current().id(),
            "Persistent belongs to another thread"
        );
        let pointer = self.slot.get().cast::<T>();
        debug_assert!(
            pointer.is_null() || IsManagedLayoutAddress(pointer),
            "Persistent refers to a reclaimed object"
        );
        pointer
    }
    pub fn Assign(&mut self, pointer: *mut T) {
        self.slot.assign(pointer.cast());
    }
    pub fn Clear(&mut self) {
        self.slot.check_thread();
        self.slot.clear_handle();
    }
    pub fn Release(&mut self) -> *mut T {
        let pointer = self.Get();
        self.Clear();
        pointer
    }
    pub fn Swap(&mut self, other: &mut Self) {
        let pointer = self.Get();
        self.Assign(other.Get());
        other.Assign(pointer);
    }
}
impl<T, const WEAK: bool> Drop for BasicPersistent<T, WEAK> {
    fn drop(&mut self) {
        self.slot.release_on_drop();
    }
}
impl<T: 'static, const WEAK: bool> Default for BasicPersistent<T, WEAK> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: 'static, const WEAK: bool> Clone for BasicPersistent<T, WEAK> {
    fn clone(&self) -> Self {
        Self::from_ptr(self.Get())
    }
}

pub fn IsLayoutHeapSweepingOnOwningThread() -> bool {
    SWEEPING.get()
}
pub fn IsManagedLayoutAddress<T: ?Sized>(pointer: *const T) -> bool {
    is_managed_address(pointer as *const u8 as usize)
}

#[inline(never)]
fn is_managed_address(address: usize) -> bool {
    let epoch = RECLAIM_EPOCH.get();
    let slot = live_address_cache_slot(address);
    if LIVE_ADDRESS_CACHE.with(|cache| cache.borrow()[slot] == (address, epoch)) {
        return true;
    }
    let live = HEAP.with(|heap| heap.borrow().find(address as *const u8).is_some());
    if live {
        LIVE_ADDRESS_CACHE.with(|cache| cache.borrow_mut()[slot] = (address, epoch));
    }
    live
}

/// Publish allocations made so far to the immutable pointer-query index by
/// sorting only the newly appended suffix.
pub fn PrepareLayoutHeapForPointerQueries() {
    HEAP.with(|heap| heap.borrow_mut().prepare_pointer_queries());
}

pub fn LayoutObjectSize<T: ?Sized>(pointer: *const T) -> usize {
    HEAP.with(|heap| {
        let heap = heap.borrow();
        let address = pointer as *const u8 as usize;
        assert_eq!(heap.find(pointer as *const u8), Some(address));
        heap.object(address).unwrap().layout.size()
    })
}
pub fn FreeLayoutBacking<T: ?Sized>(pointer: *mut T) {
    if pointer.is_null() || SWEEPING.get() {
        return;
    }
    let destroy = HEAP.with(|heap| {
        let mut heap = heap.borrow_mut();
        assert!(heap.scopes > 0 && !heap.collecting);
        let address = pointer as *mut u8 as usize;
        heap.object_mut(address)
            .expect("backing belongs to another heap")
            .destroy
            .take()
    });
    if let Some(destroy) = destroy {
        unsafe { destroy(pointer as *mut u8) };
    }
    HEAP.with(|heap| {
        let mut heap = heap.borrow_mut();
        if let Some(object) = heap.remove_object(pointer as *mut u8 as usize) {
            heap.heap_bytes = heap.heap_bytes.saturating_sub(object.layout.size());
            if let Some(pooled) = object.storage.pooled() {
                heap.allocator.release(object.address, pooled);
            }
            drop(object);
        }
    });
}
pub fn LayoutHeapAllocationCountForTesting() -> usize {
    HEAP.with(|heap| heap.borrow().object_count())
}
pub fn CollectLayoutHeapForTesting() {
    collect();
}

/// True once allocation pressure asks the owner event loop for a collection.
/// The query is side-effect free and is valid only on the layout heap's owner
/// thread, like all other heap operations.
pub fn IsLayoutHeapCollectionRequested() -> bool {
    HEAP.with(|heap| {
        let heap = heap.borrow();
        heap.collection_requested || heap.sweep.is_some()
    })
}

/// Ask the next low-priority owner turn to collect, for example after an
/// entire document has been retired.
pub fn RequestLayoutHeapCollection() {
    HEAP.with(|heap| heap.borrow_mut().collection_requested = true);
}

/// At the end of a document sequence its last Persistent roots have just
/// been released. A prior collection during shutdown can already have
/// serviced the pressure request while those roots were still live.
/// Like Blink's full collection (thread_state.cc:199-213), account for
/// finalizers releasing more roots. On this owner heap, marking clears
/// activity_since_collection and sweeping cannot allocate managed objects:
/// only a changed root set can require another pass.
pub fn CollectLayoutHeapAfterDetach() {
    while HEAP.with(|heap| {
        let heap = heap.borrow();
        heap.activity_since_collection || heap.collection_requested || heap.sweep.is_some()
    }) {
        collect();
    }
}

/// Service an allocation-driven request outside input/layout/frame work.
/// Returns whether a collection ran.
pub fn CollectLayoutHeapIfRequested() -> bool {
    let requested = HEAP.with(|heap| {
        let heap = heap.borrow();
        assert_eq!(heap.scopes, 0, "cannot collect inside a layout heap scope");
        !heap.collecting && (heap.collection_requested || heap.sweep.is_some())
    });
    if requested {
        collect();
    }
    requested
}

#[cfg(test)]
mod interval_lookup_tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn allocate(heap: &mut HeapState, size: usize) -> usize {
        let layout = Layout::from_size_align(size, 8).unwrap();
        let address = NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) }).unwrap();
        let start = address.as_ptr() as usize;
        heap.insert_object(
            start,
            Allocation {
                address,
                layout,
                storage: Storage::Large(Default::default()),
                trace: Some(|_, _| {}),
                destroy: Some(|_| {}),
                marked: false,
                strongly_marked: false,
            },
        );
        start
    }

    // Exact previous lookup/mark policy, retained only as a test reference.
    fn reference_mark(heap: &mut HeapState, pointer: *const u8) {
        if pointer.is_null() || pointer as usize == kMemberDeletedValue {
            return;
        }
        let index = heap
            .find_index(pointer)
            .expect("Trace reached an object outside the layout heap");
        let object = heap.objects[index].as_mut().unwrap();
        assert!(
            object.trace.is_some() && object.destroy.is_some(),
            "Trace reached an unfinished allocation"
        );
        if !object.strongly_marked {
            object.marked = true;
            object.strongly_marked = true;
            heap.worklist.push(TraceWorkItem {
                address: object.address.as_ptr(),
                trace: object.trace.unwrap(),
            });
        }
    }

    fn reference_alive(heap: &HeapState, pointer: *const u8) -> bool {
        if pointer.is_null() || pointer as usize == kMemberDeletedValue {
            return true;
        }
        let index = heap
            .find_index(pointer)
            .expect("liveness query reached another heap");
        heap.objects[index].as_ref().unwrap().marked
    }

    #[test]
    fn interval_lookup_matches_previous_mark_and_liveness_at_every_byte() {
        let mut actual = HeapState::new();
        let mut reference = HeapState::new();
        let starts: Vec<_> = (1..=32)
            .map(|size| {
                (
                    allocate(&mut actual, size),
                    allocate(&mut reference, size),
                    size,
                )
            })
            .collect();
        for &(a, b, size) in starts.iter().rev() {
            for offset in (0..size).rev() {
                let a_ptr = (a + offset) as *const u8;
                let b_ptr = (b + offset) as *const u8;
                assert_eq!(actual.alive(a_ptr), reference_alive(&reference, b_ptr));
                actual.mark(a_ptr);
                reference_mark(&mut reference, b_ptr);
                assert_eq!(actual.alive(a_ptr), reference_alive(&reference, b_ptr));
                assert_eq!(
                    actual.object(a).unwrap().marked,
                    reference.object(b).unwrap().marked
                );
                assert_eq!(
                    actual.object(a).unwrap().strongly_marked,
                    reference.object(b).unwrap().strongly_marked
                );
                assert_eq!(actual.worklist.len(), reference.worklist.len());
            }
        }
        assert_eq!(actual.worklist.len(), starts.len());
        for pointer in [std::ptr::null(), kMemberDeletedValue as *const u8] {
            let length = actual.worklist.len();
            actual.mark(pointer);
            reference_mark(&mut reference, pointer);
            assert_eq!(actual.worklist.len(), length);
            assert!(actual.alive(pointer));
            assert_eq!(actual.alive(pointer), reference_alive(&reference, pointer));
        }
        assert_eq!(
            actual
                .worklist
                .iter()
                .map(|item| item.address as usize)
                .collect::<Vec<_>>(),
            starts.iter().rev().map(|&(a, _, _)| a).collect::<Vec<_>>()
        );
    }

    #[test]
    fn interval_lookup_preserves_outside_and_unfinished_assertions() {
        for (has_trace, has_destroy) in [(true, true), (false, true), (true, false)] {
            let mut heap = HeapState::new();
            let start = allocate(&mut heap, 16);
            if !has_trace {
                heap.object_mut(start).unwrap().trace = None;
            }
            if !has_destroy {
                heap.object_mut(start).unwrap().destroy = None;
            }
            for address in [start - 1, start + 16, start + 17] {
                let pointer = address as *const u8;
                assert!(catch_unwind(AssertUnwindSafe(|| heap.mark(pointer))).is_err());
                assert!(
                    catch_unwind(AssertUnwindSafe(|| reference_mark(&mut heap, pointer))).is_err()
                );
                assert!(catch_unwind(AssertUnwindSafe(|| heap.alive(pointer))).is_err());
                assert!(
                    catch_unwind(AssertUnwindSafe(|| reference_alive(&heap, pointer))).is_err()
                );
            }
            if !has_trace || !has_destroy {
                for offset in [0, 1, 15] {
                    let pointer = (start + offset) as *const u8;
                    assert!(catch_unwind(AssertUnwindSafe(|| heap.mark(pointer))).is_err());
                    assert!(
                        catch_unwind(AssertUnwindSafe(|| reference_mark(&mut heap, pointer)))
                            .is_err()
                    );
                    assert!(!heap.alive(pointer));
                }
                assert!(heap.worklist.is_empty());
            }
        }
    }

    #[test]
    fn full_collection_preserves_interior_roots_weak_ephemerons_and_destruction_on_workers() {
        use std::rc::Rc;
        struct Counted {
            id: usize,
            drops: Rc<RefCell<Vec<usize>>>,
        }
        impl Traceable for Counted {
            fn Trace(&self, _: &mut Visitor<'_>) {}
        }
        impl Drop for Counted {
            fn drop(&mut self) {
                // Sweep must keep all allocation metadata until destructors finish.
                assert!(IsManagedLayoutAddress(self as *const Self));
                assert!(LayoutObjectSize(self as *const Self) >= std::mem::size_of::<Self>());
                self.drops.borrow_mut().push(self.id);
            }
        }
        struct Edges {
            strong_interior: *const u8,
            weak_interior: WeakMember<u8>,
            key: WeakMember<Counted>,
            value_key: WeakMember<Counted>,
            value: Member<Counted>,
            leaf: Member<Counted>,
        }
        impl Traceable for Edges {
            fn Trace(&self, visitor: &mut Visitor<'_>) {
                self.strong_interior.Trace(visitor);
                self.weak_interior.Trace(visitor);
                self.key.Trace(visitor);
                self.value_key.Trace(visitor);
                // Reverse dependency order requires an ephemeron fixed-point revisit.
                if self.value_key.GetNonNull().is_some() {
                    visitor.TraceEphemeron(&self.value_key, &self.leaf);
                }
                if self.key.GetNonNull().is_some() {
                    visitor.TraceEphemeron(&self.key, &self.value);
                }
            }
        }
        let workers: Vec<_> = (0..2)
            .map(|_| {
                std::thread::spawn(|| {
                    let drops = Rc::new(RefCell::new(Vec::new()));
                    let (root, mut key_root, weak);
                    {
                        let _scope = LayoutHeapScope::new();
                        let node = |id| {
                            MakeGarbageCollected(Counted {
                                id,
                                drops: drops.clone(),
                            })
                        };
                        let strong = node(1);
                        let dead = node(2);
                        let key = node(3);
                        let value = node(4);
                        let leaf = node(5);
                        weak = WeakPersistent::from_ptr(unsafe { dead.cast::<u8>().add(1) });
                        key_root = Persistent::from_ptr(key);
                        root = Persistent::from_ptr(MakeGarbageCollected(Edges {
                            strong_interior: unsafe { strong.cast::<u8>().add(1) },
                            weak_interior: WeakMember::from_ptr(unsafe {
                                dead.cast::<u8>().add(1)
                            }),
                            key: WeakMember::from_ptr(key),
                            value_key: WeakMember::from_ptr(value),
                            value: Member::from_ptr(value),
                            leaf: Member::from_ptr(leaf),
                        }));
                    }
                    assert_eq!(&*drops.borrow(), &[2]);
                    assert!(weak.Get().is_null());
                    assert!(unsafe { &*root.Get() }.weak_interior.Get().is_null());
                    key_root.Clear();
                    {
                        let _scope = LayoutHeapScope::new();
                    }
                    let mut dead = drops.borrow().clone();
                    dead.sort_unstable();
                    assert_eq!(dead, vec![2, 3, 4, 5]);
                    drop(root);
                    {
                        let _scope = LayoutHeapScope::new();
                    }
                    let mut dead = drops.borrow().clone();
                    dead.sort_unstable();
                    assert_eq!(dead, vec![1, 2, 3, 4, 5]);
                    assert_eq!(LayoutHeapAllocationCountForTesting(), 0);
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
    }
}

#[cfg(test)]
mod reuse_tests {
    use super::*;
    use std::rc::Rc;
    struct Counted {
        traces: Rc<Cell<usize>>,
        drops: Rc<Cell<usize>>,
    }
    impl Traceable for Counted {
        fn Trace(&self, _: &mut Visitor<'_>) {
            self.traces.set(self.traces.get() + 1);
        }
    }
    impl Drop for Counted {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
        }
    }
    #[test]
    fn root_registration_survives_clear_collection_reassign_clone_and_weak_clear() {
        let _scope = LayoutHeapScope::new();
        let a = MakeGarbageCollected(11u32);
        let b = MakeGarbageCollected(22u32);
        let keeper_a = Persistent::from_ptr(a);
        let keeper_b = Persistent::from_ptr(b);
        let mut root = Persistent::from_ptr(a);
        let mut weak = WeakPersistent::from_ptr(a);
        let count = HEAP.with(|heap| heap.borrow().roots.len());
        for _ in 0..100 {
            root.Assign(b);
            root.Clear();
            root.Assign(a);
            weak.Assign(b);
            weak.Clear();
            weak.Assign(a);
        }
        assert_eq!(HEAP.with(|heap| heap.borrow().roots.len()), count);
        let clone = root.clone();
        assert_eq!(HEAP.with(|heap| heap.borrow().roots.len()), count + 1);
        root.Clear();
        weak.Clear();
        // Nested scope cannot collect; finish the outer scope explicitly.
        drop(_scope);
        assert_eq!(*unsafe { &*clone.Get() }, 11);
        {
            let _scope = LayoutHeapScope::new();
            root.Assign(b);
            weak.Assign(b);
        }
        assert_eq!(HEAP.with(|heap| heap.borrow().roots.len()), count + 1);
        assert_eq!(root.Get(), b);
        drop(keeper_a);
        drop(keeper_b);
        drop(clone);
        root.Clear();
        {
            let _scope = LayoutHeapScope::new();
        }
        assert!(weak.Get().is_null());
        let _scope = LayoutHeapScope::new();
        let c = MakeGarbageCollected(33u32);
        weak.Assign(c);
        let keeper_c = Persistent::from_ptr(c);
        assert_eq!(weak.Get(), keeper_c.Get());
        let slots = HEAP.with(|heap| heap.borrow().roots.len());
        let registered = HEAP.with(|heap| heap.borrow().roots.used);
        for _ in 0..100_000 {
            drop(keeper_c.clone());
        }
        HEAP.with(|heap| {
            let heap = heap.borrow();
            assert!(heap.roots.len() <= slots + 1);
            assert_eq!(heap.roots.used, registered);
            assert!(heap.roots.iter().all(|root| root.upgrade().is_some()));
        });
    }
    #[test]
    fn incremental_sweep_preserves_new_allocations_and_next_collection_root_changes() {
        std::thread::spawn(|| {
            let traces = Rc::new(Cell::new(0));
            let drops = Rc::new(Cell::new(0));
            let make = || Counted {
                traces: traces.clone(),
                drops: drops.clone(),
            };
            let mut keeper;
            let weak;
            {
                let mut scope = LayoutHeapScope::new();
                scope.DeferCollection();
                keeper = Persistent::from_ptr(MakeGarbageCollected(make()));
                weak = WeakPersistent::from_ptr(keeper.Get());
                for _ in 0..32 {
                    MakeGarbageCollected(make());
                }
            }
            RequestLayoutHeapCollection();
            // Mark atomically, then yield before any finalizer. Mutator work
            // is allowed here; it must not be swept using this cycle's marks.
            CollectLayoutHeapIncrementally(std::time::Duration::ZERO);
            assert!(IsLayoutHeapCollectionRequested());
            assert!(!IsLayoutHeapSweepingOnOwningThread());
            assert_eq!(drops.get(), 0);
            let next;
            {
                let mut scope = LayoutHeapScope::new();
                scope.DeferCollection();
                keeper.Clear();
                next = Persistent::from_ptr(MakeGarbageCollected(make()));
            }
            CollectLayoutHeapIncrementally(std::time::Duration::from_secs(1));
            assert!(!IsLayoutHeapCollectionRequested());
            assert_eq!(drops.get(), 32);
            assert!(!weak.Get().is_null());
            assert!(!next.Get().is_null());
            CollectLayoutHeapForTesting();
            assert!(weak.Get().is_null());
            assert_eq!(drops.get(), 33);
            assert_eq!(LayoutHeapAllocationCountForTesting(), 1);
            drop(next);
            CollectLayoutHeapForTesting();
            assert_eq!(drops.get(), 34);
        })
        .join()
        .unwrap();
    }
    #[test]
    fn detach_collects_retired_roots_and_preserves_other_pages() {
        struct Lease(Persistent<Counted>);
        impl Traceable for Lease {
            fn Trace(&self, _: &mut Visitor<'_>) {
                // The Persistent itself roots the leased object.
                assert!(!self.0.Get().is_null());
            }
        }
        std::thread::spawn(|| {
            let traces = Rc::new(Cell::new(0));
            let drops = Rc::new(Cell::new(0));
            let make = || Persistent::from_ptr(MakeGarbageCollected(Counted {
                traces: traces.clone(),
                drops: drops.clone(),
            }));
            let (retired, sibling) = {
                let _scope = LayoutHeapScope::new();
                (Persistent::from_ptr(MakeGarbageCollected(Lease(make()))), make())
            };
            drop(retired);
            assert!(!IsLayoutHeapCollectionRequested());
            CollectLayoutHeapAfterDetach();
            assert_eq!(drops.get(), 1);
            assert_eq!(LayoutHeapAllocationCountForTesting(), 1);
            drop(sibling);
            CollectLayoutHeapAfterDetach();
            assert_eq!(drops.get(), 2);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn unchanged_reuse_skips_tracing_but_allocation_and_root_retirement_collect() {
        std::thread::spawn(|| {
            let traces = Rc::new(Cell::new(0));
            let drops = Rc::new(Cell::new(0));
            let mut root;
            {
                let _scope = LayoutHeapScope::new();
                root = Persistent::from_ptr(MakeGarbageCollected(Counted {
                    traces: traces.clone(),
                    drops: drops.clone(),
                }));
            }
            assert_eq!(traces.get(), 1);
            for _ in 0..12 {
                let mut scope = LayoutHeapScope::new();
                scope.AllowUnchangedReuse();
            }
            assert_eq!(
                traces.get(),
                1,
                "cached entry must not trace resident objects again"
            );
            {
                let mut scope = LayoutHeapScope::new();
                scope.AllowUnchangedReuse();
                MakeGarbageCollected(Counted {
                    traces: traces.clone(),
                    drops: drops.clone(),
                });
            }
            assert_eq!(traces.get(), 2);
            assert_eq!(drops.get(), 1, "new unreachable allocations are reclaimed");
            let weak = WeakPersistent::from_ptr(root.Get());
            {
                let mut scope = LayoutHeapScope::new();
                scope.AllowUnchangedReuse();
                root.Clear();
            }
            assert_eq!(drops.get(), 2);
            assert!(weak.Get().is_null());
            assert_eq!(LayoutHeapAllocationCountForTesting(), 0);
        })
        .join()
        .unwrap();
    }
}

#[cfg(test)]
mod worklist_dispatch_lifecycle_tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn failed_initializer_and_trace_reentry_cannot_cancel_pending_payloads() {
        struct Attempts;
        impl Traceable for Attempts {
            fn Trace(&self, _: &mut Visitor<'_>) {
                // collect_marks owns the heap RefMut through every callback.
                assert!(catch_unwind(|| {
                    let _scope = LayoutHeapScope::new();
                })
                .is_err());
                assert!(catch_unwind(|| {
                    MakeGarbageCollected(17u64);
                })
                .is_err());
                assert!(catch_unwind(CollectLayoutHeapForTesting).is_err());
                assert!(
                    catch_unwind(|| FreeLayoutBacking(self as *const Self as *mut Self)).is_err()
                );
                assert!(
                    catch_unwind(|| Persistent::from_ptr(self as *const Self as *mut Self))
                        .is_err()
                );
            }
        }
        std::thread::spawn(|| {
            let root;
            {
                let _scope = LayoutHeapScope::new();
                let before = LayoutHeapAllocationCountForTesting();
                let failed = catch_unwind(|| {
                    // SAFETY: Initialization always panics before writing a T;
                    // the allocator's cancellation path owns all cleanup and no
                    // payload address or descriptor escapes this call.
                    unsafe {
                        MakeGarbageCollectedWithAdditionalBytes::<u64>(8, |_| {
                            panic!("cancel initialization")
                        })
                    };
                });
                assert!(failed.is_err());
                assert_eq!(LayoutHeapAllocationCountForTesting(), before);
                root = Persistent::from_ptr(MakeGarbageCollected(Attempts));
            }
            assert!(!root.Get().is_null());
            assert_eq!(LayoutHeapAllocationCountForTesting(), 1);
            // Repeat a complete collection to verify caught reentry attempts
            // did not poison metadata, heap state or copied dispatch entries.
            {
                let _scope = LayoutHeapScope::new();
            }
            drop(root);
            {
                let _scope = LayoutHeapScope::new();
            }
            assert_eq!(LayoutHeapAllocationCountForTesting(), 0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn uncaught_trace_panic_retains_pending_payloads_and_existing_failure_state() {
        // This heap is intentionally isolated: the existing collector does not
        // recover its collecting flag after an uncaught Trace panic. Both these
        // types have no owned fields/resources, so thread teardown can deallocate
        // their payloads without introducing leaked source resources.
        struct Exploding {
            next: *const u8,
        }
        impl Traceable for Exploding {
            fn Trace(&self, visitor: &mut Visitor<'_>) {
                self.next.Trace(visitor);
                panic!("intentional trace failure after scheduling another object");
            }
        }
        std::thread::spawn(|| {
            let scope = LayoutHeapScope::new();
            let pending = MakeGarbageCollected(19u64);
            let root = Persistent::from_ptr(MakeGarbageCollected(Exploding {
                next: pending.cast(),
            }));
            assert!(catch_unwind(AssertUnwindSafe(|| drop(scope))).is_err());
            HEAP.with(|heap| {
                let heap = heap.borrow();
                assert!(heap.collecting);
                assert_eq!(heap.scopes, 0);
                assert_eq!(heap.object_count(), 2);
                assert_eq!(heap.worklist.len(), 1);
                assert!(heap.object(pending as usize).unwrap().strongly_marked);
                assert!(heap.object(pending as usize).unwrap().destroy.is_some());
            });
            assert!(!SWEEPING.get());
            assert!(!root.Get().is_null());
            // No retry/recovery is added; the thread's private heap dies here.
        })
        .join()
        .unwrap();
    }

    #[test]
    fn sweep_reentry_preserves_metadata_until_all_source_destructors_finish() {
        struct DestructorAttempts {
            peer: *mut u64,
            drops: Arc<AtomicUsize>,
        }
        impl Traceable for DestructorAttempts {
            fn Trace(&self, _: &mut Visitor<'_>) {}
        }
        impl Drop for DestructorAttempts {
            fn drop(&mut self) {
                assert!(IsLayoutHeapSweepingOnOwningThread());
                let before = LayoutHeapAllocationCountForTesting();
                assert!(IsManagedLayoutAddress(self.peer));
                assert_eq!(LayoutObjectSize(self.peer), std::mem::size_of::<u64>());
                FreeLayoutBacking(self.peer); // Existing sweeping no-op.
                assert_eq!(LayoutHeapAllocationCountForTesting(), before);
                assert!(catch_unwind(|| {
                    MakeGarbageCollected(23u64);
                })
                .is_err());
                assert!(catch_unwind(|| {
                    let _scope = LayoutHeapScope::new();
                })
                .is_err());
                assert!(catch_unwind(CollectLayoutHeapForTesting).is_err());
                self.drops.fetch_add(1, Ordering::SeqCst);
            }
        }
        std::thread::spawn(|| {
            let drops = Arc::new(AtomicUsize::new(0));
            {
                let _scope = LayoutHeapScope::new();
                let peer = MakeGarbageCollected(29u64);
                MakeGarbageCollected(DestructorAttempts {
                    peer,
                    drops: drops.clone(),
                });
            }
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert_eq!(LayoutHeapAllocationCountForTesting(), 0);
            assert!(!IsLayoutHeapSweepingOnOwningThread());
        })
        .join()
        .unwrap();
    }
    #[test]
    fn queued_trace_reads_current_fields_once_for_repeated_interior_edges() {
        use std::rc::Rc;
        struct Leaf {
            name: &'static str,
            traces: Rc<RefCell<Vec<&'static str>>>,
            drops: Rc<RefCell<Vec<&'static str>>>,
        }
        impl Traceable for Leaf {
            fn Trace(&self, _: &mut Visitor<'_>) {
                self.traces.borrow_mut().push(self.name);
            }
        }
        impl Drop for Leaf {
            fn drop(&mut self) {
                self.drops.borrow_mut().push(self.name);
            }
        }
        struct Target {
            edge: Cell<*mut Leaf>,
            traces: Rc<RefCell<Vec<&'static str>>>,
        }
        impl Traceable for Target {
            fn Trace(&self, visitor: &mut Visitor<'_>) {
                self.traces.borrow_mut().push("target");
                self.edge.get().Trace(visitor);
            }
        }
        struct Enqueuer {
            target: *mut Target,
            replacement: *mut Leaf,
            traces: Rc<RefCell<Vec<&'static str>>>,
        }
        impl Traceable for Enqueuer {
            fn Trace(&self, visitor: &mut Visitor<'_>) {
                self.traces.borrow_mut().push("enqueue");
                self.target.Trace(visitor);
                // All pointers refer to the same allocation; its callback must
                // receive the allocation base once, after this callback returns.
                unsafe { self.target.cast::<u8>().add(1) }.Trace(visitor);
                self.target.Trace(visitor);
                // Trace descriptors may be copied, but traced edges must be read
                // from the actual payload when its queued callback runs.
                unsafe { &*self.target }.edge.set(self.replacement);
            }
        }
        std::thread::spawn(|| {
            let traces = Rc::new(RefCell::new(Vec::new()));
            let drops = Rc::new(RefCell::new(Vec::new()));
            let root;
            {
                let _scope = LayoutHeapScope::new();
                let leaf = |name| {
                    MakeGarbageCollected(Leaf {
                        name,
                        traces: traces.clone(),
                        drops: drops.clone(),
                    })
                };
                let old = leaf("old");
                let replacement = leaf("replacement");
                let target = MakeGarbageCollected(Target {
                    edge: Cell::new(old),
                    traces: traces.clone(),
                });
                root = Persistent::from_ptr(MakeGarbageCollected(Enqueuer {
                    target,
                    replacement,
                    traces: traces.clone(),
                }));
            }
            assert_eq!(&*traces.borrow(), &["enqueue", "target", "replacement"]);
            assert_eq!(&*drops.borrow(), &["old"]);
            assert_eq!(LayoutHeapAllocationCountForTesting(), 3);
            drop(root);
            {
                let _scope = LayoutHeapScope::new();
            }
            assert_eq!(&*drops.borrow(), &["old", "replacement"]);
            assert_eq!(LayoutHeapAllocationCountForTesting(), 0);
        })
        .join()
        .unwrap();
    }
}

/// Requested allocation storage, including uncollected garbage. Excludes
/// separately owned Vec/String payloads and allocator metadata/resident pages.
/// Root counts classify registered cells, not unique managed objects. Container
/// bytes are requested capacities, excluding Arc cells and allocation-map nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutHeapMemoryDiagnostics {
    pub allocated_requested_bytes: usize,
    pub allocated_since_collection_bytes: usize,
    pub allocations: usize,
    pub root_registry_slots: usize,
    pub root_registry_capacity_bytes: usize,
    pub roots_expired: usize,
    pub roots_strong_nonnull: usize,
    pub roots_weak_nonnull: usize,
    pub roots_cleared: usize,
    pub worklist_capacity_bytes: usize,
    pub weak_slots_capacity_bytes: usize,
    pub weak_roots_capacity_bytes: usize,
    pub weak_backings_capacity_bytes: usize,
    pub ephemerons_capacity_bytes: usize,
    pub collection_requested: bool,
    pub active_scopes: usize,
    pub collections_completed: u64,
    pub last_before_bytes: usize,
    pub last_after_bytes: usize,
    pub last_reclaimed_objects: usize,
}
/// Read-only, opt-in O(registered roots) snapshot. Temporary Arc upgrades do not
/// register, clear or retain roots, mark targets, request GC or prune capacity.
pub fn LayoutHeapMemoryDiagnostics() -> LayoutHeapMemoryDiagnostics {
    HEAP.with(|heap| {
        let h = heap.borrow();
        let mut result = LayoutHeapMemoryDiagnostics {
            allocated_requested_bytes: h.heap_bytes,
            allocated_since_collection_bytes: h.allocated_bytes_since_collection,
            allocations: h.object_count(),
            root_registry_slots: h.roots.len(),
            root_registry_capacity_bytes: h.roots.capacity()
                * std::mem::size_of::<PersistentNode>(),
            worklist_capacity_bytes: h.worklist.capacity() * std::mem::size_of::<TraceWorkItem>(),
            weak_slots_capacity_bytes: h.weak_slots.capacity() * std::mem::size_of::<WeakSlot>(),
            weak_roots_capacity_bytes: h.weak_roots.capacity()
                * std::mem::size_of::<Arc<RootCell>>(),
            weak_backings_capacity_bytes: h.weak_backings.capacity()
                * std::mem::size_of::<WeakBacking>(),
            ephemerons_capacity_bytes: h.ephemerons.capacity() * std::mem::size_of::<Ephemeron>(),
            collection_requested: h.collection_requested || h.sweep.is_some(),
            active_scopes: h.scopes,
            collections_completed: h.collections_completed,
            last_before_bytes: h.last_before_bytes,
            last_after_bytes: h.last_after_bytes,
            last_reclaimed_objects: h.last_reclaimed_objects,
            ..Default::default()
        };
        for slot in h.roots.iter() {
            match slot.upgrade() {
                None => result.roots_expired += 1,
                Some(root) if root.get().is_null() => result.roots_cleared += 1,
                Some(root) if root.weak => result.roots_weak_nonnull += 1,
                Some(_) => result.roots_strong_nonnull += 1,
            }
        }
        result
    })
}

#[cfg(test)]
mod memory_diagnostic_tests {
    use super::*;
    #[test]
    fn registry_snapshot_classifies_cells_without_mutating_heap_or_roots() {
        std::thread::spawn(|| {
            let mut scope = LayoutHeapScope::new();
            scope.DeferCollection();
            let object = MakeGarbageCollected(17u32);
            let root = Persistent::from_ptr(object);
            let weak = WeakPersistent::from_ptr(object);
            let mut cleared = root.clone();
            cleared.Clear();
            drop(root.clone());
            drop(scope);
            let before = LayoutHeapMemoryDiagnostics();
            assert_eq!(
                (
                    before.roots_strong_nonnull,
                    before.roots_weak_nonnull,
                    before.roots_cleared,
                    before.roots_expired
                ),
                (1, 1, 0, 0)
            );
            assert!(
                before.root_registry_capacity_bytes
                    >= 4 * std::mem::size_of::<Weak<RootCell>>()
            );
            for _ in 0..4 {
                assert_eq!(before, LayoutHeapMemoryDiagnostics());
            }
            assert_eq!(unsafe { *root.Get() }, 17);
            assert_eq!(weak.Get(), root.Get());
            drop((root, weak, cleared));
            RequestLayoutHeapCollection();
            assert!(CollectLayoutHeapIfRequested());
            assert_eq!(LayoutHeapMemoryDiagnostics().allocations, 0);
        })
        .join()
        .unwrap();
    }
}
