//! The raster-invalidation diagnostics backend of the Skia CPU paint
//! platform and the default constructor of the main paint services. The
//! platform itself (recording, diagnostics stream, traces) is cc-side and
//! lives in layerize_commit::runtime::paint.
use super::*;
use crate::{
    commit::{geometry::Rect, skia_region::SkRegion},
    runtime::paint_services::{CpuMainPaintServices, CpuPaintFeatures},
};
use layerize_commit::runtime::paint_services::NewCcMainPaintServices;
use std::sync::Arc;

pub struct SkiaRasterTrackingServices {
    platform: Arc<SkiaPaintPlatform>,
}
impl CpuRasterTrackingServices for SkiaRasterTrackingServices {
    fn PaintUnderInvalidationCheckingEnabled(&self) -> bool {
        false
    } // Constructor validates the explicit feature selection.
    fn IsTracingRasterInvalidations(&self) -> bool {
        self.platform.IsTracingRasterInvalidations()
    }
    fn Rasterize(&self, _: &CpuPaintRecord<SkRegion>, _: Rect) -> Option<CpuTrackingBitmap> {
        unreachable!(
            "source CheckUnderInvalidations is guarded by explicitly disabled diagnostic feature"
        )
    }
    fn BuildUnderInvalidationRecord(
        &self,
        _: CpuPaintRecord<SkRegion>,
        _: CpuTrackingBitmap,
        _: Rect,
    ) -> CpuPaintRecord<SkRegion> {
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
/// (CpuMainPaintServices over the cc CcMainPaintServices). All normal Paint
/// services are real value/record owners; unsupported pixel diagnostics fail
/// here.
pub fn NewCpuMainPaintServices(
    features: CpuPaintFeatures,
    diagnostics: SkiaPaintDiagnostics,
) -> Result<CpuMainPaintServices, PaintConfigurationError> {
    if features.paint_under_invalidation_checking {
        return Err(PaintConfigurationError::UnderInvalidationRasterBackendRequired);
    }
    let cc = Arc::new(NewCcMainPaintServices(features, diagnostics)?);
    let tracking = Arc::new(SkiaRasterTrackingServices {
        platform: cc.Platform().clone(),
    });
    Ok(CpuMainPaintServices::new(cc, tracking))
}
