//! One aggregation session. SubmitFrame transfers ownership, Aggregate
//! lends the renderer one transaction, and DidDraw consumes its receipt.
use super::VizEngine as NativeVizEngine;
use super::*;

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

impl IVizEngine for NativeVizEngine {
    #[inline]
    fn SubmitFrame(
        &mut self,
        id: SurfaceId,
        frame: CompositorFrame,
    ) -> Result<FrameSubmission, VizError> {
        NativeVizEngine::SubmitFrame(self, id, frame)
    }
    #[inline]
    fn SetRootSurface(&mut self, id: SurfaceId) {
        NativeVizEngine::SetRootSurface(self, id)
    }
    #[inline]
    fn Aggregate(
        &mut self,
        output: DeviceRect,
        placements: &[SurfacePlacement],
    ) -> Result<VizOutput, VizError> {
        NativeVizEngine::Aggregate(self, output, placements)
    }
    #[inline]
    fn AggregateForCopy(
        &self,
        surface_id: SurfaceId,
        destination: DeviceRect,
    ) -> Result<VizOutput, VizError> {
        NativeVizEngine::AggregateForCopy(self, surface_id, destination)
    }
    #[inline]
    fn AggregateWithDisplayRoot(
        &mut self,
        output: DeviceRect,
        placements: &[SurfacePlacement],
        display_root: &DisplayRootFrame,
    ) -> Result<VizOutput, VizError> {
        NativeVizEngine::AggregateWithDisplayRoot(self, output, placements, display_root)
    }
    #[inline]
    fn PresentationFrames(&self, output: &VizOutput) -> Vec<PresentedSurfaceFrame> {
        NativeVizEngine::PresentationFrames(self, output)
    }
    #[inline]
    fn DidDraw(&mut self, output: VizOutput) {
        NativeVizEngine::DidDraw(self, output)
    }
    #[inline]
    fn DestroySurface(&mut self, id: SurfaceId) -> Option<Vec<RasterReturnedResource>> {
        NativeVizEngine::DestroySurface(self, id)
    }
    #[inline]
    fn HasActiveFrame(&self, id: SurfaceId) -> bool {
        NativeVizEngine::HasActiveFrame(self, id)
    }
    #[inline]
    fn CanDrawAndSwap(&self) -> bool {
        NativeVizEngine::CanDrawAndSwap(self)
    }
    #[inline]
    fn DidSubmitSwap(&mut self, id: SwapId) -> Result<(), VizError> {
        NativeVizEngine::DidSubmitSwap(self, id)
    }
    #[inline]
    fn DidReceiveSwapAck(&mut self, id: SwapId) -> bool {
        NativeVizEngine::DidReceiveSwapAck(self, id)
    }
}
