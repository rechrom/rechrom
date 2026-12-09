//! The raster-diagnostics service of Blink RasterInvalidationTracking
//! (raster_invalidation_tracking.cc:29-37,156-248): feature switches and the
//! PaintRecord rasterization its under-invalidation check compares.
use super::CpuPaintRecord;
use crate::{commit::geometry::Rect, commit::skia_region::SkRegion};
/// cc::PaintRecord over the Skia backend.
type PaintRecord = CpuPaintRecord;

pub use crate::third_party::blink::renderer::platform::graphics::paint::raster_invalidation_tracking::TrackingBitmap;

// Kept: the embedder's raster-diagnostics services RasterInvalidationTracking
// reaches as globals in Chromium (RuntimeEnabledFeatures, the trace category,
// SkBitmap rasterization of a PaintRecord and LOG(ERROR)); no single Chromium
// class matches. Injected through NewMainPaintServices and held by the
// MainPaintServices beside the GeometryMapperContext.
pub trait RasterInvalidationTrackingServices: Send + Sync {
    fn PaintUnderInvalidationCheckingEnabled(&self) -> bool;
    fn IsTracingRasterInvalidations(&self) -> bool;
    fn Rasterize(&self, record: &PaintRecord, rect: Rect) -> Option<TrackingBitmap>;
    fn BuildUnderInvalidationRecord(
        &self,
        previous: PaintRecord,
        overlay: TrackingBitmap,
        rect: Rect,
    ) -> PaintRecord;
    fn LogUnderInvalidation(&self, name: &str, x: i32, y: i32, old: u32, new: u32);
    fn LogMoreUnderInvalidations(&self);
}

