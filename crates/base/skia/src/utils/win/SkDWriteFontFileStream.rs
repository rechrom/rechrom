//! Translation of src/utils/win/SkDWriteFontFileStream.h and
//! SkDWriteFontFileStream.cpp (Skia cacf77bdba7b):
//! SkDWriteFontFileStreamWrapper, the IDWriteFontFileStream DirectWrite reads
//! a stream-backed (web or embedded) font through.
//!
//! The wrapped SkStreamAsset is the SkMemoryStream SkFontMgr::makeFromData
//! builds over the font's SkData (src/core/SkFontMgr.cpp makeFromData ->
//! onMakeFromStreamIndex). Its getMemoryBase() is that data, so every
//! ReadFileFragment takes the source's memory-base branch (cpp:195-199); the
//! wrapper therefore holds the SkData itself. The seek/read branch for
//! non-memory streams has no caller in this embedding.
#![cfg(windows)]

use super::SkDWrite::IDWriteFontFileStream;
use super::SkTScopedComPtr::{
    ComInterface, SkTScopedComPtr, E_FAIL, E_NOINTERFACE, E_NOTIMPL, GUID, HRESULT, IID_IUnknown,
    S_OK,
};
use crate::src::core::SkData::SkData;
use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[repr(C)]
struct Vtbl {
    QueryInterface: unsafe extern "system" fn(
        *mut SkDWriteFontFileStreamWrapper,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut SkDWriteFontFileStreamWrapper) -> u32,
    Release: unsafe extern "system" fn(*mut SkDWriteFontFileStreamWrapper) -> u32,
    ReadFileFragment: unsafe extern "system" fn(
        *mut SkDWriteFontFileStreamWrapper,
        *mut *const c_void,
        u64,
        u64,
        *mut *mut c_void,
    ) -> HRESULT,
    ReleaseFileFragment: unsafe extern "system" fn(*mut SkDWriteFontFileStreamWrapper, *mut c_void),
    GetFileSize: unsafe extern "system" fn(*mut SkDWriteFontFileStreamWrapper, *mut u64) -> HRESULT,
    GetLastWriteTime:
        unsafe extern "system" fn(*mut SkDWriteFontFileStreamWrapper, *mut u64) -> HRESULT,
}

static VTBL: Vtbl = Vtbl {
    QueryInterface: SkDWriteFontFileStreamWrapper::QueryInterface,
    AddRef: SkDWriteFontFileStreamWrapper::AddRef,
    Release: SkDWriteFontFileStreamWrapper::Release,
    ReadFileFragment: SkDWriteFontFileStreamWrapper::ReadFileFragment,
    ReleaseFileFragment: SkDWriteFontFileStreamWrapper::ReleaseFileFragment,
    GetFileSize: SkDWriteFontFileStreamWrapper::GetFileSize,
    GetLastWriteTime: SkDWriteFontFileStreamWrapper::GetLastWriteTime,
};

// Source: src/utils/win/SkDWriteFontFileStream.h:52-81
#[repr(C)]
pub struct SkDWriteFontFileStreamWrapper {
    vtbl: *const Vtbl,
    fRefCount: AtomicU32,
    fStream: Arc<SkData>,
}

impl SkDWriteFontFileStreamWrapper {
    // Source: SkDWriteFontFileStream.cpp:139-151 Create.
    pub fn Create(stream: Arc<SkData>) -> SkTScopedComPtr<IDWriteFontFileStream> {
        let wrapper = Box::new(Self {
            vtbl: &VTBL,
            fRefCount: AtomicU32::new(1),
            fStream: stream,
        });
        unsafe { SkTScopedComPtr::from_raw(Box::into_raw(wrapper).cast()) }
    }

    // Source: SkDWriteFontFileStream.cpp:153-162
    unsafe extern "system" fn QueryInterface(
        this: *mut Self,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> HRESULT {
        unsafe {
            if *iid == IID_IUnknown || *iid == IDWriteFontFileStream::IID {
                *object = this.cast();
                Self::AddRef(this);
                S_OK
            } else {
                *object = core::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    // Source: SkDWriteFontFileStream.cpp:164-174
    unsafe extern "system" fn AddRef(this: *mut Self) -> u32 {
        unsafe { (*this).fRefCount.fetch_add(1, Ordering::AcqRel) + 1 }
    }
    unsafe extern "system" fn Release(this: *mut Self) -> u32 {
        unsafe {
            let count = (*this).fRefCount.fetch_sub(1, Ordering::AcqRel) - 1;
            if count == 0 {
                drop(Box::from_raw(this));
            }
            count
        }
    }
    // Source: SkDWriteFontFileStream.cpp:176-219
    unsafe extern "system" fn ReadFileFragment(
        this: *mut Self,
        fragment_start: *mut *const c_void,
        file_offset: u64,
        fragment_size: u64,
        fragment_context: *mut *mut c_void,
    ) -> HRESULT {
        unsafe {
            // The loader is responsible for doing a bounds check.
            let mut file_size = 0u64;
            Self::GetFileSize(this, &mut file_size);
            if file_offset > file_size || fragment_size > file_size - file_offset {
                *fragment_start = core::ptr::null();
                *fragment_context = core::ptr::null_mut();
                return E_FAIL;
            }
            if usize::try_from(file_offset + fragment_size).is_err() {
                return E_FAIL;
            }
            let data = (*this).fStream.data();
            *fragment_start = data.add(file_offset as usize).cast();
            *fragment_context = core::ptr::null_mut();
            S_OK
        }
    }
    // Source: SkDWriteFontFileStream.cpp:221-223. Memory-base fragments carry
    // no context to free.
    unsafe extern "system" fn ReleaseFileFragment(_this: *mut Self, _context: *mut c_void) {}
    // Source: SkDWriteFontFileStream.cpp:225-228
    unsafe extern "system" fn GetFileSize(this: *mut Self, file_size: *mut u64) -> HRESULT {
        unsafe {
            *file_size = (*this).fStream.size() as u64;
        }
        S_OK
    }
    // Source: SkDWriteFontFileStream.cpp:230-234
    unsafe extern "system" fn GetLastWriteTime(_this: *mut Self, last_write_time: *mut u64) -> HRESULT {
        // The concept of last write time does not apply to this loader.
        unsafe {
            *last_write_time = 0;
        }
        E_NOTIMPL
    }
}
