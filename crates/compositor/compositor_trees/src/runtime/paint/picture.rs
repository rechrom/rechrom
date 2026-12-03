//! Impl-side facets of the cc recording values (PictureRasterSource,
//! discardable-image facets) and gfx AxisTransform2d.
//! The values live in layerize_commit::paint; the micro-benchmark and the
//! main Layer service bundle in layerize::runtime::paint.
use crate::runtime::skia::SkRegion;
use super::{ContentDisplayItemList, RasterDebugName, RasterSourceStorage};
use crate::{
    adapter::{
        geometry::Rect, layer_tree_impl::Color4f,
        picture_layer_impl::{DirectlyCompositedImageInfo, PictureRasterSource},
        property_types::PropertyTrace,
    },
    runtime::types::CpuSkiaBackend,
};
use std::sync::Arc;
// gfx::AxisTransform2d is a cc/gfx shared value.
pub use compositor_values::axis_transform2d::RasterTransform;
