//! One aggregation session. SubmitFrame transfers ownership, Aggregate
//! lends the renderer one transaction, and DidDraw consumes its receipt.
use crate::{
    adapter::{PresentedSurfaceFrame, SwapId},
    embedder::*,
};
use base_containers::{FlatMap, FlatSet};
use surface_data::{CoreId, RuntimeIdFromCore};
use viz_common::surfaces::{
    SurfaceId as RuntimeSurfaceIdValue, SurfaceRange as RuntimeSurfaceRangeValue,
};

// Kept: display embedder service, impl in viz.
pub trait IVizEngine: 'static {
    fn SubmitFrame(
        &mut self,
        id: SurfaceId,
        frame: CompositorFrame,
    ) -> Result<FrameSubmission, VizError>;
    fn SetRootSurface(&mut self, id: SurfaceId);
    fn Aggregate(
        &mut self,
        output: DeviceRect,
        placements: &[SurfacePlacement],
    ) -> Result<VizOutput, VizError>;
    fn AggregateForCopy(
        &self,
        surface_id: SurfaceId,
        destination: DeviceRect,
    ) -> Result<VizOutput, VizError>;
    fn AggregateWithDisplayRoot(
        &mut self,
        output: DeviceRect,
        placements: &[SurfacePlacement],
        display_root: &DisplayRootFrame,
    ) -> Result<VizOutput, VizError>;
    fn PresentationFrames(&self, output: &VizOutput) -> Vec<PresentedSurfaceFrame>;
    fn DidDraw(&mut self, output: VizOutput);
    fn DestroySurface(&mut self, id: SurfaceId) -> Option<Vec<RasterReturnedResource>>;
    fn HasActiveFrame(&self, id: SurfaceId) -> bool;
    fn CanDrawAndSwap(&self) -> bool;
    fn DidSubmitSwap(&mut self, id: SwapId) -> Result<(), VizError>;
    fn DidReceiveSwapAck(&mut self, id: SwapId) -> bool;
}

pub struct VizEngine {
    surfaces: Box<dyn ISurfaceEngine>,
    aggregator: Box<dyn ISurfaceAggregationEngine>,
    ids: FlatMap<SurfaceId, CoreSurfaceId>,
    pending_swaps: FlatSet<SwapId>,
    max_pending_swaps: usize,
}

impl Default for VizEngine {
    fn default() -> Self {
        Self::new(
            Box::new(SurfaceEngine::default()),
            Box::new(SurfaceAggregationEngine::default()),
        )
    }
}

impl VizEngine {
    pub fn new(
        surfaces: Box<dyn ISurfaceEngine>,
        aggregator: Box<dyn ISurfaceAggregationEngine>,
    ) -> Self {
        Self {
            surfaces,
            aggregator,
            ids: FlatMap::new(),
            pending_swaps: FlatSet::new(),
            max_pending_swaps: 1,
        }
    }

    /// Returns the compositor identity a parent SurfaceDrawQuad must carry for
    /// a child submitted under `id`; embedders must not duplicate Viz's private
    /// CoreSurfaceId construction.
    pub fn RuntimeSurfaceId(id: SurfaceId) -> RuntimeSurfaceIdValue {
        RuntimeIdFromCore(CoreId(id))
    }

    pub fn RuntimeSurfaceRange(id: SurfaceId) -> RuntimeSurfaceRangeValue {
        RuntimeSurfaceRangeValue {
            start: None,
            end: Self::RuntimeSurfaceId(id),
        }
    }
}

