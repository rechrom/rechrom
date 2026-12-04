//! WebAPI WebGL area (Blink third_party/blink/renderer/modules/webgl): the
//! WebGLRenderingContext / WebGL2RenderingContext script face over the
//! `webgl` (gpu) engine facade. It holds the realm's context wrapper table
//! and getContext()'s WebGL branch (`context_table`) and the context
//! method/attribute conversion (`rendering_context`), with typed-array
//! arguments read through `webapi_bindings::typed_array`.
//!
//! Wave B1 (prepared, not yet routed by the facade): `idl/` holds Chromium's
//! webgl_rendering_context_base, webgl_rendering_context,
//! webgl2_rendering_context(_base), webgl_context_attributes and the six
//! WebGL object interface files (each header names its adaptations);
//! build.rs generates them (`idl`, with BufferSource / [PassAsSpan]
//! Float32List-style arguments read through `webapi_bindings::typed_array`),
//! and `bindings` implements the context members `rendering_context`
//! answered, returns WebGL objects as wrappers of the context table and
//! answers the host-only members through `rendering_context`.
//!
//! The facade (`webapi::dom_bindings::DOMJavaScriptBindings`) keeps the
//! host-call dispatch, the prototype lookup and the canvas dirty handler
//! Page installs.
//!
//! Dependencies: `webapi_bindings`, `javascript` and the `webgl` and
//! `canvas` engines only; never `webapi` or another `webapi_*` area
//! (crates/script/webapi/README.md, `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod bindings;
pub mod context_table;
pub mod idl;
pub mod rendering_context;
