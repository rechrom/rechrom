//! QuickJS's public JS_NewRuntime2 allocator boundary (quickjs.c:2067-2124,
//! 2137-2219). Charge arena and large-block requests to the owning agent.
//! Keep the default Rust adapter's alignment, layout prefix, malloc limit
//! and GC accounting. QuickJS still manages small objects within its arenas.
use memory_allocator::MemoryAllocator;
use quickjs::quickjs_header::{JSMallocFunctions, JSMallocState};
use std::{
    alloc::{Allocator, Layout},
    ffi::c_void,
    ptr::{self, NonNull},
};

pub(in crate::quickjs_javascript_runtime) static FUNCTIONS: JSMallocFunctions = JSMallocFunctions {
    js_malloc: Some(allocate),
    js_free: Some(free),
    js_realloc: Some(resize),
    js_malloc_usable_size: Some(usable_size),
};

const PREFIX: usize = 16;
const OVERHEAD: usize = if cfg!(target_vendor = "apple") { 0 } else { 8 };

// Every pointer returned to QuickJS follows a 16-byte prefix holding
// the original requested payload size. Never infer it from allocator slack.
unsafe fn usable_size(p: *const c_void) -> usize {
    if p.is_null() {
        return 0;
    }
    p.cast::<u8>().sub(PREFIX).cast::<usize>().read()
}

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_add(PREFIX)?, PREFIX).ok()
}

unsafe fn allocate(state: *mut JSMallocState, size: usize) -> *mut c_void {
    resize(state, ptr::null_mut(), size)
}

unsafe fn free(state: *mut JSMallocState, ptr: *mut c_void) {
    resize(state, ptr, 0);
}

// SAFETY: AgentOwner or the compile request retains the allocator until JS_FreeRuntime returns.
// The callbacks own only blocks returned by this same function table.
unsafe fn resize(state: *mut JSMallocState, p: *mut c_void, size: usize) -> *mut c_void {
    let state = &mut *state;
    let allocator = &*state.opaque.cast::<MemoryAllocator>();
    let old = usable_size(p);
    let previous = NonNull::new(p.cast::<u8>()).map(|p| (p.sub(PREFIX), layout(old).unwrap()));
    if size == 0 {
        if let Some((base, layout)) = previous {
            allocator.deallocate(base, layout);
            state.malloc_count -= 1;
            state.malloc_size -= old + OVERHEAD;
        }
        return ptr::null_mut();
    }
    let Some(new) = layout(size) else {
        return ptr::null_mut();
    };
    let Some(usage) = (state.malloc_size - old).checked_add(size) else {
        return ptr::null_mut();
    };
    if usage > state.malloc_limit {
        return ptr::null_mut();
    }
    let block = match previous {
        None => allocator.allocate(new),
        Some((base, layout)) if size < old => allocator.shrink(base, layout, new),
        Some((base, layout)) => allocator.grow(base, layout, new),
    };
    let Ok(block) = block else {
        return ptr::null_mut();
    };
    if previous.is_none() {
        state.malloc_count += 1;
        state.malloc_size = usage + OVERHEAD;
    } else {
        state.malloc_size = usage;
    }
    let base = block.cast::<u8>().as_ptr();
    base.cast::<usize>().write(size);
    base.add(PREFIX).cast()
}
