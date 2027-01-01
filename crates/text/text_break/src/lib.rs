//! Chromium third_party/blink/renderer/platform/text (revision
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): break iterators, bidi
//! paragraphs, character properties, hyphenation, LayoutLocale and the
//! Unicode data tables they read. platform/fonts (`font_engine`), Layout,
//! DOM and editing name these values and algorithms directly.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod unicode_data;
pub mod bidi_paragraph;
pub mod character;
pub mod character_break_iterator;
pub mod character_layout_property_data;
pub mod emoji_property_data;
pub mod emoji_segmentation_category;
mod fast_line_break_data;
pub mod grapheme_break_property_data;
pub mod hyphenation;
pub mod hyphenation_services;
pub mod justification_opportunity;
pub mod layout_locale;
pub mod locale_to_script_mapping;
pub mod line_break_rule_data;
pub mod line_break_rule_engine;
pub mod line_break_tailoring_data;
pub mod phrase_break_services;
pub mod text_break_iterator;
pub mod unicode_category;
mod variation_sequence_data;
pub mod vertical_orientation_data;
pub mod word_break_iterator;
