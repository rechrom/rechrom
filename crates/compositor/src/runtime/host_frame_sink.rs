//! Shared native frame-sink callbacks and resource-return transport.
//!
//! Chromium correspondence:
//! - cc/trees/layer_tree_host_impl.cc:4598-4664
//! - components/viz/client/client_resource_provider.cc:275-407
//!
//! The endpoint and provider name the same Page-local allocations used by frame
//! submission. Returned resources are applied directly to that resident table.

use super::{
    client_resources::ResidentPoolRelease,
    execution::{EngineTask, EngineTaskQueue},
    host_lifecycle::HostLifecycle,
    host_owners::{ClientResourceProvider, PoolReleaseClient},
    layer_tree_frame_sink_endpoint::{FrameSinkEndpoint, FrameSinkOperationsHandle},
    pool_services::{RasterPoolConfig, RasterPoolServices},
    services::{EventSink, TaskRunnerServices},
    tile_execution::TileExecution,
};
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostDrawMode;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostFrameSinkAccess;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostFrameSinkCallbackServices;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImageDecodingMode;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplContextProviderId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplDelegateId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplGServices;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplPostedCompositorTask;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplResourceReturnServices;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerServices;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplWeak;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostTargetColorParams;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostUIResourceReleaseClient;
use compositor_values::task_runner::TaskLocation;
use compositor_scheduler::TimeDelta;
use crate::runtime::host_metrics::FrameSequenceTrackers;
use crate::runtime::host_owners::ChildLocalSurfaceIdAllocator;
use crate::runtime::host_owners::LayerContext;
use crate::runtime::host_owners::MutatorEvents;
use crate::runtime::host_owners::RasterContextLock;
use crate::runtime::input::MutatorHost;
use crate::runtime::metadata::FrameTimingDetails;
use crate::runtime::paint::CpuDrawImage;
use crate::runtime::paint::CpuPaintImage;
use crate::runtime::resources::RasterColorSpace;
use crate::runtime::resources::RasterReturnedResource;
use crate::runtime::types::FrameSinkId;
use crate::runtime::types::LocalSurfaceId;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Mutex},
};

pub(crate) struct HostFrameSinkCallbacks {
    endpoint: Arc<Mutex<FrameSinkEndpoint>>,
    lifecycle: Arc<HostLifecycle>,
    task_runners: Arc<TaskRunnerServices>,
    commands: EngineTaskQueue,
}

impl HostFrameSinkCallbacks {
    pub(crate) fn new(
        endpoint: Arc<Mutex<FrameSinkEndpoint>>,
        lifecycle: Arc<HostLifecycle>,
        task_runners: Arc<TaskRunnerServices>,
        commands: EngineTaskQueue,
    ) -> Self {
        Self {
            endpoint,
            lifecycle,
            task_runners,
            commands,
        }
    }

    fn CheckSink(&self, sink: HostImplFrameSinkId) {
        assert_eq!(
            self.endpoint
                .lock()
                .expect("native frame-sink endpoint")
                .id(),
            sink,
            "HostImpl used a different frame-sink endpoint"
        );
    }
}

impl HostImplTaskRunnerServices for HostFrameSinkCallbacks {
    fn MainThreadTaskRunner(&self, provider: HostImplTaskRunnerProviderId) -> HostImplTaskRunnerId {
        self.task_runners.MainThreadTaskRunner(provider)
    }
    fn ImplThreadTaskRunner(&self, provider: HostImplTaskRunnerProviderId) -> HostImplTaskRunnerId {
        self.task_runners.ImplThreadTaskRunner(provider)
    }
    fn HasImplThread(&self, provider: HostImplTaskRunnerProviderId) -> bool {
        self.task_runners.HasImplThread(provider)
    }
}

