//! ResolvedFrameData::UpdateForAggregation (resolved_frame_data.cc:153-300).
use crate::frame::ResolvedFrameData;
use surface_data::{CoreSurfaceId, FrameData, FrameValidationError};

/// Borrows the original frame once per Surface in an aggregation. A failure
/// skips that Surface for the entire walk, including pass copying.
// Kept: ResolvedFrameData embedder service, impl in frame_resolution.
pub trait IFrameResolutionEngine {
    fn Resolve<'a>(
        &self,
        id: CoreSurfaceId,
        frame: &'a FrameData,
        previous_index: u32,
        previous_root: Option<u64>,
    ) -> Result<ResolvedFrameData<'a>, FrameValidationError>;
}

#[derive(Default)]
pub struct FrameResolutionEngine;

impl IFrameResolutionEngine for FrameResolutionEngine {
    fn Resolve<'a>(
        &self,
        id: CoreSurfaceId,
        frame: &'a FrameData,
        previous_index: u32,
        previous_root: Option<u64>,
    ) -> Result<ResolvedFrameData<'a>, FrameValidationError> {
        ResolvedFrameData::new_with_previous(id, frame, previous_index, previous_root)
    }
}
