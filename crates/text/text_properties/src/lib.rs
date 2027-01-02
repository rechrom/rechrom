//! Blink platform/text properties shared by DOM directionality, computed
//! styles and the line breaker. The locale and hyphenation resolver have
//! one owner regardless of which consumer first queries them.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod base_direction;
pub use base_direction::BaseDirectionForString;
pub mod hyphenation;
pub mod hyphenation_services;
pub mod layout_locale;
pub mod locale_to_script_mapping;
pub mod unicode_data;
