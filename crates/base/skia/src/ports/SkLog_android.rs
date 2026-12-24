#![cfg(target_os = "android")]
//! Skia cacf77bdba7b, src/ports/SkLog_android.cpp:17-55.
//! This embedding is an Android application, outside Android's RenderEngine.
use crate::include::private::SkLogPriority::SkLogPriority;
use core::{
    ffi::{c_char, c_int, c_void, VaList},
    mem::ManuallyDrop,
    sync::atomic::{AtomicBool, Ordering},
};

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_vprint(
        priority: c_int,
        tag: *const c_char,
        format: *const u8,
        args: ManuallyDrop<VaList<'_>>,
    ) -> c_int;
}
unsafe extern "C" {
    static stdout: *mut c_void;
    fn vprintf(format: *const u8, args: ManuallyDrop<VaList<'_>>) -> c_int;
    fn fflush(stream: *mut c_void) -> c_int;
}

// Source: src/ports/SkLog_android.cpp:23-25.
pub static gSkDebugToStdOut: AtomicBool = AtomicBool::new(false);

/// # Safety
/// The format and promoted arguments must be valid for both synchronous
/// formatting calls. Each VaList owns its va_end, the C callees only borrow.
pub unsafe extern "C" fn SkLogVAList(priority: SkLogPriority, format: *const u8, args: VaList<'_>) {
    if gSkDebugToStdOut.load(Ordering::Relaxed) {
        let copy = args.clone();
        unsafe { vprintf(format, ManuallyDrop::new(core::ptr::read(&copy))) };
        drop(copy);
        unsafe { fflush(stdout) };
    }
    // android/log.h, android_LogPriority.
    let priority = match priority {
        SkLogPriority::kError => 6,   // ANDROID_LOG_ERROR
        SkLogPriority::kWarning => 5, // ANDROID_LOG_WARN
        SkLogPriority::kInfo => 4,    // ANDROID_LOG_INFO
        SkLogPriority::kDebug => 3,   // ANDROID_LOG_DEBUG
    };
    unsafe {
        let forwarded = ManuallyDrop::new(core::ptr::read(&args));
        __android_log_vprint(priority, c"skia".as_ptr(), format, forwarded);
    }
    drop(args);
}
