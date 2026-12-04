#![allow(non_snake_case)]

// The block package sees both original C++ package namespaces through the
// one compilation unit that resolves their mutually recursive types. With
// `inline_extension`, `layout_algo_inline` is the real inline crate.

pub mod registration;
pub mod block_child_iterator;
#[cfg(feature = "inline_extension")]
pub mod block_inline_layout;
pub mod block_layout_algorithm;
pub mod block_layout_utils;
pub mod simplified_layout_algorithm;
pub mod unpositioned_list_marker;

#[cfg(feature = "block_only_host")]
mod excluded_block_boundaries;

