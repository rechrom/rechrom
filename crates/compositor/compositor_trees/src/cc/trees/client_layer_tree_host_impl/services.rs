//! The client-only commit lifecycle's narrow external values/capabilities.
//! No callback can dereference an owner; worker completions return typed values
//! and are applied by the Engine to the current resident client host.
use crate::cc::trees::layer_tree_host_impl::services::HostImplContext;
use crate::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use crate::cc::trees::layer_tree_impl::services::LayerTreeId;

// Kept: engine service injected by the compositor facade (the RAII scope its
// ClientResourceProvider backend returns; cc::ClientResourceProvider::
// ScopedBatchResourcesRelease).
pub trait ClientBatchResourceRelease {}
pub trait ClientHostCapabilities {
    fn ClientFirstContentfulPaintReceived(&self, sorter: &crate::runtime::host_owners::FrameSorter) -> bool;
    fn ClientOnFirstContentfulPaintReceived(&mut self, sorter: &mut crate::runtime::host_owners::FrameSorter);
    fn ClientScopedBatchResourceRelease(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
    ) -> Box<dyn ClientBatchResourceRelease>;
    fn ClientHandleRemovedScrollAnimatingElements(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        commits_to_active: bool,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    );
    fn ClientVerboseLog(&self, message: &str);
    fn TracePendingTreeWaiting(
        &self,
        pending: LayerTreeId,
        active_lsid: &compositor_values::surface_id::LocalSurfaceId,
    );
    fn ClientInvalidateFrameSink(&mut self, sink: HostImplFrameSinkId, needs_redraw: bool);
    fn ClientHistogramBoolean(&self, name: &'static str, value: bool);
}
/// The client host lends the same injected services, which also carry the
/// client and worklet capabilities.
pub struct ClientHostContext<'a> {
    pub services: &'a mut crate::runtime::host_services::CpuHostServices,
}
impl ClientHostContext<'_> {
    pub fn Base(&mut self) -> HostImplContext<'_> {
        HostImplContext {
            services: self.services,
        }
    }
}

use compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageIdFlatSet;
use std::{collections::BTreeMap, sync::Arc};
// External cc/paint job values. Inputs/records retain their actual producer
// allocations; this is the native worklet dispatch/result payload, not a tree.
pub struct PaintWorkletJob {
    pub layer_id: i32,
    pub input: Arc<crate::runtime::paint::CpuWorkletInput>,
    pub animated_property_values: BTreeMap<crate::runtime::paint::WorkletPropertyKey, crate::runtime::paint::WorkletPropertyValue>,
    pub output: Option<crate::runtime::paint::CpuPaintRecord<crate::runtime::skia::SkRegion>>,
}
pub type PaintWorkletJobMap = BTreeMap<u64, Vec<PaintWorkletJob>>;
#[derive(Clone, Copy)]
pub enum ClientSequence {
    RAF,
    CanvasAnimation,
    JSAnimation,
    MainThreadAnimation,
    SETMainThreadAnimation,
}
pub use layerize_commit::mutator_host::TrackedAnimationSequenceInfo;

/// A benchmark call can borrow every actual resource it reads without lending
/// the controller that is executing the callback. The source owner is never
/// retained or made available through a reverse-reference capability.
pub struct BenchmarkContext<'a> {
    pub owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
    pub active: &'a mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    pub pending: Option<&'a mut crate::cc::trees::layer_tree_impl::LayerTreeImpl>,
    pub recycle: Option<&'a mut crate::cc::trees::layer_tree_impl::LayerTreeImpl>,
    pub settings: &'a crate::cc::trees::layer_tree_settings::LayerTreeSettings,
    pub raster_caps: &'a crate::cc::trees::raster_capabilities::RasterCapabilities,
    pub task_provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
    pub services: &'a mut crate::runtime::host_services::CpuHostServices,
}
impl compositor_values::micro_benchmark_impl::MicroBenchmarkHost
    for BenchmarkContext<'_>
{
}
impl compositor_scheduler::micro_benchmark::HostHandle for BenchmarkContext<'_> {
    fn IsNull(&self) -> bool {
        self.owner.0 == 0
    }
}
// Keep worklet-specific capabilities separate from the base Host services. They
// contain only independent external controller/value/painter operations.
pub trait ClientWorkletCapabilities
{
    fn ClientTraceCommitComplete(&self, trace: compositor_tree::commit_types::BeginMainFrameTraceId);
    fn ClientScrollingThreadIsRaster(&self, trackers: &crate::runtime::host_metrics::FrameSequenceTrackers) -> bool;
    fn ClientCurrentFrameHadRAF(&self, mutator: &crate::runtime::input::MutatorHost) -> bool;
    fn ClientMutatorHasViewTransition(&self, mutator: &crate::runtime::input::MutatorHost) -> bool;
    fn ClientTakePendingTrackerInfos(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    ) -> Vec<TrackedAnimationSequenceInfo>;
    fn ClientStartSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        sequence: ClientSequence,
    );
    fn ClientStartCustomSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        id: usize,
    );
    fn ClientStopCustomSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        id: usize,
    );
    fn ClientTakeImagesToInvalidate(
        &mut self,
        tracker: compositor_tile::tile_manager_services::CheckerImageTrackerId,
    ) -> PaintImageIdFlatSet;
    fn ClientHasOngoingWorkletDispatch(&self, painter: &crate::runtime::host_owners::PaintWorkletLayerPainter) -> bool;
    fn ClientNotifyPaintWorkletStateChange(
        &mut self,
        delegate: crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
        state: crate::cc::scheduler::scheduler_state_machine::PaintWorkletState,
    );
    /// A synchronous backend returns its completion here. An async backend
    /// emits the same typed completion to Engine, tagged only with weak owner
    /// identity; it cannot call the host or retain its call-scoped context.
    fn ClientDispatchWorklets(
        &mut self,
        painter: &mut crate::runtime::host_owners::PaintWorkletLayerPainter,
        jobs: PaintWorkletJobMap,
        owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
    ) -> Option<PaintWorkletJobMap>;
}
