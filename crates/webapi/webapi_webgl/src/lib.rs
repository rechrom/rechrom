//! WebAPI WebGL area (Blink third_party/blink/renderer/modules/webgl): the
//! WebGLRenderingContext / WebGL2RenderingContext script face over the
//! `webgl` (gpu) engine facade. It holds the realm's context wrapper table
//! and getContext()'s WebGL branch (`context_table`) and the context
//! method/attribute conversion (`rendering_context`), with typed-array
//! arguments read through `webapi_bindings::typed_array`.
//!
//! The facade (`webapi::dom_bindings::DOMJavaScriptBindings`) keeps the
//! host-call dispatch, the prototype lookup and the canvas dirty handler
//! Page installs.
//!
//! Dependencies: `webapi_bindings`, `javascript` and the `webgl` and
//! `canvas` engines only; never `webapi` or another `webapi_*` area
//! (crates/webapi/README.md, `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod context_table;
pub mod rendering_context;
