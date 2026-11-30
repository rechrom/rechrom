//! WebAPI DOM area (Blink third_party/blink/renderer/core/dom): the native
//! implementations behind the Node, Element, Document, NodeList /
//! HTMLCollection, markup serialization, DOMException, MutationObserver
//! and Range interfaces, and the DOM setters and methods (`operations`).
//! The facade (`webapi::dom_bindings::DOMJavaScriptBindings`)
//! keeps the host-call dispatch entry points and calls into this package;
//! the Page callbacks it needs are the typed doors in `doors`.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom` and value roots
//! only; never `webapi` or another `webapi_*` area (crates/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod collections;
pub mod document;
pub mod dom_exception;
pub mod doors;
pub mod element;
pub mod geometry;
pub mod mutation_observers;
pub mod node;
pub mod operations;
pub mod range;
pub mod serialization;
