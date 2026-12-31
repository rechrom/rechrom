#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Display-local surface submission, aggregation and scheduling.
pub mod adapter;
pub mod common;
pub mod engine;
pub mod service;
#[cfg(test)]
mod tests;

pub use display_scheduler::{
    BeginFrameId, DisplayScheduler, DisplaySchedulerEngine, FrameDeadlines, FrameTiming,
    IDisplaySchedulerEngine, PendingSwapParams, ScheduledFrame,
};
pub use engine::{IVizEngine, VizEngine};

/// Select only direct children. Nested choices stay with their local parent.
pub mod embedder {
    pub use crate::adapter::{
        DeviceRect, DisplayRootFrame, FrameSubmission, SurfaceId, SurfacePlacement, VizError,
        VizOutput,
    };
    pub use aggregator::{
        AggregationRequest, FrameResolutionEngine, IFrameResolutionEngine,
        ISurfaceAggregationEngine, ResolvedFrameData, SurfaceAggregationEngine,
    };
    pub use surface_data::{
        CoreSurfaceId, FrameData, FrameValidationError, SurfaceRange, SurfaceSource,
    };
    pub use surface_store::{
        DisplayDamageEngine, IDisplayDamageEngine, ISurfaceEngine, SurfaceBeginFrameState,
        SurfaceDamageState, SurfaceEngine,
    };
    pub use viz_common::{
        draw_quad::RenderPassId, returned_resource::RasterReturnedResource, CompositorFrame,
    };
}
