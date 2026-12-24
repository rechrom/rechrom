//! Shared stdio operations for POSIX and Windows.
//! Calls retain native FILE-position and error semantics; no Rust File owner is substituted.
use crate::src::core::SkOSFile::{kRead_SkFILE_Flag, kWrite_SkFILE_Flag, SkFILE_Flags, FILE};
use std::ffi::{c_char, c_void};
#[cfg(sk_debug)]
use std::ffi::c_int;

// System ABI spelling only, not another logging implementation.
#[cfg(target_vendor = "apple")]
unsafe extern "C" {
    static mut __stderrp: *mut FILE;
}
#[cfg(all(not(target_vendor = "apple"), not(windows)))]
unsafe extern "C" {
    static mut stderr: *mut FILE;
}
#[cfg(windows)]
unsafe extern "C" {
    fn __acrt_iob_func(index: u32) -> *mut FILE;
    fn _wfopen(path: *const u16, mode: *const u16) -> *mut FILE;
    fn _mkdir(path: *const c_char) -> i32;
}
unsafe fn stderr_stream() -> *mut FILE {
    #[cfg(target_vendor = "apple")]
    {
        __stderrp
    }
    #[cfg(windows)]
    {
        __acrt_iob_func(2)
    }
    #[cfg(all(not(target_vendor = "apple"), not(windows)))]
    {
        stderr
    }
}

// Source: src/ports/SkOSFile_stdio.cpp:64-97
/// `path` must be a live NUL-terminated native path.
pub unsafe fn sk_fopen(path: *const c_char, flags: SkFILE_Flags) -> *mut FILE {
    let mut perm = [0 as c_char; 4];
    let mut p = 0;
    if flags & kRead_SkFILE_Flag != 0 {
        perm[p] = b'r' as c_char;
        p += 1;
    }
    if flags & kWrite_SkFILE_Flag != 0 {
        perm[p] = b'w' as c_char;
        p += 1;
    }
    perm[p] = b'b' as c_char;
    #[cfg(windows)]
    let file = fopen_win(path, &perm);
    #[cfg(not(windows))]
    let file = libc::fopen(path, perm.as_ptr());
    // Source: src/ports/SkOSFile_stdio.cpp:82-90
    #[cfg(SK_BUILD_FOR_IOS)]
    if file.is_null() && flags == kRead_SkFILE_Flag {
        let mut bundle_path = crate::src::core::SkString::SkString::new();
        if crate::src::ports::SkOSFile_ios::ios_get_path_in_bundle(path, Some(&mut bundle_path)) {
            return libc::fopen(bundle_path.c_str().cast(), perm.as_ptr());
        }
    }
    if file.is_null() && flags & kWrite_SkFILE_Flag != 0 {
        #[cfg(sk_debug)]
        {
            unsafe extern "C" {
                #[cfg(target_vendor = "apple")]
                fn __error() -> *mut c_int;
                #[cfg(not(any(target_vendor = "apple", windows)))]
                fn __errno_location() -> *mut c_int;
                #[cfg(windows)]
                fn _errno() -> *mut c_int;
                fn strerror(error: c_int) -> *mut c_char;
            }
            #[cfg(target_vendor = "apple")]
            let error = *__error();
            #[cfg(not(any(target_vendor = "apple", windows)))]
            let error = *__errno_location();
            #[cfg(windows)]
            let error = *_errno();
            crate::SkDebugf!(@source b"src/ports/SkOSFile_stdio.cpp\0".as_ptr(),93;
                b"sk_fopen: fopen(\"%s\", \"%s\") returned nullptr (errno:%d): %s\n\0".as_ptr(),
                path,perm.as_ptr(),error,strerror(error),
            );
        }
    }
    file
}

// Source: src/ports/SkOSFile_stdio.cpp:27-34
#[cfg(windows)]
unsafe fn is_ascii(mut s: *const c_char) -> bool {
    loop {
        let v = *s;
        s = s.add(1);
        if v == 0 {
            return true;
        }
        if (v as u8 & 0x80) != 0 {
            return false;
        }
    }
}

