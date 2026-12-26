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
//! Dependencies: `webapi_bindings`, `javascript`, `dom`, `interaction`
//! (ScriptNativeObject, FrameSelection, editor values) and value roots
//! only; never `webapi` or another `webapi_*` area (crates/script/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod animatable;
pub mod bindings;
pub mod node_binding;
pub mod collections;
pub mod collection_binding;
pub mod document;
pub mod dom_exception;
pub mod dataset;
pub mod dom_token_list;
pub mod doors;
pub mod element;
pub mod geometry;
pub mod dom_matrix;
pub mod dom_point;
pub mod dom_quad;
pub mod idl;
pub mod mutation_observers;
pub mod named_node_map;
pub mod node;
pub mod observers;
pub mod operations;
pub mod range;
pub mod range_binding;
pub mod serialization;

// Wave B2: TreeWalker / NodeIterator / NodeFilter, MutationObserver /
// MutationRecord, XMLSerializer / DOMParser / DOMImplementation, Selection,
// StaticRange, ShadowRoot and Element.attachShadow / shadowRoot; non-node
// objects live in the facade wrapper store (`wrappers`).
pub mod dom_parsing;
pub mod mutation_observer_binding;
pub mod selection_binding;
pub mod shadow_root_binding;
pub mod static_range;
pub mod caret_position;
pub mod svg_element;
pub mod svg_types;
pub mod traversal;
pub mod wrappers;
// core/xml XPath: XPathEvaluator / XPathExpression / XPathResult and
// Document's XPathEvaluatorBase members over `dom::xpath`.
pub mod xpath_binding;

// Group 11a: the Window store's ScriptNativeObject adapters and the routing
// of this area's wrappers (platform objects, Range, DOMTokenList,
// DOMStringMap, geometry and Element scrolling, execCommand), moved out of
// the facade.
pub mod editor_commands;
pub mod fullscreen;
pub mod geometry_wrappers;
pub mod platform_objects;
pub mod script_wrappers;
