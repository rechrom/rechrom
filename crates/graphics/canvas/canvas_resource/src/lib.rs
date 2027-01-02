//! Canvas frame publication to Paint/Raster (Blink
//! platform/graphics/canvas_resource* role): the immutable pixel snapshot a
//! context produces and the `CanvasPaintResource` Layout/Paint/Raster consume.

mod canvas_image;
pub mod canvas_resource;
pub use canvas_image::{Canvas2DImage, Canvas2DImageAlpha, MakeBlankImage};
pub use canvas_resource::{CanvasPaintResource, CanvasPixelSnapshot};
