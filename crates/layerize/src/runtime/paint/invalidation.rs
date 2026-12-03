//! The raster-diagnostics service of Blink RasterInvalidationTracking
//! (raster_invalidation_tracking.cc:29-37,156-248): feature switches and the
//! PaintRecord rasterization its under-invalidation check compares.
use super::{CpuGeometryMapper, CpuPaintRecord};
use crate::{adapter::geometry::Rect, commit::skia_region::SkRegion};
use std::sync::Arc;

pub use crate::third_party::blink::renderer::platform::graphics::paint::raster_invalidation_tracking::CpuTrackingBitmap;

// Kept: the embedder's raster-diagnostics backend (RuntimeEnabledFeatures,
// the trace category and SkBitmap rasterization of a PaintRecord), injected
// through NewCpuMainPaintServices and held by the GeometryMapper context.
pub trait CpuRasterTrackingServices: Send + Sync {
    fn PaintUnderInvalidationCheckingEnabled(&self) -> bool;
    fn IsTracingRasterInvalidations(&self) -> bool;
    fn Rasterize(&self, record: &CpuPaintRecord<SkRegion>, rect: Rect) -> Option<CpuTrackingBitmap>;
    fn BuildUnderInvalidationRecord(
        &self,
        previous: CpuPaintRecord<SkRegion>,
        overlay: CpuTrackingBitmap,
        rect: Rect,
    ) -> CpuPaintRecord<SkRegion>;
    fn LogUnderInvalidation(&self, name: &str, x: i32, y: i32, old: u32, new: u32);
    fn LogMoreUnderInvalidations(&self);
}

impl CpuGeometryMapper {
    /// The raster-diagnostics service RasterInvalidator hands to the
    /// RasterInvalidationTracking it creates (raster_invalidator.cc:26-37).
    pub fn RasterTrackingServices(&self) -> &Arc<dyn CpuRasterTrackingServices> {
        &self.tracking
    }
}
