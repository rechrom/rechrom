//! Token values and their allocator-backed storage, independent of the scanner.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![feature(allocator_api)]

pub mod buffer;
pub mod idioms;
pub mod ranges;
pub mod tags;
pub mod token;