// Source: src/ports/SkOSFile_stdio.cpp:36-61
#[cfg(windows)]
unsafe fn fopen_win(utf8path: *const c_char, perm: &[c_char; 4]) -> *mut FILE {
    use crate::src::core::SkUTF::{NextUTF8, ToUTF16};
    if is_ascii(utf8path) {
        return libc::fopen(utf8path, perm.as_ptr());
    }
    let start = utf8path.cast::<u8>();
    let end = start.add(libc::strlen(utf8path));
    let mut ptr = start;
    let mut n = 0;
    while ptr < end {
        let u = NextUTF8(&mut ptr, end);
        if u < 0 {
            return std::ptr::null_mut(); // malformed UTF-8
        }
        n += ToUTF16(u, std::ptr::null_mut());
    }
    let mut wchars = vec![0u16; n + 1];
    let mut out = wchars.as_mut_ptr();
    ptr = start;
    while ptr < end {
        out = out.add(ToUTF16(NextUTF8(&mut ptr, end), out));
    }
    crate::SkASSERT!(@source b"src/ports/SkOSFile_stdio.cpp\0".as_ptr(),57; @condition b"out == &wchars[n]\0".as_ptr(); out == wchars.as_mut_ptr().add(n));
    *out = 0; // final null
    let wperms = [perm[0] as u16, perm[1] as u16, perm[2] as u16, perm[3] as u16];
    _wfopen(wchars.as_ptr(), wperms.as_ptr())
}

// Source: src/ports/SkOSFile_stdio.cpp:99-115
/// Requires a live stream with exclusive access to its FILE position.
pub unsafe fn sk_fgetsize(f: *mut FILE) -> usize {
    crate::SkASSERT!(@source b"src/ports/SkOSFile_stdio.cpp\0".as_ptr(),100; @condition b"f\0".as_ptr(); !f.is_null());
    let curr = libc::ftell(f);
    if curr < 0 {
        return 0;
    }
    libc::fseek(f, 0, libc::SEEK_END);
    let mut size = libc::ftell(f);
    if size < 0 {
        size = 0;
    }
    libc::fseek(f, curr, libc::SEEK_SET);
    size as usize
}

// Source: src/ports/SkOSFile_stdio.cpp:117-120
pub unsafe fn sk_fwrite(buffer: *const c_void, byteCount: usize, f: *mut FILE) -> usize {
    crate::SkASSERT!(@source b"src/ports/SkOSFile_stdio.cpp\0".as_ptr(),118; @condition b"f\0".as_ptr(); !f.is_null());
    libc::fwrite(buffer, 1, byteCount, f)
}

// Source: src/ports/SkOSFile_stdio.cpp:122-125
pub unsafe fn sk_fflush(f: *mut FILE) {
    crate::SkASSERT!(@source b"src/ports/SkOSFile_stdio.cpp\0".as_ptr(),123; @condition b"f\0".as_ptr(); !f.is_null());
    libc::fflush(f);
}

// Source: src/ports/SkOSFile_stdio.cpp:127-133
pub unsafe fn sk_ftell(f: *mut FILE) -> usize {
    let curr = libc::ftell(f);
    if curr < 0 {
        return 0;
    }
    curr as usize
}

// Source: src/ports/SkOSFile_stdio.cpp:135-139
/// Consumes the native close obligation; null has the native no-op behavior.
pub unsafe fn sk_fclose(f: *mut FILE) {
    if !f.is_null() {
        libc::fclose(f);
    }
}

// Source: src/ports/SkOSFile_stdio.cpp:141-157
pub unsafe fn sk_isdir(path: *const c_char) -> bool {
    let mut status: libc::stat = std::mem::zeroed();
    if libc::stat(path, &mut status) == 0 {
        return status.st_mode as u32 & libc::S_IFDIR as u32 != 0;
    }
    false
}

// Source: src/ports/SkOSFile_stdio.cpp:159-180
pub unsafe fn sk_mkdir(path: *const c_char) -> bool {
    if sk_isdir(path) {
        return true;
    }
    // Native default argument is zero (existence only).
    if crate::src::core::SkOSFile::sk_exists(path, 0) {
        libc::fprintf(
            stderr_stream(),
            b"sk_mkdir: path '%s' already exists but is not a directory\n\0"
                .as_ptr()
                .cast(),
            path,
        );
        return false;
    }
    // Source: src/ports/SkOSFile_stdio.cpp:170-179
    #[cfg(windows)]
    let retval = _mkdir(path);
    #[cfg(not(windows))]
    let retval = {
        let retval = libc::mkdir(path, 0o777);
        if retval != 0 {
            libc::perror(b"mkdir() failed with error: \0".as_ptr().cast());
        }
        retval
    };
    retval == 0
}
