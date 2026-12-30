use platform::memory::{MemoryInfo, MemoryPressure};
use std::{ffi::c_void, mem::size_of};

// Windows SDK memoryapi.h and psapi.h. Keep SIZE_T pointer-sized on Win32.
#[repr(C)]
#[derive(Default)]
struct MemoryStatusEx {
    length: u32,
    load: u32,
    total_physical: u64,
    available_physical: u64,
    page_file_and_virtual: [u64; 5],
}

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    size: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quotas_and_page_file: [usize; 6],
}

type Handle = *mut c_void;
#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn K32GetProcessMemoryInfo(process: Handle, info: *mut ProcessMemoryCounters, size: u32)
        -> i32;
    fn CreateMemoryResourceNotification(kind: i32) -> Handle;
    fn QueryMemoryResourceNotification(handle: Handle, state: *mut i32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

fn pressure() -> Option<MemoryPressure> {
    // SAFETY: query the LowMemoryResourceNotification synchronously and
    // close the owned handle on both success and failure.
    unsafe {
        let handle = CreateMemoryResourceNotification(0);
        if handle.is_null() {
            return None;
        }
        let mut low = 0;
        let success = QueryMemoryResourceNotification(handle, &mut low);
        CloseHandle(handle);
        (success != 0).then_some(if low != 0 {
            MemoryPressure::Warning
        } else {
            MemoryPressure::Normal
        })
    }
}

pub(crate) fn sample() -> MemoryInfo {
    let mut status = MemoryStatusEx {
        length: size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    let mut process = ProcessMemoryCounters {
        size: size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    // SAFETY: both calls have sized writable output buffers. The current
    // process pseudo-handle is borrowed and does not need to be closed.
    let system_ok = unsafe { GlobalMemoryStatusEx(&mut status) != 0 };
    let process_ok =
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut process, process.size) != 0 };
    MemoryInfo {
        resident_bytes: process_ok.then_some(process.working_set as u64),
        physical_bytes: system_ok.then_some(status.total_physical),
        available_bytes: system_ok.then_some(status.available_physical),
        pressure: pressure(),
        ..Default::default()
    }
}
