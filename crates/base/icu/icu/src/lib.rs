#![allow(non_camel_case_types, non_upper_case_globals)]

//! ICU services for the embedding, Intl and locale-aware search.
//! Text-only consumers use icu_text directly.

pub use icu_text::{
    case_map, text_codec, ubidi_ffi, ubrk_ffi, UBiDiLevel, USCRIPT_CODE_LIMIT, USCRIPT_LATIN,
};

mod collation_search;
pub mod date_time_locale;
pub mod filename_unicode;
pub mod idna;
pub mod intl;
pub mod spoof;
pub mod string_search;
pub mod text_search_icu;

#[cfg(test)]
mod tests;
