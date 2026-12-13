//! Canvas rendering-context boundary corresponding to Blink's
//! `core/html/canvas/canvas_rendering_context.{h,cc}`.

#![allow(non_snake_case)]

use crate::CanvasContextCreationAttributesCore;
// The immutable frame values moved to `canvas_resource`; re-exported here so
// `canvas::canvas_rendering_context::*` paths keep resolving.
pub use canvas_resource::{CanvasPaintResource, CanvasPixelSnapshot};

/// Context families accepted by `HTMLCanvasElement::getContext`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CanvasContextType {
    Canvas2D,
    WebGL1,
    WebGL2,
    BitmapRenderer,
    /// Source CanvasRenderingAPI::kWebgpu; no backend is implied by this value.
    WebGPU,
}

impl CanvasContextType {
    /// Blink compares the WebIDL context identifier before asking a provider
    /// to create a context. Unsupported identifiers never claim the canvas.
    pub fn FromContextId(context_id: &str) -> Option<Self> {
        match context_id {
            "2d" => Some(Self::Canvas2D),
            "webgl" | "experimental-webgl" => Some(Self::WebGL1),
            "webgl2" => Some(Self::WebGL2),
            "bitmaprenderer" => Some(Self::BitmapRenderer),
            "webgpu" => Some(Self::WebGPU),
            _ => None,
        }
    }
}

/// Rendering contexts own their API state and backend resources. DOM bindings
/// hold only this interface, preserving the Blink package boundary between
/// `HTMLCanvasElement` and modules/webgl.
pub trait CanvasRenderingContext {
    fn GetContextType(&self) -> CanvasContextType;
    /// Source canvas_rendering_context.h:330-332. This is the context's
    /// accepted creation dictionary, after provider capability admission.
    fn CreationAttributes(&self) -> CanvasContextCreationAttributesCore;
    fn Reshape(&mut self, width: u32, height: u32);
    fn IsContextLost(&self) -> bool;
    /// Monotonic content identity. Pixel storage is immutable for one value;
    /// consumers compare this revision instead of rescanning the full buffer.
    fn ContentRevision(&self) -> u64 {
        0
    }
    fn PaintRenderingResultsToCanvas(&mut self) -> Option<CanvasPixelSnapshot>;
    /// The origin-clean flag the context maintains (a 2D context taints the
    /// canvas when it draws a cross-origin image or pattern).
    fn OriginClean(&self) -> bool {
        true
    }
    /// The 2D context behind this rendering context
    /// (HTMLCanvasElement::RenderingContext2D... the element's context is
    /// the CanvasRenderingContext2D script object itself in Blink).
    fn AsCanvasRenderingContext2D(&self) -> Option<&crate::canvas_2d::CanvasRenderingContext2D> {
        None
    }
}

/// Injection point implemented by Canvas2D/WebGL packages. Returning `None`
/// is a genuine unsupported/backend-failure result and does not claim the
/// element, so a later creation attempt remains valid.
pub trait CanvasContextFactory {
    fn Create(
        &mut self,
        context_type: CanvasContextType,
        attributes: CanvasContextCreationAttributesCore,
        width: u32,
        height: u32,
    ) -> Option<Box<dyn CanvasRenderingContext>>;
}