impl HostImplResourceReturnServices for HostFrameSinkCallbacks {
    fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.CheckSink(sink);
        None
    }
    fn PostDelayedCompositorTask(
        &mut self,
        runner: HostImplTaskRunnerId,
        _location: TaskLocation,
        task: HostImplPostedCompositorTask<FrameTimingDetails>,
        delay: TimeDelta,
    ) {
        let executor = self
            .task_runners
            .Resolve(runner)
            .unwrap_or_else(|| panic!("unknown compositor task runner {}", runner.0))
            .clone();
        let commands = self.commands.clone();
        executor.ExecuteAfter(
            delay,
            Box::new(move || commands.Push(EngineTask::PostedHost(task))),
        )
    }
    fn ReceiveReturnsFromParent(
        &mut self,
        provider: &mut ClientResourceProvider,
        resources: Vec<RasterReturnedResource>,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        client: &mut dyn HostUIResourceReleaseClient,
    ) {
        let mut pool_release = pool.map(ResidentPoolRelease);
        provider.0.ReceiveReturnsFromParent(
            resources,
            pool_release
                .as_mut()
                .map(|release| release as &mut dyn super::host_owners::PoolReleaseClient),
            client,
        )
    }
    fn ResourcePoolReduceResourceUsage(
        &mut self,
        pool: &mut crate::cc::resources::resource_pool::ResourcePool,
    ) {
        pool.ReduceResourceUsage()
    }
    fn ContextHasSupport(&self, _provider: HostImplContextProviderId) -> bool {
        false
    }
    fn ContextSupportFlushPendingWork(&mut self, _provider: HostImplContextProviderId) {
        panic!("CPU compositor has no GPU context support")
    }
}

