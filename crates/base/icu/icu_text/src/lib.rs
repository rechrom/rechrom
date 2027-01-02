#![allow(non_camel_case_types, non_upper_case_globals)]

//! Unicode operations for WTF strings, text breaking and shaping.
//! The embedding selects locale services and passes a word provider to the
//! iterator. Text operations have no dependency on the Intl service bundle.

pub mod case_map;
pub mod text_codec;
pub mod ubidi_ffi;
pub mod ubrk_ffi;
mod ustring;
pub mod words;

pub use ustring::code_points;

// C ABI values from the vendored ICU headers used by the C++ tree.
// cpp: icu/unicode/ubidi.h:340-340
pub type UBiDiLevel = u8;

// cpp: icu/unicode/uscript.h:539-539
pub const USCRIPT_CODE_LIMIT: i32 = 213;

// cpp: icu/unicode/uscript.h:115-115
pub const USCRIPT_LATIN: i32 = 25;
