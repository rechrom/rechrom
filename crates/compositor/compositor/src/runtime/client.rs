//! Native values consumed by the canonical ClientLayerTreeHostImpl. No commit,
//! tree lifetime, animation or resource-release policy is implemented here.
use super::{
    engine_factory::FactoryCapabilities,
    host_owners::{ClientResourceProvider, FrameSorter},
};
use layerize_commit::mutator_host::AnimationMutationTarget;
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::ClientBatchResourceRelease;
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::ClientHostCapabilities;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeHostId;
use compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeId;
use std::sync::Arc;
pub(crate) struct ClientServices {
    capabilities: Arc<FactoryCapabilities>,
}
impl ClientServices {
    pub(crate) fn new(capabilities: Arc<FactoryCapabilities>) -> Self {
        Self { capabilities }
    }
}
impl ClientHostCapabilities for ClientServices {
    fn ClientFirstContentfulPaintReceived(&self, sorter: &FrameSorter) -> bool {
        sorter.FirstContentfulPaintReceived()
    }
    fn ClientOnFirstContentfulPaintReceived(&mut self, sorter: &mut FrameSorter) {
        sorter.OnFirstContentfulPaintReceived();
    }
    fn ClientScopedBatchResourceRelease(
        &mut self,
        provider: &mut ClientResourceProvider,
    ) -> Box<dyn ClientBatchResourceRelease> {
        // Source: components/viz/common/features.cc:357. The pinned CPU feature
        // configuration has no override for the disabled-by-default batch feature.
        provider.0.CreateScopedBatchResourcesRelease(false)
    }
    fn ClientHandleRemovedScrollAnimatingElements(
        &mut self,
        owner: LayerTreeHostId,
        active: bool,
        target: &mut dyn AnimationMutationTarget,
    ) {
        assert_eq!(owner, target.AnimationHostOwner());
        self.capabilities
            .animations
            .HandleRemovedScrollAnimatingElements(active, target);
    }
    fn ClientVerboseLog(&self, message: &str) {
        self.capabilities.events.Emit("cc", message.into());
    }
    fn TracePendingTreeWaiting(&self, pending: LayerTreeId, active: &super::types::LocalSurfaceId) {
        self.capabilities.events.Emit(
            "cc",
            format!("pending tree {pending:?} waiting; active surface {active:?}"),
        );
    }
    fn ClientInvalidateFrameSink(&mut self, sink: HostImplFrameSinkId, _needs_redraw: bool) {
        assert_eq!(
            sink,
            self.capabilities
                .frame_sink
                .lock()
                .expect("native frame sink")
                .id()
        );
        // Source: cc/trees/layer_tree_frame_sink.h:116. The production CPU output
        // sink inherits this empty base hook; it is not the source redraw request.
    }
    fn ClientHistogramBoolean(&self, name: &'static str, value: bool) {
        self.capabilities
            .events
            .HistogramCount(name, if value { 1.0 } else { 0.0 });
    }
}

use super::{
    host_metrics::FrameSequenceTrackers,
    host_owners::PaintWorkletLayerPainter,
    input::{MutatorHost, SmoothEffectDrivingThread},
};
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::ClientSequence;
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::ClientWorkletCapabilities;
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap;
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::TrackedAnimationSequenceInfo;
pub(crate) struct ClientWorkletServices {
    capabilities: Arc<FactoryCapabilities>,
}
impl ClientWorkletServices {
    pub(crate) fn new(capabilities: Arc<FactoryCapabilities>) -> Self {
        Self { capabilities }
    }
    fn CheckMutator(&self, mutator: &MutatorHost) {
        assert_eq!(
            mutator.0.identity(),
            self.capabilities.animations.identity()
        );
    }
}
impl ClientWorkletCapabilities for ClientWorkletServices {
    fn ClientTraceCommitComplete(
        &self,
        trace: compositor_tree::commit_types::BeginMainFrameTraceId,
    ) {
        self.capabilities
            .events
            .Emit("cc", format!("commit complete trace={trace:?}"));
    }
    fn ClientScrollingThreadIsRaster(
        &self,
        trackers: &FrameSequenceTrackers,
    ) -> bool {
        trackers.0.GetScrollingThread() == SmoothEffectDrivingThread::kRaster
    }
    fn ClientCurrentFrameHadRAF(&self, mutator: &MutatorHost) -> bool {
        self.CheckMutator(mutator);
        self.capabilities.animations.CurrentFrameHadRAF()
    }
    fn ClientMutatorHasViewTransition(&self, mutator: &MutatorHost) -> bool {
        self.CheckMutator(mutator);
        self.capabilities.animations.HasViewTransition()
    }
    fn ClientTakePendingTrackerInfos(
        &mut self,
        mutator: &mut MutatorHost,
    ) -> Vec<TrackedAnimationSequenceInfo> {
        self.CheckMutator(mutator);
        self.capabilities
            .animations
            .TakePendingCompositorMetricsTrackerInfos()
    }
    fn ClientStartSequence(
        &mut self,
        trackers: &mut FrameSequenceTrackers,
        sequence: ClientSequence,
    ) {
        trackers.0.StartMainSequence(sequence);
    }
    fn ClientStartCustomSequence(
        &mut self,
        trackers: &mut FrameSequenceTrackers,
        id: usize,
    ) {
        trackers.0.StartCustomSequence(id);
    }
    fn ClientStopCustomSequence(
        &mut self,
        trackers: &mut FrameSequenceTrackers,
        id: usize,
    ) {
        trackers.0.StopCustomSequence(id);
    }
    fn ClientTakeImagesToInvalidate(
        &mut self,
        tracker: compositor_tile::tile_manager_services::CheckerImageTrackerId,
    ) -> compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageIdFlatSet {
        self.capabilities
            .tile_execution
            .lock()
            .expect("tile execution")
            .images
            .CheckerImageTracker(tracker)
            .TakeImagesToInvalidateOnSyncTree()
            .iter()
            .copied()
            .collect()
    }
    fn ClientHasOngoingWorkletDispatch(&self, painter: &PaintWorkletLayerPainter) -> bool {
        painter.HasOngoingDispatch()
    }
    fn ClientNotifyPaintWorkletStateChange(
        &mut self,
        delegate: compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
        state: crate::cc::scheduler::scheduler_state_machine::PaintWorkletState,
    ) {
        self.capabilities
            .commands
            .Push(super::execution::EngineTask::PaintWorkletState { delegate, state });
    }
    fn ClientDispatchWorklets(
        &mut self,
        painter: &mut PaintWorkletLayerPainter,
        jobs: PaintWorkletJobMap,
        owner: compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplWeak,
    ) -> Option<PaintWorkletJobMap> {
        painter.DispatchWorklets(jobs, owner)
    }
}
