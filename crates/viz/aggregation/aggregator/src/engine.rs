//! SurfaceAggregator::Aggregate (surface_aggregator.cc:2147-2300).
use crate::{
    aggregate::SurfaceAggregator, DeviceRect, DisplayRootFrame, SurfacePlacement, VizOutput,
};
use base_containers::FlatMap;
use frame_resolution::{FrameResolutionEngine, IFrameResolutionEngine};
use surface_data::{CoreSurfaceId, SurfaceId, SurfaceSource, VizError};

/// All references expire when aggregation returns. The output owns its leases.
pub struct AggregationRequest<'a> {
    pub surfaces: &'a dyn SurfaceSource,
    pub ids: &'a FlatMap<SurfaceId, CoreSurfaceId>,
    pub output: DeviceRect,
    pub placements: &'a [SurfacePlacement],
    pub display_root: Option<&'a DisplayRootFrame>,
}

// Kept: SurfaceAggregator embedder service, impl in aggregator.
pub trait ISurfaceAggregationEngine {
    fn Aggregate(&mut self, request: AggregationRequest<'_>) -> Result<VizOutput, VizError>;
    /// Leave display history, presentation receipts and pending damage untouched.
    fn AggregateForCopy(&self, request: AggregationRequest<'_>) -> Result<VizOutput, VizError>;
    /// Release this producer's retained pass and resource mappings before ID reuse.
    fn OnSurfaceDestroyed(&mut self, id: CoreSurfaceId);
}

pub struct SurfaceAggregationEngine {
    resolver: Box<dyn IFrameResolutionEngine>,
    display: SurfaceAggregator,
}

impl SurfaceAggregationEngine {
    pub fn new(resolver: Box<dyn IFrameResolutionEngine>) -> Self {
        Self {
            resolver,
            display: SurfaceAggregator::new(),
        }
    }
}

impl Default for SurfaceAggregationEngine {
    fn default() -> Self {
        Self::new(Box::new(FrameResolutionEngine))
    }
}

impl ISurfaceAggregationEngine for SurfaceAggregationEngine {
    fn Aggregate(&mut self, request: AggregationRequest<'_>) -> Result<VizOutput, VizError> {
        self.display.Aggregate(self.resolver.as_ref(), request)
    }

    fn AggregateForCopy(&self, request: AggregationRequest<'_>) -> Result<VizOutput, VizError> {
        // A copy has a fresh pass/resource namespace and uses the selected resolver.
        SurfaceAggregator::new().Aggregate(self.resolver.as_ref(), request)
    }

    fn OnSurfaceDestroyed(&mut self, id: CoreSurfaceId) {
        self.display.OnSurfaceDestroyed(id);
    }
}
