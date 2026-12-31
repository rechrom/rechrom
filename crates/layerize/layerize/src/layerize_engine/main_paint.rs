//! The main thread selects a paint backend once. Each attachment gets its
//! own mapper and diagnostics. Only the cc values travel to ProxyImpl.
use super::assembly::{
    CpuPaintRecord, CpuPaintValueServices, MainLayerServices, MainPaintServices, PaintArtifact,
    PaintConfigurationError, PaintFeatureValues, SkiaPaintDiagnostics,
};
use crate::{
    runtime::paint::{
        BindMainPaintServices, NewMainPaintServicesIn, PaintChunkSubset, PropertyTreeState,
        SkiaPaintPlatform,
    },
    third_party::blink::renderer::platform::graphics::compositing::paint_chunks_to_cc_layer,
};
use paint::artifact::paint_property_tree::PropertyTreeState as SourcePropertyTreeState;
use std::sync::Arc;

pub struct MainPaintInit {
    pub features: PaintFeatureValues,
    pub diagnostics: SkiaPaintDiagnostics,
    pub allocator: memory_allocator::MemoryAllocator,
}

impl MainPaintInit {
    /// Bind an existing cc value owner without creating a second backend.
    /// A custom owner supplies its own PaintOpAllocator and document cache.
    pub fn BindPaintValues(
        self,
        values: Arc<dyn CpuPaintValueServices>,
    ) -> Result<Arc<MainPaintServices>, PaintConfigurationError> {
        if self.features.paint_under_invalidation_checking {
            return Err(PaintConfigurationError::UnderInvalidationRasterBackendRequired);
        }
        let platform = SkiaPaintPlatform::new(self.diagnostics, values)?;
        Ok(Arc::new(BindMainPaintServices(MainLayerServices::new(
            self.features,
            platform,
        ))))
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

pub struct MainPaintEngine;

impl IMainPaintEngine for MainPaintEngine {
    fn CreatePaintServices(
        &self,
        init: MainPaintInit,
    ) -> Result<Arc<MainPaintServices>, PaintConfigurationError> {
        NewMainPaintServicesIn(init.features, init.diagnostics, init.allocator).map(Arc::new)
    }

    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        services: &MainPaintServices,
        artifact: Arc<PaintArtifact>,
        state: &SourcePropertyTreeState,
    ) -> CpuPaintRecord {
        let chunks = PaintChunkSubset::from_artifact(artifact);
        let state = PropertyTreeState::from_source(state);
        paint_chunks_to_cc_layer::Convert(&chunks, &state, None, services)
    }
}
