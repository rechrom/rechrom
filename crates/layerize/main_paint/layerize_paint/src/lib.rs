//! Main-thread recording and conversion. Each attachment owns a mapper
//! and diagnostics. Only the cc values travel to ProxyImpl.
#![allow(non_snake_case)]
mod invalidation;
mod services;
pub use invalidation::{RasterInvalidationTrackingServices, TrackingBitmap};
use layerize_commit::{
    paint::{CpuPaintRecord, CpuPaintValueServices},
    runtime::{
        main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics},
        paint::{PaintConfigurationError, SkiaPaintPlatform},
        paint_services::MainLayerServices,
    },
};
pub use layerize_picture_recording::{
    IPictureRecordingEngine, PictureRecordingEngine, PictureSource,
};
pub use layerize_scrollbar_raster::{
    IScrollbarCanvas, IScrollbarRasterEngine, ScrollbarRasterEngine,
};
use paint::artifact::{
    paint_property_tree::PropertyTreeState as SourcePropertyTreeState, PaintArtifact,
};
use paint_chunk_conversion::property_nodes::{PaintChunkSubset, PropertyTreeState};
pub use services::{
    BindMainPaintServices, MainPaintServices, NewMainPaintServices, NewMainPaintServicesIn,
    PlatformRasterInvalidationTracking,
};
use std::sync::Arc;

pub struct MainPaintInit {
    pub features: PaintFeatureValues,
    pub diagnostics: SkiaPaintDiagnostics,
    pub allocator: memory_allocator::MemoryAllocator,
}

impl MainPaintInit {
    fn Validate(&self) -> Result<(), PaintConfigurationError> {
        if self.features.paint_under_invalidation_checking {
            return Err(PaintConfigurationError::UnderInvalidationRasterBackendRequired);
        }
        Ok(())
    }
}

/// Recording must use the same attachment as PAC and the commit lease.
// Kept: Blink PaintChunksToCcLayer::Convert, paint_chunks_to_cc_layer.cc:1240-1247.
pub trait IMainPaintEngine {
    fn CreatePaintServices(
        &self,
        init: MainPaintInit,
    ) -> Result<Arc<MainPaintServices>, PaintConfigurationError>;

    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        services: &MainPaintServices,
        artifact: Arc<PaintArtifact>,
        state: &SourcePropertyTreeState,
    ) -> CpuPaintRecord;
}

pub struct MainPaintEngine {
    pictures: Arc<dyn IPictureRecordingEngine>,
    scrollbars: Arc<dyn IScrollbarRasterEngine>,
}

impl Default for MainPaintEngine {
    fn default() -> Self {
        Self::new(
            Arc::new(PictureRecordingEngine),
            Arc::new(ScrollbarRasterEngine),
        )
    }
}

impl MainPaintEngine {
    pub fn new(
        pictures: Arc<dyn IPictureRecordingEngine>,
        scrollbars: Arc<dyn IScrollbarRasterEngine>,
    ) -> Self {
        Self {
            pictures,
            scrollbars,
        }
    }

    fn Bind(
        &self,
        features: PaintFeatureValues,
        platform: Arc<SkiaPaintPlatform>,
    ) -> MainPaintServices {
        BindMainPaintServices(MainLayerServices::new(
            features,
            platform,
            self.pictures.clone(),
            self.scrollbars.clone(),
        ))
    }

    /// Both recording paths and ProxyImpl must share this owner, including
    /// its PaintOpAllocator and document cache.
    pub fn BindPaintValues(
        &self,
        init: MainPaintInit,
        values: Arc<dyn CpuPaintValueServices>,
    ) -> Result<Arc<MainPaintServices>, PaintConfigurationError> {
        init.Validate()?;
        let platform = SkiaPaintPlatform::new(init.diagnostics, values)?;
        Ok(Arc::new(self.Bind(init.features, platform)))
    }
}

impl IMainPaintEngine for MainPaintEngine {
    fn CreatePaintServices(
        &self,
        init: MainPaintInit,
    ) -> Result<Arc<MainPaintServices>, PaintConfigurationError> {
        init.Validate()?;
        let platform = SkiaPaintPlatform::Create(
            init.diagnostics,
            init.features.opaque_solid_color_layers_only,
            init.allocator,
        )?;
        Ok(Arc::new(self.Bind(init.features, platform)))
    }

    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        services: &MainPaintServices,
        artifact: Arc<PaintArtifact>,
        state: &SourcePropertyTreeState,
    ) -> CpuPaintRecord {
        let chunks = PaintChunkSubset::from_artifact(artifact);
        let state = PropertyTreeState::from_source(state);
        paint_chunk_conversion::paint_chunks_to_cc_layer::Convert(
            &chunks,
            &state,
            None,
            &services.ConversionServices(),
        )
    }
}
