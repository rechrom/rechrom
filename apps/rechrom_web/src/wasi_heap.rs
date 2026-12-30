//! One counter per shared WASI memory. Query libc while the block is live.
//! No address registry, per-allocation header, callbacks or Rust allocation.
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

static USABLE: AtomicIsize = AtomicIsize::new(0);

pub fn usable_bytes() -> isize {
    USABLE.load(Relaxed)
}

extern "C" {
    fn malloc_usable_size(p: *mut u8) -> usize;
    fn __real_malloc(n: usize) -> *mut u8;
    fn __real_calloc(count: usize, size: usize) -> *mut u8;
    fn __real_aligned_alloc(align: usize, n: usize) -> *mut u8;
    fn __real_posix_memalign(out: *mut *mut u8, align: usize, n: usize) -> i32;
    fn __real_realloc(p: *mut u8, size: usize) -> *mut u8;
    fn __real_free(p: *mut u8);
}

// SAFETY: The wrappers preserve the original libc signatures. A size query
// occurs only on a non-null pointer before release or after allocation.
// WASI's usable sizes include alignment and size-class rounding.
#[inline]
unsafe fn size(p: *mut u8) -> isize {
    if p.is_null() {
        0
    } else {
        unsafe { malloc_usable_size(p) as isize }
    }
}

#[inline]
unsafe fn allocated(p: *mut u8) -> *mut u8 {
    if !p.is_null() {
        USABLE.fetch_add(unsafe { size(p) }, Relaxed);
    }
    p
}

#[no_mangle]
unsafe extern "C" fn __wrap_malloc(n: usize) -> *mut u8 {
    unsafe { allocated(__real_malloc(n)) }
}

#[no_mangle]
unsafe extern "C" fn __wrap_calloc(count: usize, n: usize) -> *mut u8 {
    unsafe { allocated(__real_calloc(count, n)) }
}

#[no_mangle]
unsafe extern "C" fn __wrap_aligned_alloc(align: usize, n: usize) -> *mut u8 {
    unsafe { allocated(__real_aligned_alloc(align, n)) }
}

#[no_mangle]
unsafe extern "C" fn __wrap_posix_memalign(out: *mut *mut u8, align: usize, n: usize) -> i32 {
    let status = unsafe { __real_posix_memalign(out, align, n) };
    if status == 0 {
        unsafe { allocated(out.read()) };
    }
    status
}

#[no_mangle]
unsafe extern "C" fn __wrap_free(p: *mut u8) {
    if !p.is_null() {
        USABLE.fetch_sub(unsafe { size(p) }, Relaxed);
    }
    unsafe { __real_free(p) }
}

#[no_mangle]
unsafe extern "C" fn __wrap_realloc(p: *mut u8, n: usize) -> *mut u8 {
    let old = unsafe { size(p) };
    let next = unsafe { __real_realloc(p, n) };
    // A failed nonzero request leaves the original block alive.
    if !next.is_null() || n == 0 {
        USABLE.fetch_add(unsafe { size(next) } - old, Relaxed);
    }
    next
}
