//! Canvas frame publication to Paint/Raster (Blink
//! platform/graphics/canvas_resource* role): the immutable pixel snapshot a
//! context produces and the `CanvasPaintResource` Layout/Paint/Raster consume.

pub mod canvas_resource;
pub use canvas_resource::{CanvasPaintResource, CanvasPixelSnapshot};
