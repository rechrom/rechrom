use platform::memory::{MemoryInfo, MemoryPressure};
use std::{ffi::CStr, mem::MaybeUninit, ptr};

fn sysctl<const N: usize>(name: &CStr) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let mut len = N;
    // SAFETY: the output buffer holds len bytes. No value is written to the OS.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    (result == 0 && len == N).then_some(bytes)
}

#[allow(deprecated)] // libc exposes the Mach task API on Apple targets.
fn resident_bytes() -> Option<u64> {
    let mut info = MaybeUninit::<libc::mach_task_basic_info>::uninit();
    let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
    // SAFETY: this flavor writes mach_task_basic_info. The count is in
    // natural_t units. Require a complete reply before reading the struct.
    unsafe {
        let status = libc::task_info(
            libc::mach_task_self(),
            libc::MACH_TASK_BASIC_INFO,
            info.as_mut_ptr().cast(),
            &mut count,
        );
        (status == libc::KERN_SUCCESS && count == libc::MACH_TASK_BASIC_INFO_COUNT)
            .then(|| info.assume_init().resident_size)
    }
}

pub(crate) fn sample() -> MemoryInfo {
    // Darwin VM pressure levels match DISPATCH_MEMORYPRESSURE_*.
    let pressure = match sysctl(c"kern.memorystatus_vm_pressure_level").map(u32::from_ne_bytes) {
        Some(1) => Some(MemoryPressure::Normal),
        Some(2) => Some(MemoryPressure::Warning),
        Some(4) => Some(MemoryPressure::Critical),
        _ => None,
    };
    MemoryInfo {
        resident_bytes: resident_bytes(),
        physical_bytes: sysctl(c"hw.memsize").map(u64::from_ne_bytes),
        pressure,
        ..Default::default()
    }
}
