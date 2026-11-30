//! WebAPI canvas area (Blink third_party/blink/renderer/core/html/canvas and
//! modules/canvas): the script face of HTMLCanvasElement over the `canvas`
//! engine facade. It holds the width/height reflection and the
//! getContext() argument conversion (`html_canvas_element`).
//!
//! The 2D context (CanvasRenderingContext2D, Path2D, ImageData) has no
//! script binding yet: getContext('2d') returns null, as before. When those
//! interfaces gain bindings they belong here.
//!
//! Wave B1 (prepared, not yet routed by the facade): `idl/` holds Chromium's
//! html_canvas_element, html_canvas_element_module and a
//! canvas_context_creation_attributes_module subset (each header names its
//! adaptations); build.rs generates HTMLCanvasElement (`idl`), and
//! `bindings` implements width / height natively and leaves getContext to
//! the facade (a `host` member).
//!
//! The facade (`webapi::dom_bindings::DOMJavaScriptBindings`) keeps the
//! host-call dispatch and wires getContext's WebGL branch to
//! `webapi_webgl`, as Blink's HTMLCanvasElement reaches the context factory
//! modules/webgl registers.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom` and the `canvas`
//! engine only; never `webapi` or another `webapi_*` area
//! (crates/webapi/README.md, `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod bindings;
pub mod html_canvas_element;
pub mod idl;
