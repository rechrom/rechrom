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
//!
//! OffscreenCanvas (`offscreen_canvas`, with its 2D context bound by the
//! same `Canvas2DBinding`), ImageBitmap and createImageBitmap
//! (`image_bitmap`) and ImageBitmapRenderingContext
//! (`image_bitmap_rendering_context`) are Window store objects over the
//! canvas engine's OffscreenCanvas, ImageBitmap and
//! ImageBitmapRenderingContext. What they need from other areas and the
//! Page crosses the facade's [`CanvasStore`] (EventTarget creation, Blob
//! bytes and Blob creation) and the [`CanvasServices`] doors (the
//! OffscreenCanvas 2D factory).
#![allow(non_snake_case)]

pub mod bindings;
pub mod canvas_rendering_context_2d;
pub mod html_canvas_element;
pub mod idl;
pub use image_decoders::ImageProvider;
pub mod image_bitmap;
pub mod image_bitmap_rendering_context;
pub mod offscreen_canvas;
pub mod path_2d;

use std::rc::Rc;
use std::sync::Arc;

use interaction::events::EventTarget;
use javascript::javascript_runtime::HostValue;
use webapi_bindings::idl::IDLResult;

/// OffscreenCanvas::GetCanvasRenderingContext's "2d" factory door
/// (OffscreenCanvasRenderingContext2D::Factory, built by the Page): the
/// argument is the placeholder canvas's DOM node id, if any.
pub type CreateOffscreenCanvas2D =
    Rc<dyn Fn(Option<u64>) -> Option<canvas::canvas_2d::Canvas2DContextFactory>>;

/// The Window's wrapper store as the OffscreenCanvas / ImageBitmap members
/// borrow it: the Path2D store plus what other areas own (the events
/// area's EventTarget, the fetch area's Blob), which the facade lends.
pub trait CanvasStore: path_2d::Path2DStore {
    /// A new EventTarget for the native object bound at the allocated
    /// wrapper `id` (EventTarget::Create; OffscreenCanvas is an
    /// EventTarget).
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget>;
    /// The bytes of the Blob `value` wraps (FileReaderLoader over its
    /// BlobDataHandle): None when `value` is no Blob, else the bytes or the
    /// read failure.
    fn BlobBytes(&self, value: &HostValue) -> Option<IDLResult<Arc<[u8]>>>;
    /// A new Blob of `bytes` with type `content_type` (Blob::Create), as a
    /// script value of the Window's namespace.
    fn CreateBlob(&self, bytes: Arc<[u8]>, content_type: &str) -> HostValue;
}

/// The Page doors the canvas members reach (DOMBindingsHost's).
#[derive(Clone, Default)]
pub struct CanvasServices {
    pub encoder: Option<canvas::canvas_async_blob_creator::CanvasEncoder>,
    pub modules: webapi_bindings::bootstrap::CanvasModules,
    /// OffscreenCanvas getContext('2d')'s factory; None outside a Page.
    pub create_offscreen_canvas_2d: Option<CreateOffscreenCanvas2D>,
    /// HTMLCanvasElement::DidDraw for the canvas with this DOM node id (the
    /// Page's paint-resource invalidation): a bitmaprenderer context of a
    /// placeholder's OffscreenCanvas reports its new frames through it.
    pub did_draw: Option<Rc<dyn Fn(u64)>>,
}
