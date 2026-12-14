//! Translation of src/utils/win/SkTScopedComPtr.h, SkObjBase.h and the
//! HRESULT helpers of SkHRESULT.h (Skia cacf77bdba7b).
//!
//! COM interfaces are declared directly against the Windows SDK ABI (the
//! vtable slot order of the dwrite*.h headers, Windows SDK 10.0.22621.0), as
//! the browser's DirectWrite font host does; no binding crate is involved.
//! An interface is an opaque `#[repr(C)]` object whose first word is its
//! vtable pointer; `SkTScopedComPtr<T>` owns one reference to it.
#![cfg(windows)]

use core::ffi::c_void;
use core::ptr::NonNull;

// Source: SkHRESULT.h uses the Windows HRESULT; winerror.h values.
pub type HRESULT = i32;
pub type BOOL = i32;
pub const S_OK: HRESULT = 0;
pub const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;
pub const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
pub const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;
pub const E_INVALIDARG: HRESULT = 0x8007_0057_u32 as i32;
pub const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;
pub const E_NOT_SUFFICIENT_BUFFER: HRESULT = 0x8007_007A_u32 as i32;

#[inline]
pub fn SUCCEEDED(hr: HRESULT) -> bool {
    hr >= 0
}
#[inline]
pub fn FAILED(hr: HRESULT) -> bool {
    hr < 0
}

// Source: src/utils/win/SkHRESULT.h:16-23 SkTraceHR, compiled in debug only
// (SK_TRACEHR is empty in release); the message is written to stderr.
pub fn SK_TRACEHR(hr: HRESULT, msg: &str) {
    if cfg!(debug_assertions) {
        eprintln!("FAILED 0x{:08x}: {}", hr as u32, msg);
    }
}

/// Windows GUID (guiddef.h).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl GUID {
    pub const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self {
            data1,
            data2,
            data3,
            data4,
        }
    }
}

pub const IID_IUnknown: GUID = GUID::new(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);

/// A COM interface: an opaque object whose first word is its vtable.
/// # Safety
/// Implementors are `#[repr(C)]` with the vtable pointer as their only field
/// and name the interface's real IID.
pub unsafe trait ComInterface {
    const IID: GUID;

    /// The function in vtable slot `index` (IUnknown occupies 0-2).
    #[inline]
    unsafe fn slot<F: Copy>(&self, index: usize) -> F {
        unsafe {
            let vtable = *(self as *const Self as *const *const *const c_void);
            core::mem::transmute_copy(&*vtable.add(index))
        }
    }
    #[inline]
    fn this(&self) -> *mut c_void {
        self as *const Self as *mut c_void
    }
    #[inline]
    unsafe fn AddRef(&self) -> u32 {
        unsafe {
            let add_ref: unsafe extern "system" fn(*mut c_void) -> u32 = self.slot(1);
            add_ref(self.this())
        }
    }
    #[inline]
    unsafe fn Release(&self) -> u32 {
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.slot(2);
            release(self.this())
        }
    }
    #[inline]
    unsafe fn QueryInterface<U: ComInterface>(&self, out: &mut SkTScopedComPtr<U>) -> HRESULT {
        unsafe {
            let query: unsafe extern "system" fn(
                *mut c_void,
                *const GUID,
                *mut *mut c_void,
            ) -> HRESULT = self.slot(0);
            out.reset();
            let mut raw = core::ptr::null_mut();
            let hr = query(self.this(), &U::IID, &mut raw);
            *out = SkTScopedComPtr::from_raw(raw.cast());
            hr
        }
    }
}

/// Declares an opaque COM interface type.
macro_rules! com_interface {
    ($(#[$meta:meta])* $name:ident, $iid:expr) => {
        $(#[$meta])*
        #[repr(C)]
        pub struct $name {
            _vtable: *const *const core::ffi::c_void,
        }
        unsafe impl $crate::src::utils::win::SkTScopedComPtr::ComInterface for $name {
            const IID: $crate::src::utils::win::SkTScopedComPtr::GUID = $iid;
        }
    };
}
pub(crate) use com_interface;

com_interface!(IUnknown, IID_IUnknown);

// Source: src/utils/win/SkTScopedComPtr.h:16-38 SkRefComPtr / SkSafeRefComPtr.
/// Adds a reference and returns an owner of it.
pub fn SkRefComPtr<T: ComInterface>(ptr: &T) -> SkTScopedComPtr<T> {
    unsafe {
        ptr.AddRef();
        SkTScopedComPtr::from_raw(ptr as *const T as *mut T)
    }
}

pub fn SkSafeRefComPtr<T: ComInterface>(ptr: Option<&T>) -> SkTScopedComPtr<T> {
    match ptr {
        Some(ptr) => SkRefComPtr(ptr),
        None => SkTScopedComPtr::default(),
    }
}

// Source: src/utils/win/SkTScopedComPtr.h:40-86 SkTScopedComPtr.
/// Owns one COM reference; released on drop.
pub struct SkTScopedComPtr<T: ComInterface> {
    fPtr: Option<NonNull<T>>,
}

// DirectWrite objects are free-threaded (the shared factory and the objects
// it creates are agile), and the Skia-implemented COM objects below use
// atomic reference counts, as the source's InterlockedIncrement does.
unsafe impl<T: ComInterface> Send for SkTScopedComPtr<T> {}
unsafe impl<T: ComInterface> Sync for SkTScopedComPtr<T> {}

impl<T: ComInterface> Default for SkTScopedComPtr<T> {
    fn default() -> Self {
        Self { fPtr: None }
    }
}

impl<T: ComInterface> SkTScopedComPtr<T> {
    /// Safety: a nonnull pointer transfers exactly one COM reference.
    pub unsafe fn from_raw(ptr: *mut T) -> Self {
        Self {
            fPtr: NonNull::new(ptr),
        }
    }
    pub fn get(&self) -> *mut T {
        self.fPtr.map_or(core::ptr::null_mut(), NonNull::as_ptr)
    }
    pub fn as_ref(&self) -> Option<&T> {
        self.fPtr.map(|ptr| unsafe { &*ptr.as_ptr() })
    }
    pub fn is_null(&self) -> bool {
        self.fPtr.is_none()
    }
    pub fn reset(&mut self) {
        if let Some(ptr) = self.fPtr.take() {
            unsafe {
                (*ptr.as_ptr()).Release();
            }
        }
    }
    /// Releases ownership without releasing the reference.
    pub fn release(&mut self) -> *mut T {
        self.fPtr.take().map_or(core::ptr::null_mut(), NonNull::as_ptr)
    }
    /// The `T**` out-parameter (`&ptr` in the source), after releasing any
    /// held reference.
    pub fn put(&mut self) -> *mut *mut T {
        self.reset();
        // Option<NonNull<T>> has the layout of a nullable *mut T.
        (&mut self.fPtr as *mut Option<NonNull<T>>).cast()
    }
    /// The `void**` out-parameter form.
    pub fn put_void(&mut self) -> *mut *mut c_void {
        self.put().cast()
    }
}

impl<T: ComInterface> Clone for SkTScopedComPtr<T> {
    fn clone(&self) -> Self {
        match self.as_ref() {
            Some(ptr) => SkRefComPtr(ptr),
            None => Self::default(),
        }
    }
}

impl<T: ComInterface> core::ops::Deref for SkTScopedComPtr<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // The source dereferences the raw pointer; a null owner is a caller bug.
        self.as_ref().expect("SkTScopedComPtr dereferenced while null")
    }
}

impl<T: ComInterface> Drop for SkTScopedComPtr<T> {
    fn drop(&mut self) {
        self.reset();
    }
}