impl IVizEngine for VizEngine {
    fn SubmitFrame(
        &mut self,
        id: SurfaceId,
        frame: CompositorFrame,
    ) -> Result<FrameSubmission, VizError> {
        if id.0 == 0 {
            return Err(VizError::InvalidSurface);
        }
        // compositor_frame_mojom_traits.cc:22-30: deserialization rejects an
        // empty pass list. Duplicate pass ids, missing resources and pass
        // references are checked at aggregation, where the frame is marked
        // invalid and its surface skipped
        // (ResolvedFrameData::UpdateForAggregation, resolved_frame_data.cc:
        // 167-275), never failing the display.
        if frame.render_pass_list.is_empty() {
            return Err(VizError::MissingRenderPass);
        }
        let core = *self.ids.get_or_insert_with(id, || CoreId(id));
        self.surfaces.SubmitFrame(core, frame)
    }

    fn SetRootSurface(&mut self, id: SurfaceId) {
        self.surfaces.SetRootSurface(self.ids[&id]);
    }

    fn Aggregate(
        &mut self,
        output: DeviceRect,
        placements: &[SurfacePlacement],
    ) -> Result<VizOutput, VizError> {
        self.aggregator.Aggregate(AggregationRequest {
            surfaces: self.surfaces.as_ref(),
            ids: &self.ids,
            output,
            placements,
            display_root: None,
        })
    }

    fn AggregateForCopy(
        &self,
        surface_id: SurfaceId,
        destination: DeviceRect,
    ) -> Result<VizOutput, VizError> {
        self.aggregator.AggregateForCopy(AggregationRequest {
            surfaces: self.surfaces.as_ref(),
            ids: &self.ids,
            output: destination,
            placements: &[SurfacePlacement {
                surface_id,
                destination,
            }],
            display_root: None,
        })
    }

    fn AggregateWithDisplayRoot(
        &mut self,
        output: DeviceRect,
        placements: &[SurfacePlacement],
        display_root: &DisplayRootFrame,
    ) -> Result<VizOutput, VizError> {
        self.aggregator.Aggregate(AggregationRequest {
            surfaces: self.surfaces.as_ref(),
            ids: &self.ids,
            output,
            placements,
            display_root: Some(display_root),
        })
    }

    fn PresentationFrames(&self, output: &VizOutput) -> Vec<PresentedSurfaceFrame> {
        output
            .submissions()
            .iter()
            .filter_map(|(id, submission)| {
                let core = self.ids.get(id)?;
                let active = self.surfaces.ActiveFrame(*core)?;
                if active.submission != *submission {
                    return None;
                }
                Some(PresentedSurfaceFrame {
                    surface_id: *id,
                    submission: *submission,
                    frame_token: active.frame.metadata.frame_token,
                    frame_id: active.frame.metadata.begin_frame_ack.frame_id,
                })
            })
            .collect()
    }
    fn DidDraw(&mut self, output: VizOutput) {
        // The renderer may return an older receipt after a newer submission.
        for &(id, submission) in output.submissions() {
            let Some(&core) = self.ids.get(&id) else {
                continue;
            };
            if self
                .surfaces
                .ActiveFrame(core)
                .is_some_and(|frame| frame.submission == submission)
            {
                self.surfaces.MarkAsDrawn(core);
            }
        }
    }

    fn DestroySurface(&mut self, id: SurfaceId) -> Option<Vec<RasterReturnedResource>> {
        let core = self.ids.remove(&id)?;
        let retired = self.surfaces.DestroySurface(core)?;
        self.aggregator.OnSurfaceDestroyed(core);
        Some(retired)
    }

    fn HasActiveFrame(&self, id: SurfaceId) -> bool {
        self.ids
            .get(&id)
            .is_some_and(|id| self.surfaces.ActiveFrame(*id).is_some())
    }

    fn CanDrawAndSwap(&self) -> bool {
        self.pending_swaps.len() < self.max_pending_swaps.max(1)
    }
    fn DidSubmitSwap(&mut self, id: SwapId) -> Result<(), VizError> {
        if !self.pending_swaps.insert(id) {
            Err(VizError::DuplicateSwap)
        } else {
            Ok(())
        }
    }
    fn DidReceiveSwapAck(&mut self, id: SwapId) -> bool {
        self.pending_swaps.remove(&id)
    }
}
