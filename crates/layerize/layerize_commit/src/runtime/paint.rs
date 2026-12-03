//! The cc-side paint values of the main layer tree: the cc/paint vocabulary,
//! the cc::Scrollbar the scrollbar layers hold, the ForeignLayer cc layer
//! owner and the Skia CPU paint platform (recording, diagnostics, traces).
//! Blink paint bindings (PaintArtifact projections, GeometryMapper context,
//! raster invalidation services) live in `layerize`, never here.

pub use crate::paint::*;
mod foreign_layer;
pub use foreign_layer::CpuForeignLayer;
mod scrollbar;
pub use scrollbar::{Scrollbar, ScrollbarCanvas};
mod services;
pub use services::{
    NewSkiaPaintPlatform, PaintConfigurationError, SkPictureRecorder, SkiaPaintDiagnostics,
    SkiaPaintPlatform, SkiaPaintValueServices,
};
