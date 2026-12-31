//! Per-attachment paint values, geometry and raster diagnostics. The host
//! borrows the cc services and PAC borrows the same conversion state.
use super::{RasterInvalidationTrackingServices, TrackingBitmap};
use layerize_commit::{
    geometry::Rect,
    paint::CpuPaintRecord,
    runtime::{
        main_paint_config::PaintFeatureValues,
        paint::{PaintConfigurationError, SkiaPaintDiagnostics, SkiaPaintPlatform},
        paint_services::MainLayerServices,
    },
};
use paint_chunk_conversion::{
    paint_chunks_to_cc_layer::{ConversionFeatures, ConversionServices},
    property_nodes::GeometryMapperContext,
};
use std::sync::Arc;

pub struct MainPaintServices {
    cc: Arc<MainLayerServices>,
    mapper: Arc<GeometryMapperContext>,
    tracking: Arc<dyn RasterInvalidationTrackingServices>,
}
impl MainPaintServices {
    pub fn new(
        cc: Arc<MainLayerServices>,
        tracking: Arc<dyn RasterInvalidationTrackingServices>,
    ) -> Self {
        Self {
            mapper: Arc::new(GeometryMapperContext::new(
                cc.features.singular_transform_fix,
            )),
            tracking,
            cc,
        }
    }
    /// The raster-diagnostics service RasterInvalidator hands to the
    /// RasterInvalidationTracking it creates (raster_invalidator.cc:26-37).
    pub fn RasterTrackingServices(&self) -> &Arc<dyn RasterInvalidationTrackingServices> {
        &self.tracking
    }
    /// The services PaintChunksToCcLayer's drawing half
    /// (`paint_chunk_conversion`) runs on: this GeometryMapper context, the
    /// cc/paint value capability and the RasterInducingScroll switch.
    pub fn ConversionServices(&self) -> ConversionServices<'_> {
        ConversionServices::new(
            &self.mapper,
            self.cc.PaintValues(),
            ConversionFeatures {
                raster_inducing_scroll: self.cc.features.raster_inducing_scroll,
            },
        )
    }
    /// The cc main layer services the LayerContext lends and the commit
    /// lease carries to FinishCommit's TreeSynchronizer trace.
    pub fn CcServices(&self) -> &Arc<MainLayerServices> {
        &self.cc
    }
    pub fn GeometryMapper(&self) -> &Arc<GeometryMapperContext> {
        &self.mapper
    }
}
impl std::ops::Deref for MainPaintServices {
    type Target = MainLayerServices;
    fn deref(&self) -> &MainLayerServices {
        &self.cc
    }
}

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
    let platform = SkiaPaintPlatform::Create(
        diagnostics,
        features.opaque_solid_color_layers_only,
        allocator,
    )?;
    Ok(super::MainPaintEngine::default().Bind(features, platform))
}

/// Keep recording, diagnostics and PAC on one cc platform per attachment.
pub fn BindMainPaintServices(cc: MainLayerServices) -> MainPaintServices {
    let tracking = Arc::new(PlatformRasterInvalidationTracking {
        platform: cc.Platform().clone(),
    });
    MainPaintServices::new(Arc::new(cc), tracking)
}
