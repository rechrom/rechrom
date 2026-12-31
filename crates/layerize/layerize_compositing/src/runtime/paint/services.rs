//! The raster-invalidation diagnostics backend of the Skia CPU paint
//! platform and the default constructor of the main paint services. The
//! platform itself (recording, diagnostics stream, traces) is cc-side and
//! lives in layerize_commit::runtime::paint.
use super::*;
use crate::{
    commit::{geometry::Rect, skia_region::SkRegion},
    runtime::paint_services::{MainPaintServices, PaintFeatureValues},
};
use layerize_commit::runtime::paint_services::MainLayerServices;
use std::sync::Arc;
/// cc::PaintRecord over the Skia backend.
type PaintRecord = CpuPaintRecord;

/// The platform side of Blink's RasterInvalidationTracking over the Skia
/// paint platform: RuntimeEnabledFeatures::
/// PaintUnderInvalidationCheckingEnabled, the raster-invalidation trace
/// category check (raster_invalidation_tracking.cc:29-37) and the
/// LOG(ERROR) output of CheckUnderInvalidations. No single Chromium class
/// matches.
pub struct PlatformRasterInvalidationTracking {
    platform: Arc<SkiaPaintPlatform>,
}
impl RasterInvalidationTrackingServices for PlatformRasterInvalidationTracking {
    fn PaintUnderInvalidationCheckingEnabled(&self) -> bool {
        false
    } // Constructor validates the explicit feature selection.
    fn IsTracingRasterInvalidations(&self) -> bool {
        self.platform.IsTracingRasterInvalidations()
    }
    fn Rasterize(&self, _: &PaintRecord, _: Rect) -> Option<TrackingBitmap> {
        unreachable!(
            "source CheckUnderInvalidations is guarded by explicitly disabled diagnostic feature"
        )
    }
    fn BuildUnderInvalidationRecord(
        &self,
        _: PaintRecord,
        _: TrackingBitmap,
        _: Rect,
    ) -> PaintRecord {
        unreachable!("under-invalidation diagnostic backend was not selected")
    }
    fn LogUnderInvalidation(&self, n: &str, x: i32, y: i32, old: u32, new: u32) {
        eprintln!("under-invalidation {n} at ({x},{y}): {old:08x}->{new:08x}");
    }
    fn LogMoreUnderInvalidations(&self) {
        eprintln!("additional Paint under-invalidations suppressed");
    }
}
/// The single default CPU assembly constructor of the main paint services
/// (MainPaintServices over the cc MainLayerServices). All normal Paint
/// services are real value/record owners; unsupported pixel diagnostics fail
/// here.
pub fn NewMainPaintServices(
    features: PaintFeatureValues,
    diagnostics: SkiaPaintDiagnostics,
) -> Result<MainPaintServices, PaintConfigurationError> {
    NewMainPaintServicesIn(features, diagnostics, Default::default())
}

pub fn NewMainPaintServicesIn(
    features: PaintFeatureValues,
    diagnostics: SkiaPaintDiagnostics,
    allocator: memory_allocator::MemoryAllocator,
) -> Result<MainPaintServices, PaintConfigurationError> {
    if features.paint_under_invalidation_checking {
        return Err(PaintConfigurationError::UnderInvalidationRasterBackendRequired);
    }
    let cc = MainLayerServices::Create(features, diagnostics, allocator)?;
    Ok(BindMainPaintServices(cc))
}

/// Keep recording, diagnostics and PAC on one cc platform per attachment.
pub fn BindMainPaintServices(cc: MainLayerServices) -> MainPaintServices {
    let tracking = Arc::new(PlatformRasterInvalidationTracking {
        platform: cc.Platform().clone(),
    });
    MainPaintServices::new(Arc::new(cc), tracking)
}
