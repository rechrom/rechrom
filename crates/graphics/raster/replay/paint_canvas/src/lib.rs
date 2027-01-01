//! Shared drawing primitives for tiles, standalone records and drag images.
#![allow(non_snake_case)]

mod canvas_2d;
mod commands;
pub mod convert;
mod drag_bitmap;
mod filter_graph;
#[cfg(any(target_vendor = "apple", windows, target_os = "linux", target_arch = "wasm32"))]
mod font_raster;
mod reflection_mask;
mod replay;
mod resize;
mod surface;
pub mod svg_filter_graph;

pub use canvas_2d::Canvas2DRasterBackendFactory;
pub use drag_bitmap::{
    finish_drag, ResizeAndOrientDragImage, ResizeDragImageBitmap, ScaleCachedDragImage,
};
use raster_contracts::DocumentPaintRecord;
pub use reflection_mask::CompileReflectionMaskLayers;
#[cfg(any(target_vendor = "apple", windows, target_os = "linux", target_arch = "wasm32"))]
pub use font_raster::FontRasterBackendFactory;
pub use replay::{
    document_pixels, BuildTranslatedFilterOperations, FontHinting, FontRenderSettings,
    ImageBitmapRespectingOrientation, RasterizeDocumentImageBitmap, RasterizePaintOps,
    RasterizePaintOpsToTarget, RasterizePaintOpsTransparent, RasterizePaintOpsWithScale,
    ReplayDisplayItemListIntoTranslatedTarget, ScaleDocumentDragImage,
};
pub use resize::ResizeImageBitmap;
pub use surface::{draw_drag, draw_plain_text, play_record, ReplayFonts, TileSurface};
