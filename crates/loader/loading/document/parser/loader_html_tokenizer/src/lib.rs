//! Token and character stream processing shared by HTML parsing and scanning.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![feature(allocator_api)]

pub mod entities;
pub mod entity_search;
pub mod entity_table;
pub mod idioms;
pub mod literal_buffer;
pub mod markup;
pub mod options;
pub mod preprocessor;
pub mod ranges;
pub mod segmented_string;
pub mod tags;
pub mod token;
pub mod tokenizer;
