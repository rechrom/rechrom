//! ICU break iterators and the word providers selected by the embedding.
#![allow(non_camel_case_types, non_upper_case_globals)]

pub mod ubrk_ffi;
pub mod words;

/// CounterStyle::GenerateRepresentation pads by extended grapheme clusters.
/// Counter symbols are already valid UTF-8. Use the same ICU4X character
/// boundaries as UBRK_CHARACTER without storing offsets or transcoding.
pub fn count_graphemes(text: &str) -> usize {
    icu_segmenter::GraphemeClusterSegmenter::new()
        .segment_str(text)
        .count()
        .saturating_sub(1)
}
