//! Play cc records and shaped text with the same Page-local Skia caches.
#![allow(non_snake_case)]

mod canvas_2d;
mod commands;
pub mod convert;
mod drag;
mod filter_graph;
mod reflection_mask;
mod replay;
mod resize;
pub mod svg_filter_graph;
mod tile;

pub use canvas_2d::Canvas2DRasterBackendFactory;
pub use display_list::DisplayListEngine;
pub use drag::{ResizeAndOrientDragImage, ResizeDragImageBitmap, ScaleCachedDragImage};
pub use raster_source::{OpaqueRasterEngine, RasterSourceEngine};
pub use reflection_mask::CompileReflectionMaskLayers;
#[cfg(any(target_vendor = "apple", windows, target_arch = "wasm32"))]
pub use replay::FontRasterBackendFactory;
pub use replay::{
    BuildTranslatedFilterOperations, DocumentPaintRecord, FontRenderSettings,
    ImageBitmapRespectingOrientation, RasterizeDocumentDragImage, RasterizeDocumentImageBitmap,
    RasterizePaintOps, RasterizePaintOpsToTarget, RasterizePaintOpsTransparent,
    RasterizePaintOpsWithScale, ReplayDisplayItemListIntoTranslatedTarget, ScaleDocumentDragImage,
};
pub use resize::ResizeImageBitmap;
pub use tile::{default_paint_replay, PaintReplayEngine};
