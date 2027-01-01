#![allow(non_camel_case_types, non_upper_case_globals)]

//! The ICU4C API surface Blink and Chromium call, implemented on ICU4X and
//! pure-Rust Unicode crates; no system ICU is linked.

mod collation_search;
#[cfg(test)]
mod tests;
mod ustring;

pub mod case_map;
pub mod date_time_locale;
pub mod idna;
pub mod intl;
pub mod string_search;
pub mod text_codec;
pub mod text_search_icu;
pub mod ubidi_ffi;
pub mod ubrk_ffi;

// C ABI values from the vendored ICU headers used by the C++ tree.
// cpp: icu/unicode/ubidi.h:340-340
pub type UBiDiLevel = u8;

// cpp: icu/unicode/uscript.h:539-539
pub const USCRIPT_CODE_LIMIT: i32 = 213;

// cpp: icu/unicode/uscript.h:115-115
pub const USCRIPT_LATIN: i32 = 25;

pub mod filename_unicode;

pub mod spoof;
