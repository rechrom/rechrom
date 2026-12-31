//! Execute cc-selected raster work and publish immutable resource leases.
#![feature(allocator_api)]
#![allow(non_snake_case)]

mod assembly;
mod engine;
mod png;

pub use assembly::{default_raster_components, RasterComponents};
pub use engine::{
    MapResourceForRead, MapVideoResourceForRead, Nv12ReadView, RasterBufferSession, RasterEngine,
    RasterReadView,
};
pub use image_scaler::ImageScalerEngine;
#[cfg(any(target_vendor = "apple", windows, target_arch = "wasm32"))]
pub use paint_replay::FontRasterBackendFactory;
pub use paint_replay::{
    convert, svg_filter_graph, BuildTranslatedFilterOperations, Canvas2DRasterBackendFactory,
    CompileReflectionMaskLayers, DisplayListEngine, DocumentPaintRecord, FontRenderSettings,
    ImageBitmapRespectingOrientation, OpaqueRasterEngine, PaintReplayEngine, RasterSourceEngine,
    RasterizeDocumentDragImage, RasterizeDocumentImageBitmap, RasterizePaintOps,
    RasterizePaintOpsToTarget, RasterizePaintOpsTransparent, RasterizePaintOpsWithScale,
    ReplayDisplayItemListIntoTranslatedTarget, ResizeAndOrientDragImage, ResizeDragImageBitmap,
    ResizeImageBitmap, ScaleCachedDragImage, ScaleDocumentDragImage,
};
pub use png::EncodeRgbaPng;
pub use raster_contracts::{
    ContentDisplayItemList, CpuPaintCanvas, IDisplayListEngine, IDragReplayEngine, IImageScaler,
    IOpaqueRasterEngine, IRasterEngine, IRasterSourceEngine, ITilePlaybackEngine, IUiSurfaceEngine,
    OpaqueRasterRects, RasterCanvas, RasterPlayback, RasterPlaybackParams, SourcePlayback,
    TileTarget,
};
pub use ui_surface::UiSurfaceEngine;
