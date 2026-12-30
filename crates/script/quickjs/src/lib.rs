//! File-by-file translation of official QuickJS 2026-06-04.
//! Each module retains its C file's symbols and algorithm. See the root
#![feature(allocator_api, btreemap_alloc)]
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod cutils;
pub mod cutils_header;
pub mod dtoa;
pub mod dtoa_header;
pub mod libregexp;
pub mod libregexp_header;
pub mod libregexp_opcode;
pub mod libunicode;
pub mod libunicode_header;
pub mod libunicode_table;
pub mod list;
pub mod quickjs;
pub mod quickjs_atom;
pub mod quickjs_header;
pub mod quickjs_opcode;

/// The identity of the bytecode this build's JS_WriteObject writes and
/// JS_ReadObject accepts: the upstream release plus a digest of the
/// translation's sources and features (build.rs). Persisted bytecode from
/// any other identity must be recompiled.
pub const JS_BYTECODE_IDENTITY: &str = env!("RECHROM_QUICKJS_BYTECODE_IDENTITY");
#[cfg(test)]
mod source_oracles;
#[cfg(test)]
mod test_support;
