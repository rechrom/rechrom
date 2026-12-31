//! The raster-diagnostics service of Blink RasterInvalidationTracking
//! (raster_invalidation_tracking.cc:29-37,156-248): feature switches and the
//! PaintRecord rasterization its under-invalidation check compares.
use layerize_commit::{geometry::Rect, paint::CpuPaintRecord as PaintRecord};

/// The N32 SkBitmap of raster_invalidation_tracking.cc:186-197: `width`
/// packed SkColor pixels per row, rows stored contiguously.
pub struct TrackingBitmap {
    pub width: i32,
    pub pixels: Vec<u32>,
}
impl TrackingBitmap {
    pub fn Row(&self, y: i32) -> &[u32] {
        let start = (y * self.width) as usize;
        &self.pixels[start..start + self.width as usize]
    }
    // Source: raster_invalidation_tracking.cc:204-209 (memcmp of one row).
    pub fn RowsEqual(&self, other: &Self, y: i32) -> bool {
        self.Row(y) == other.Row(y)
    }
    // Source: raster_invalidation_tracking.cc:207 (memset of one row).
    pub fn ClearRow(&mut self, y: i32) {
        let start = (y * self.width) as usize;
        let width = self.width as usize;
        self.pixels[start..start + width].fill(0);
    }
    pub fn Pixel(&self, x: i32, y: i32) -> u32 {
        self.pixels[(y * self.width + x) as usize]
    }
    pub fn SetPixel(&mut self, x: i32, y: i32, color: u32) {
        self.pixels[(y * self.width + x) as usize] = color;
    }
}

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
