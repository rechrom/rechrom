//! WebAPI DOM area (Blink third_party/blink/renderer/core/dom): the native
//! implementations behind the Node, Element, Document, NodeList /
//! HTMLCollection, markup serialization, DOMException, MutationObserver
//! and Range interfaces, and the DOM setters and methods (`operations`).
//! The facade (`webapi::dom_bindings::DOMJavaScriptBindings`)
//! keeps the host-call dispatch entry points and calls into this package;
//! the Page callbacks it needs are the typed doors in `doors`.
//!
//! Interfaces whose Chromium `.idl` is in `idl/` are generated (`idl`, by
//! build.rs through `webidl_codegen`); their native implementations
//! (`node_binding`, `range_binding`) implement the generated `<Name>Impl` traits and
//! `bindings` routes the facade's host calls to them.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom` and value roots
//! only; never `webapi` or another `webapi_*` area (crates/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod bindings;
pub mod node_binding;
pub mod collections;
pub mod document;
pub mod dom_exception;
pub mod dom_token_list;
pub mod doors;
pub mod element;
pub mod geometry;
pub mod idl;
pub mod mutation_observers;
pub mod node;
pub mod operations;
pub mod range;
pub mod range_binding;
pub mod serialization;

// Wave B2, prepared, not routed (feature `b2-prepared`, which build.rs
// also reads to bind their interfaces): TreeWalker / NodeIterator /
// NodeFilter, MutationObserver / MutationRecord, XMLSerializer /
// DOMParser / DOMImplementation, Selection, StaticRange, ShadowRoot and
// Element.attachShadow / shadowRoot. The dom_webidl.js classes still
// answer script until the facade routes them (crates/webapi/README.md).
#[cfg(feature = "b2-prepared")]
pub mod dom_parsing;
#[cfg(feature = "b2-prepared")]
pub mod mutation_observer_binding;
#[cfg(feature = "b2-prepared")]
pub mod selection_binding;
#[cfg(feature = "b2-prepared")]
pub mod shadow_root_binding;
#[cfg(feature = "b2-prepared")]
pub mod static_range;
#[cfg(feature = "b2-prepared")]
pub mod traversal;
#[cfg(feature = "b2-prepared")]
pub mod wrappers;
