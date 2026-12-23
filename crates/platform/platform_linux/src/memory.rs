//! Optional host allocator accounting. No allocator policy changes or purge.
//! Kept in the embedding: engines expose owner bytes, never libc internals.

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc {
    use std::ffi::{c_char, c_void};
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct Mallinfo2 {
        pub arena: usize,
        pub ordblks: usize,
        pub smblks: usize,
        pub hblks: usize,
        pub hblkhd: usize,
        pub usmblks: usize,
        pub fsmblks: usize,
        pub uordblks: usize,
        pub fordblks: usize,
        pub keepcost: usize,
    }
    type Query = unsafe extern "C" fn() -> Mallinfo2;
    #[repr(C)]
    struct DlInfo {
        filename: *const c_char,
        base: *mut c_void,
        symbol_name: *const c_char,
        symbol_address: *mut c_void,
    }
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dladdr(address: *const c_void, info: *mut DlInfo) -> i32;
    }
    pub fn malloc_library() -> Option<&'static str> {
        static LIBRARY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        LIBRARY
            .get_or_init(|| {
                // SAFETY: fixed public symbol and correctly sized C output. No
                // function is called through this address; dladdr only identifies it.
                unsafe {
                    let address = dlsym(std::ptr::null_mut(), c"malloc".as_ptr());
                    if address.is_null() {
                        return None;
                    }
                    let mut info = std::mem::MaybeUninit::<DlInfo>::uninit();
                    if dladdr(address, info.as_mut_ptr()) == 0 {
                        return None;
                    }
                    let info = info.assume_init();
                    if info.filename.is_null() {
                        return None;
                    }
                    Some(
                        std::ffi::CStr::from_ptr(info.filename)
                            .to_string_lossy()
                            .into_owned(),
                    )
                }
            })
            .as_deref()
    }
    pub fn snapshot() -> Option<Mallinfo2> {
        // Resolve optionally to avoid raising the supported glibc minimum to
        // 2.33 for a default-off diagnostic. GNU RTLD_DEFAULT is the null handle.
        static QUERY: std::sync::OnceLock<Option<Query>> = std::sync::OnceLock::new();
        let query = QUERY.get_or_init(|| {
            // SAFETY: fixed NUL-terminated public libc symbol, current process.
            let symbol = unsafe { dlsym(std::ptr::null_mut(), c"mallinfo2".as_ptr()) };
            if symbol.is_null() {
                None
            } else {
                // SAFETY: glibc malloc.h defines this exact C ABI and ten
                // size_t fields. The process-loaded libc remains resident.
                Some(unsafe { std::mem::transmute::<*mut c_void, Query>(symbol) })
            }
        });
        // SAFETY: allocator observation is thread-safe and takes no arguments.
        query.map(|query| unsafe { query() })
    }
}

/// Coarse glibc arena in-use/free and mmap allocations. Reserved bytes are not
/// resident bytes; tcache/metadata and non-malloc mappings limit comparison to RSS.
/// Interposed allocators can make this incomplete. Call only inside the existing
/// opt-in observation gate; no additional wake, collection or trim is requested.
pub fn report_allocator(time_ns: u128, phase: &str) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    eprintln!(
        "allocator-memory time_ns={} phase={} malloc_library={:?} glibc={:?}",
        time_ns,
        phase,
        glibc::malloc_library(),
        glibc::snapshot()
    );
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = (time_ns, phase);
}

/// Optional process counters used only by the diagnostic snapshot.
pub fn resident_memory_lines() -> Vec<String> {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("VmHWM:") || line.starts_with("VmRSS:"))
        .map(str::to_owned)
        .collect()
}
