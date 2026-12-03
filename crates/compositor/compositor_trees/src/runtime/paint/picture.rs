//! Impl-side facets of the cc recording values (PictureRasterSource,
//! discardable-image facets) and gfx AxisTransform2d.
//! The values live in layerize_commit::paint; the micro-benchmark and the
//! main Layer service bundle in layerize::runtime::paint.
use crate::runtime::skia::SkRegion;
use super::{ContentDisplayItemList, RasterDebugName, RasterSourceStorage};
use layerize_commit::geometry::Rect;
use crate::cc::trees::layer_tree_impl::services::Color4f;
use compositor_layers::cc::layers::picture_layer_impl::context::DirectlyCompositedImageInfo;
use compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource;
use layerize_commit::property_types::PropertyTrace;
use crate::runtime::types::CpuSkiaBackend;
use std::sync::Arc;
// gfx::AxisTransform2d is a cc/gfx shared value.
pub use compositor_values::axis_transform2d::RasterTransform;
