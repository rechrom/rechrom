#![allow(non_snake_case, non_camel_case_types)]

// The ImageResourceObserver virtual interface itself is implemented by the
// concrete LayoutObject image clients (ImageChanged on LayoutObject and its
// subclasses); only its value types are shared here.

// cpp: layoutng/internal/loader/resource/image_resource_observer.h:37-37
pub type WrappedImagePtr = *const std::ffi::c_void;

// cpp: layoutng/internal/loader/resource/image_resource_observer.h:44-51
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanDeferInvalidation {
    kYes,
    kNo,
}
