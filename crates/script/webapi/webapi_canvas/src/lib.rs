//! WebAPI canvas area (Blink third_party/blink/renderer/core/html/canvas and
//! modules/canvas): the script face of HTMLCanvasElement and Path2D over
//! the `canvas` engine facade. It holds the width/height reflection and the
//! getContext() argument conversion (`html_canvas_element`) and the Path2D
//! binding (`path_2d`).
//!
//! The 2D context, CanvasGradient, CanvasPattern, TextMetrics and ImageData
//! are bound by `canvas_rendering_context_2d` over the engine's
//! CanvasRenderingContext2D; getContext('2d') answers the Page's 2d factory.
//!
//! `idl/` holds Chromium's html_canvas_element, html_canvas_element_module,
//! a canvas_context_creation_attributes_module subset, path_2d,
//! canvas_path and the core/geometry DOMMatrix2DInit / DOMPointInit
//! dictionaries (each header names its adaptations); build.rs generates
//! HTMLCanvasElement and Path2D (`idl`), `bindings` implements width /
//! height and getContext natively, and `path_2d` implements Path2D over the
//! engine's CanvasPath.
//!
//! getContext's WebGL branch reaches `webapi_webgl`'s context table through
//! the `bindings::CanvasRenderingContextFactories` port the facade
//! implements, as Blink's HTMLCanvasElement reaches the context factory
//! modules/webgl registers.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom`, `interaction` (the
//! Window store's native object trait) and the `canvas` engine only; never
//! `webapi` or another `webapi_*` area (crates/script/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod bindings;
pub mod canvas_rendering_context_2d;
pub mod html_canvas_element;
pub mod idl;
pub mod path_2d;
