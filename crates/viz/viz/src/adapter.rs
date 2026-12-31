//! The display command and output types shared with the browser and renderer.
pub use crate::{engine, VizEngine};
pub use aggregator::{
    AggregatedFrame, AggregatedRenderPass, Color4f, DeviceRect, DisplayResource, DisplayRootFrame,
    DisplayRootSolidColorQuad, RootPresentation, SharedQuadState, SurfacePlacement, Transform,
    VizOutput,
};
pub use surface_data::{FrameSubmission, SurfaceId, VizError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SwapId(pub u64);

/// The exact source frame named by an aggregation draw receipt. Native
/// presentation feedback must use this identity, not the latest submission.
#[derive(Clone, Copy, Debug)]
pub struct PresentedSurfaceFrame {
    pub surface_id: SurfaceId,
    pub submission: u64,
    pub frame_token: u32,
    pub frame_id: viz_common::begin_frame::BeginFrameId,
}
