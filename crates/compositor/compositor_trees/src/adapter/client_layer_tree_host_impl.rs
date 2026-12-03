//! The client-only commit lifecycle's narrow external values/capabilities.
//! No callback can dereference an owner; worker completions return typed values
//! and are applied by the Engine to the current resident client host.
use super::layer_tree_host_impl::{
    HostImplContext, HostImplFrameSinkId, HostImplServices, };
use super::layer_tree_impl::{LayerTreeId};

pub trait ClientBatchResourceRelease {}
pub trait ClientHostCapabilities {
    fn ClientFirstContentfulPaintReceived(&self, sorter: &crate::runtime::owner_types::FrameSorter) -> bool;
    fn ClientOnFirstContentfulPaintReceived(&mut self, sorter: &mut crate::runtime::owner_types::FrameSorter);
    fn ClientScopedBatchResourceRelease(
        &mut self,
        provider: &mut crate::runtime::owner_types::ClientResourceProvider,
    ) -> Box<dyn ClientBatchResourceRelease>;
    fn ClientHandleRemovedScrollAnimatingElements(
        &mut self,
        owner: super::layer_tree_impl::LayerTreeHostId,
        commits_to_active: bool,
        target: &mut dyn super::animation_host::AnimationMutationTarget,
    );
    fn ClientVerboseLog(&self, message: &str);
    fn TracePendingTreeWaiting(
        &self,
        pending: LayerTreeId,
        active_lsid: &crate::runtime::owner_types::LocalSurfaceId,
    );
    fn ClientInvalidateFrameSink(&mut self, sink: HostImplFrameSinkId, needs_redraw: bool);
    fn ClientHistogramBoolean(&self, name: &'static str, value: bool);
}
pub trait ClientHostServices:
    HostImplServices + ClientHostCapabilities + ClientWorkletCapabilities
{
}
impl<T: HostImplServices + ClientHostCapabilities + ClientWorkletCapabilities,
    > ClientHostServices for T
{
}
pub struct ClientHostContext<'a> {
    pub services: &'a mut dyn ClientHostServices,
}
impl ClientHostContext<'_> {
    pub fn Base(&mut self) -> HostImplContext<'_> {
        HostImplContext {
            services: self.services,
        }
    }
}

use super::{
    image_animation::PaintImageIdFlatSet,
};
use std::{collections::BTreeMap, sync::Arc};
// External cc/paint job values. Inputs/records retain their actual producer
// allocations; this is the native worklet dispatch/result payload, not a tree.
pub struct PaintWorkletJob {
    pub layer_id: i32,
    pub input: Arc<crate::runtime::owner_types::Input>,
    pub animated_property_values: BTreeMap<crate::runtime::owner_types::PropertyKey, crate::runtime::owner_types::PropertyValue>,
    pub output: Option<crate::runtime::owner_types::PaintRecord>,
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
    pub owner: super::layer_tree_impl::LayerTreeHostId,
    pub active: &'a mut super::super::cc::trees::layer_tree_impl::LayerTreeImpl,
    pub pending: Option<&'a mut super::super::cc::trees::layer_tree_impl::LayerTreeImpl>,
    pub recycle: Option<&'a mut super::super::cc::trees::layer_tree_impl::LayerTreeImpl>,
    pub settings: &'a crate::cc::trees::layer_tree_settings::LayerTreeSettings,
    pub raster_caps: &'a crate::cc::trees::raster_capabilities::RasterCapabilities,
    pub task_provider: super::layer_tree_host_impl::HostImplTaskRunnerProviderId,
    pub services: &'a mut dyn HostImplServices,
}
impl compositor_values::micro_benchmark_impl::MicroBenchmarkHost
    for BenchmarkContext<'_>
{
}
impl super::micro_benchmark::HostHandle for BenchmarkContext<'_> {
    fn IsNull(&self) -> bool {
        self.owner.0 == 0
    }
}
// Keep worklet-specific capabilities separate from the base Host services. They
// contain only independent external controller/value/painter operations.
pub trait ClientWorkletCapabilities
{
    fn ClientTraceCommitComplete(&self, trace: crate::adapter::commit_types::BeginMainFrameTraceId);
    fn ClientScrollingThreadIsRaster(&self, trackers: &crate::runtime::host_metrics::FrameSequenceTrackers) -> bool;
    fn ClientCurrentFrameHadRAF(&self, mutator: &crate::runtime::owner_types::MutatorHost) -> bool;
    fn ClientMutatorHasViewTransition(&self, mutator: &crate::runtime::owner_types::MutatorHost) -> bool;
    fn ClientTakePendingTrackerInfos(
        &mut self,
        mutator: &mut crate::runtime::owner_types::MutatorHost,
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
        delegate: super::layer_tree_host_impl::HostImplDelegateId,
        state: crate::cc::scheduler::scheduler_state_machine::PaintWorkletState,
    );
    /// A synchronous backend returns its completion here. An async backend
    /// emits the same typed completion to Engine, tagged only with weak owner
    /// identity; it cannot call the host or retain its call-scoped context.
    fn ClientDispatchWorklets(
        &mut self,
        painter: &mut crate::runtime::host_owners::PaintWorkletLayerPainter,
        jobs: PaintWorkletJobMap,
        owner: super::layer_tree_host_impl::HostImplWeak,
    ) -> Option<PaintWorkletJobMap>;
}
