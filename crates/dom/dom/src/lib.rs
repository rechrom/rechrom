//! Blink `core/dom` above Layout: the node tree itself lives in `dom_node`
//! (below Layout and Style) and is re-exported here unchanged, so every
//! `dom::...` path names the same items. This crate adds what needs Layout:
//! the `LayoutTreeBuilder` transaction (`layout_mapping`) and the image
//! completions that write the Document's PaintImage catalog Layout receives
//! (`image_resource`). See AGENTS.md 1.3 "DOM".

// Identifiers keep Chromium's C++ names (methods, enum constants) for source alignment.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
// Test linkage to the real replaced-object provider used by browser layout.
#[cfg(test)]
extern crate layout as _;

pub use dom_node::*;

pub mod navigation_tokens;
pub use navigation_tokens::IDocumentToken;

pub mod default_actions;
pub mod image_resource;
pub mod layout_mapping;
pub use layout_mapping::DOMLayoutMutations;
