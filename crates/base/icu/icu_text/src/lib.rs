#![allow(non_camel_case_types, non_upper_case_globals)]

//! Unicode properties, bidi classes and case mapping for WTF strings.
//! Segmentation and locale services are separate consumers of these primitives.

pub mod case_map;
pub mod ubidi_ffi;
pub mod ustring;
pub mod unicode;
pub use unicode::UnicodeProvider;

pub use ustring::code_points;

// C ABI values from the vendored ICU headers used by the C++ tree.
// cpp: icu/unicode/ubidi.h:340-340
pub type UBiDiLevel = u8;

// cpp: icu/unicode/uscript.h:539-539
pub const USCRIPT_CODE_LIMIT: i32 = 213;

// cpp: icu/unicode/uscript.h:115-115
pub const USCRIPT_LATIN: i32 = 25;
