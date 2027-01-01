//! Execute cc-selected raster work and publish immutable resource leases.
#![feature(allocator_api)]
#![allow(non_snake_case)]

mod assembly;
mod engine;
mod png;

pub use assembly::{default_raster_components, RasterComponents};
pub use drag_replay::{
    default_drag_replay, DragReplayEngine, ImageDragEngine, LinkDragEngine,
    RasterizeDocumentDragImage, RecordDragEngine,
};
pub use engine::{
    MapResourceForRead, MapVideoResourceForRead, Nv12ReadView, RasterBufferSession, RasterEngine,
    RasterReadView,
};
pub use image_scaler::ImageScalerEngine;
#[cfg(any(target_vendor = "apple", windows, target_os = "linux", target_arch = "wasm32"))]
pub use paint_canvas::FontRasterBackendFactory;
pub use paint_canvas::{
    convert, svg_filter_graph, BuildTranslatedFilterOperations, Canvas2DRasterBackendFactory,
    CompileReflectionMaskLayers, FontHinting, FontRenderSettings, ImageBitmapRespectingOrientation,
    RasterizeDocumentImageBitmap, RasterizePaintOps, RasterizePaintOpsToTarget,
    RasterizePaintOpsTransparent, RasterizePaintOpsWithScale,
    ReplayDisplayItemListIntoTranslatedTarget, ReplayFonts, ResizeAndOrientDragImage,
    ResizeDragImageBitmap, ResizeImageBitmap, ScaleCachedDragImage, ScaleDocumentDragImage,
};
pub use paint_replay::{
    DisplayListEngine, OpaqueRasterEngine, PaintReplayEngine, RasterSourceEngine,
};
pub use png::EncodeRgbaPng;
pub use raster_contracts::{
    ContentDisplayItemList, CpuPaintCanvas, DocumentPaintRecord, DragImageSource, DragRecord,
    DragSnapshots, DragTarget, DragText, IDisplayListEngine, IDragReplayEngine, IImageDragEngine,
    IImageScaler, ILinkDragEngine, IOpaqueRasterEngine, IRasterEngine, IRasterSourceEngine,
    IRecordDragEngine, ITilePlaybackEngine, IUiSurfaceEngine, OpaqueRasterRects, RasterCanvas,
    RasterPlayback, RasterPlaybackParams, SourcePlayback, TileTarget,
};
pub use ui_surface::UiSurfaceEngine;