impl HostFrameSinkCallbackServices for HostFrameSinkCallbacks {
    fn DelegateSetBeginFrameSource(
        &mut self,
        _delegate: compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
        source: Option<&Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
    ) {
        self.lifecycle.SetBeginFrameSource(source)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HostFrameSinkConfig {
    pub send_explicit_decode_requests_immediately: bool,
    pub new_content_per_frame: bool,
    pub pool: RasterPoolConfig,
}

/// The complete HostImpl G facade. Frame-sink and resource operations are real
/// resident owners. Animation entry points that require an actual animation
/// model are forwarded to the same native mutator host and never synthesize a
/// compositor-side animation state.
pub(crate) struct HostFrameSinkServices {
    operations: FrameSinkOperationsHandle,
    callbacks: HostFrameSinkCallbacks,
    lifecycle: Arc<HostLifecycle>,
    events: Arc<dyn EventSink>,
    resources: super::client_resources::RasterClientResources,
    tile_execution: Arc<Mutex<TileExecution>>,
    commands: EngineTaskQueue,
    config: HostFrameSinkConfig,
    timing: Arc<super::scheduler_services::TimingHistory>,
    animations: super::animation_host::AnimationHostOwner,
}

impl HostFrameSinkServices {
    pub(crate) fn new(
        endpoint: Arc<Mutex<FrameSinkEndpoint>>,
        lifecycle: Arc<HostLifecycle>,
        events: Arc<dyn EventSink>,
        resources: super::client_resources::RasterClientResources,
        tile_execution: Arc<Mutex<TileExecution>>,
        task_runners: Arc<TaskRunnerServices>,
        commands: EngineTaskQueue,
        config: HostFrameSinkConfig,
        timing: Arc<super::scheduler_services::TimingHistory>,
        animations: super::animation_host::AnimationHostOwner,
    ) -> Self {
        Self {
            operations: FrameSinkOperationsHandle::new(endpoint.clone()),
            callbacks: HostFrameSinkCallbacks::new(
                endpoint,
                lifecycle.clone(),
                task_runners,
                commands.clone(),
            ),
            lifecycle,
            events,
            resources,
            tile_execution,
            commands,
            config,
            timing,
            animations,
        }
    }
}

impl HostImplTaskRunnerServices for HostFrameSinkServices {
    fn MainThreadTaskRunner(&self, provider: HostImplTaskRunnerProviderId) -> HostImplTaskRunnerId {
        self.callbacks.MainThreadTaskRunner(provider)
    }
    fn ImplThreadTaskRunner(&self, provider: HostImplTaskRunnerProviderId) -> HostImplTaskRunnerId {
        self.callbacks.ImplThreadTaskRunner(provider)
    }
    fn HasImplThread(&self, provider: HostImplTaskRunnerProviderId) -> bool {
        self.callbacks.HasImplThread(provider)
    }
}
impl HostImplResourceReturnServices for HostFrameSinkServices {
    fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.callbacks.FrameSinkContextProvider(sink)
    }
    fn PostDelayedCompositorTask(
        &mut self,
        runner: HostImplTaskRunnerId,
        location: TaskLocation,
        task: HostImplPostedCompositorTask<FrameTimingDetails>,
        delay: TimeDelta,
    ) {
        self.callbacks
            .PostDelayedCompositorTask(runner, location, task, delay)
    }
    fn ReceiveReturnsFromParent(
        &mut self,
        provider: &mut ClientResourceProvider,
        resources: Vec<RasterReturnedResource>,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        client: &mut dyn HostUIResourceReleaseClient,
    ) {
        self.callbacks
            .ReceiveReturnsFromParent(provider, resources, pool, client)
    }
    fn ResourcePoolReduceResourceUsage(
        &mut self,
        pool: &mut crate::cc::resources::resource_pool::ResourcePool,
    ) {
        self.callbacks.ResourcePoolReduceResourceUsage(pool)
    }
    fn ContextHasSupport(&self, provider: HostImplContextProviderId) -> bool {
        self.callbacks.ContextHasSupport(provider)
    }
    fn ContextSupportFlushPendingWork(&mut self, provider: HostImplContextProviderId) {
        self.callbacks.ContextSupportFlushPendingWork(provider)
    }
}
impl HostFrameSinkCallbackServices for HostFrameSinkServices {
    fn DelegateSetBeginFrameSource(
        &mut self,
        delegate: HostImplDelegateId,
        source: Option<&Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
    ) {
        self.callbacks.DelegateSetBeginFrameSource(delegate, source)
    }
}

static NEXT_POOL_ID: AtomicU64 = AtomicU64::new(1);
impl HostImplGServices for HostFrameSinkServices {
    fn MutatorSetLayerTreeMutator(
        &mut self,
        host: &mut MutatorHost,
        mutator: Option<Box<super::host_owners::LayerTreeMutator>>,
    ) {
        host.SetLayerTreeMutator(mutator)
    }
    fn TraceHostImplGEvent(&mut self, category: &'static str, name: &'static str) {
        self.events.Emit(category, name.into())
    }
    fn TraceQueueImageDecode(&mut self, image: &CpuPaintImage, frame_index: usize) {
        use compositor_trees::cc::trees::layer_tree_host_impl::services::HostPaintImage;
        self.events.Emit(
            "compositor.image_decode",
            format!("image={} frame={frame_index}", image.stable_id().0),
        )
    }
    fn CreateDrawImageForDecode(
        &mut self,
        image: &CpuDrawImage,
        scale_adjustment: f32,
        frame_index: usize,
        color: HostTargetColorParams<RasterColorSpace>,
    ) -> CpuDrawImage {
        let mut result = image.clone();
        result.scale = layerize_commit::geometry::Vector2dF::new(
            image.scale.x() * scale_adjustment,
            image.scale.y() * scale_adjustment,
        );
        result.frame_index = frame_index;
        result.target = Some(image.LimitTargetDynamicRange(color));
        result
    }
    fn SendExplicitDecodeRequestsImmediately(&self) -> bool {
        self.config.send_explicit_decode_requests_immediately
    }
    fn DelegateNotifyImageDecodeRequestFinished(
        &mut self,
        _delegate: HostImplDelegateId,
        request_id: i32,
        speculative: bool,
        succeeded: bool,
    ) {
        self.lifecycle
            .ImageDecodeRequestFinished(request_id, speculative, succeeded)
    }
    fn MutatorTakeTimeUpdatedEvents(
        &mut self,
        host: &mut MutatorHost,
        events: Option<&mut MutatorEvents>,
    ) {
        self.CheckAnimationOwner(host);
        self.animations.TakeTimeUpdatedEvents(events)
    }
    fn DelegateClearHistory(&mut self, _delegate: HostImplDelegateId) {
        self.lifecycle.ClearHistory()
    }
    fn DelegateCommitDurationSampleCountForTesting(&self, _delegate: HostImplDelegateId) -> usize {
        // Source: cc/trees/proxy_impl.cc:1078-1080. The scheduler and this
        // endpoint share the very same native timing-history allocation.
        self.timing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .CommitDurationSampleCountForTesting()
    }
    fn ResourcePoolInvalidateResources(
        &mut self,
        pool: &mut crate::cc::resources::resource_pool::ResourcePool,
    ) {
        pool.InvalidateResources()
    }
    fn RasterContextOrderingBarrier(&mut self, _lock: &mut RasterContextLock) {
        panic!("CPU compositor has no raster context ordering barrier")
    }
    fn FrameTrackersClearAll(&mut self, trackers: &mut FrameSequenceTrackers) {
        trackers.0.FrameTrackersClearAll()
    }
    fn FrameSinkAccess(
        &mut self,
        sink: HostImplFrameSinkId,
    ) -> HostFrameSinkAccess<'_> {
        self.callbacks.CheckSink(sink);
        HostFrameSinkAccess {
            sink: &mut self.operations,
            callbacks: &mut self.callbacks,
        }
    }
    fn ResourceProviderReleaseAllExportedResources(
        &mut self,
        provider: &mut ClientResourceProvider,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        lose: bool,
        client: &mut dyn HostUIResourceReleaseClient,
    ) {
        let mut pool_release = pool.map(ResidentPoolRelease);
        provider.0.ReleaseAllExportedResources(
            pool_release
                .as_mut()
                .map(|release| release as &mut dyn PoolReleaseClient),
            lose,
            client,
        )
    }
    fn FrameSinkCreateLayerContext(
        &mut self,
        _sink: HostImplFrameSinkId,
        _target: HostImplWeak,
        _draw_mode: HostDrawMode,
        _settings: &crate::cc::trees::layer_tree_settings::LayerTreeSettings,
    ) -> Box<LayerContext> {
        panic!("TreesInViz layer context is not configured for the CPU compositor")
    }
    fn FrameSinkIdIsValid(&self, id: &FrameSinkId) -> bool {
        id.client_id != 0 && id.sink_id != 0
    }
    fn CreateResourcePool(
        &mut self,
        _provider: &mut ClientResourceProvider,
        context: Option<HostImplContextProviderId>,
        runner: HostImplTaskRunnerId,
        expiration: TimeDelta,
        disallow_non_exact_reuse: bool,
    ) -> Box<crate::cc::resources::resource_pool::ResourcePool> {
        let id = compositor_resource::resource_pool_boundary::ResourcePoolId(
            NEXT_POOL_ID.fetch_add(1, Ordering::Relaxed),
        );
        assert_ne!(id.0, 0, "resource-pool identity exhausted");
        let executor = self
            .callbacks
            .task_runners
            .Resolve(runner)
            .expect("resource-pool runner identity")
            .clone();
        let services = Arc::new(RasterPoolServices::new(
            id,
            self.resources.clone(),
            executor,
            self.commands.clone(),
            self.config.pool,
            self.events.clone(),
        ));
        Box::new(crate::cc::resources::resource_pool::ResourcePool::new(
            id,
            services,
            context.is_some(),
            expiration,
            disallow_non_exact_reuse,
        ))
    }
    // ProxyImpl::DidObserveFirstScrollDelay (proxy_impl.cc:768-777) posts
    // these values to ProxyMain; ImplToMain has no such task yet, so the
    // Engine reports the effect as not ready instead of dropping it.
    fn DelegateDidObserveFirstScrollDelay(
        &mut self,
        _delegate: HostImplDelegateId,
        _frame: i32,
        _delay: TimeDelta,
        _timestamp: compositor_scheduler::TimeTicks,
    ) {
        self.lifecycle.FirstScrollDelay()
    }
    fn MutatorImplOnlyAutoScrollAnimationCreate(
        &mut self,
        host: &mut MutatorHost,
        id: compositor_input::input_types::ElementId,
        target: &layerize_commit::geometry::PointF,
        current: layerize_commit::geometry::PointF,
        velocity: f32,
        start_offset: TimeDelta,
    ) {
        self.CheckAnimationOwner(host);
        self.animations
            .CreateAutoScrollAnimation(id, *target, current, velocity, start_offset)
    }
    fn MutatorImplOnlyScrollAnimationCreate(
        &mut self,
        host: &mut MutatorHost,
        id: compositor_input::input_types::ElementId,
        target: layerize_commit::geometry::PointF,
        current: layerize_commit::geometry::PointF,
        delayed_by: TimeDelta,
        start_offset: TimeDelta,
    ) {
        self.CheckAnimationOwner(host);
        self.animations.CreateMouseWheelScrollAnimation(
            id,
            target,
            current,
            delayed_by,
            start_offset,
        )
    }
    fn UpdateCheckerImageDecodingHints(
        &mut self,
        manager: &mut crate::cc::tiles::tile_manager::TileManager,
        map: BTreeMap<compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId, HostImageDecodingMode>,
    ) {
        let id = manager.checker_image_tracker_id();
        self.tile_execution
            .lock()
            .expect("native tile execution")
            .images
            .UpdateCheckerImageDecodingHints(id, map)
    }
    fn RecordAppliedScrollObservation(
        &mut self,
        manager: &mut super::host_owners::EventsMetricsManager,
        id: compositor_input::input_types::ElementId,
    ) {
        manager.0.DidApplyScroll(id)
    }
    fn NewContentForCheckerboardedScrollsPerFrame(&self) -> bool {
        self.config.new_content_per_frame
    }
    fn MutatorScrollAnimationAbort(
        &mut self,
        host: &mut MutatorHost,
        id: compositor_input::input_types::ElementId,
    ) {
        self.CheckAnimationOwner(host);
        self.animations.AbortScrollAnimation(id, false)
    }
    fn FrameTrackersStartScrollSequence(
        &mut self,
        trackers: &mut FrameSequenceTrackers,
        sequence: super::input::FrameSequenceTrackerType,
        thread: super::input::SmoothEffectDrivingThread,
    ) {
        trackers
            .0
            .FrameTrackersStartScrollSequence(sequence, thread)
    }
    fn FrameTrackersStopSequence(
        &mut self,
        trackers: &mut FrameSequenceTrackers,
        sequence: super::input::FrameSequenceTrackerType,
    ) {
        trackers.0.FrameTrackersStopSequence(sequence)
    }
    fn MutatorTickScrollAnimations(
        &mut self,
        host: &mut MutatorHost,
        time: compositor_scheduler::TimeTicks,
        trees: &compositor_trees::cc::trees::layer_tree_impl::services::PropertyTreesFor,
    ) {
        self.CheckAnimationOwner(host);
        self.animations.TickMutator(time, trees, true)
    }
    fn MutatorElementHasImplOnlyScrollAnimation(
        &self,
        host: &MutatorHost,
        id: compositor_input::input_types::ElementId,
    ) -> bool {
        self.CheckAnimationOwner(host);
        self.animations.ElementHasImplOnlyScrollAnimation(id)
    }
    fn MutatorImplOnlyScrollAnimationUpdateTarget(
        &mut self,
        host: &mut MutatorHost,
        delta: layerize_commit::geometry::Vector2dF,
        max_offset: layerize_commit::geometry::PointF,
        time: compositor_scheduler::TimeTicks,
        delayed_by: TimeDelta,
        id: compositor_input::input_types::ElementId,
    ) -> Option<layerize_commit::geometry::PointF> {
        self.CheckAnimationOwner(host);
        self.animations
            .UpdateScrollAnimationTarget(delta, max_offset, time, delayed_by, id)
    }
    fn ChildLocalSurfaceIdAllocatorUpdateFromParent(
        &mut self,
        allocator: &mut ChildLocalSurfaceIdAllocator,
        id: &LocalSurfaceId,
    ) {
        allocator.0.UpdateFromParent(id)
    }
    fn DelegateReturnResource(
        &mut self,
        _delegate: HostImplDelegateId,
        resource: RasterReturnedResource,
    ) {
        self.lifecycle.ReturnResource(resource)
    }
    // The Host has one frame sink, this Engine's endpoint.
    fn FrameSinkNotifyNewLocalSurfaceIdExpectedWhilePaused(&mut self, _sink: HostImplFrameSinkId) {
        self.lifecycle.NewLocalSurfaceIdExpectedWhilePaused()
    }
}

impl HostFrameSinkServices {
    fn CheckAnimationOwner(&self, host: &MutatorHost) {
        assert_eq!(
            host.0.identity(),
            self.animations.identity(),
            "G services and MutatorHost must name the same animation allocation"
        );
    }
}
