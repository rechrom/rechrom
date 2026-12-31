//! The cc-side paint values of the main layer tree: the cc/paint vocabulary,
//! the cc::Scrollbar the scrollbar layers hold, the ForeignLayer cc layer
//! owner and the Skia CPU paint platform (recording, diagnostics, traces).
//! Blink paint bindings (PaintArtifact projections, GeometryMapper context,
//! raster invalidation services) live in `layerize`, never here.

pub use crate::paint::*;
mod foreign_layer;
pub use foreign_layer::ForeignLayerRef;
mod scrollbar;
pub use scrollbar::{
    IScrollbarCanvas, IScrollbarRasterEngine, Scrollbar, ScrollbarCanvas, ScrollbarRasterEngine,
};
mod picture_recording;
pub use picture_recording::{IPictureRecordingEngine, PictureRecordingEngine, PictureSource};
mod services;
pub use services::{
    PaintConfigurationError, SkPictureRecorder, SkiaPaintDiagnostics,
    SkiaPaintPlatform, SkiaPaintValueServices,
};
