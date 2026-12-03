//! Native CPU implementation of the Host constructor/platform capability.
//! Every returned owner and every forwarded callback refers to the existing
//! native allocation. Canonical management policy stays in translated cc.
use super::{
    client_resources::RasterClientResources, host_core::HostCoreOwners,
    host_lifecycle::HostLifecycle, host_picture_services::HostPictureFeatures,
    host_services::CpuHostCoreServices, services::EventSink,
};
use compositor_input::browser_controls::BrowserControlsFeature;
use compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTraceValue;
use compositor_trees::cc::trees::layer_tree_host_impl::services::*;
use compositor_trees::cc::trees::layer_tree_impl::services::*;
use crate::engine::CompositorExecutor;
use crate::CompositorTypes;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Actual process feature inputs; no fabricated feature defaults.
pub(crate) struct CoreConfig {
    pub report_android_scroll_jank: bool,
    pub scroll_snap_animation: bool,
    pub height_change_cancel_animations: bool,
    pub smooth_scroll: bool,
    pub new_content_for_checkerboarded_scrolls: bool,
    pub new_content_per_scroll: bool,
    pub image_animation_trace_enabled: bool,
}

/// The external instrumentation owner, shared by all services using its id.
/// Source dependency: cc/debug/rendering_stats_instrumentation.h:32-39;
/// .cc:21-23. No parallel Host or frame accounting is stored here.
pub(crate) struct RenderingStats {
    identity: HostImplRenderingStatsId,
    record: AtomicBool,
    area: std::sync::Mutex<RenderingArea>,
}
// Source: cc/debug/rendering_stats.h:27-31; instrumentation.cc:21-43.
#[derive(Default)]
struct RenderingArea {
    visible_content_area: i64,
    approximated_visible_content_area: i64,
}
impl RenderingStats {
    pub(crate) fn new(identity: HostImplRenderingStatsId) -> Self {
        Self {
            identity,
            record: AtomicBool::new(false),
            area: std::sync::Mutex::new(RenderingArea::default()),
        }
    }
    pub(crate) fn SetRecordRenderingStats(&self, id: HostImplRenderingStatsId, value: bool) {
        assert_eq!(id, self.identity);
        self.record.store(value, Ordering::Relaxed);
    }
    // Source: cc/debug/rendering_stats_instrumentation.cc:33-43.
    pub(crate) fn AddVisibleContentArea(&self, id: HostImplRenderingStatsId, area: i64) {
        assert_eq!(id, self.identity);
        if !self.record.load(Ordering::Relaxed) {
            return;
        }
        self.area
            .lock()
            .expect("rendering stats")
            .visible_content_area += area;
    }
    pub(crate) fn AddApproximatedVisibleContentArea(
        &self,
        id: HostImplRenderingStatsId,
        area: i64,
    ) {
        assert_eq!(id, self.identity);
        if !self.record.load(Ordering::Relaxed) {
            return;
        }
        self.area
            .lock()
            .expect("rendering stats")
            .approximated_visible_content_area += area;
    }
    pub(crate) fn record_rendering_stats(&self) -> bool {
        self.record.load(Ordering::Relaxed)
    }
}

/// GPU primitives remain external. A CPU endpoint reports no worker provider;
/// requesting a GPU lease without such a provider violates the source caller's
/// preceding Some-provider branch, and must never fabricate a lock/visibility.
pub(crate) trait CoreGpuCapabilities {
    fn WorkerContextProvider(&self, sink: HostImplFrameSinkId)
        -> Option<HostImplContextProviderId>;
    fn ClientBecameVisible(
        &self,
        provider: HostImplContextProviderId,
    ) -> Box<super::host_owners::ContextVisibility>;
    fn ClientBecameNotVisible(
        &self,
        provider: HostImplContextProviderId,
        visibility: Option<Box<super::host_owners::ContextVisibility>>,
    );
    fn LockRasterContext(
        &self,
        provider: HostImplContextProviderId,
    ) -> super::host_owners::RasterContextLock;
    fn WorkerClientBecameVisible(
        &self,
        lock: &mut super::host_owners::RasterContextLock,
    ) -> Box<super::host_owners::ContextVisibility>;
    fn WorkerClientBecameNotVisible(
        &self,
        lock: &mut super::host_owners::RasterContextLock,
        visibility: Option<Box<super::host_owners::ContextVisibility>>,
    );
}
pub(crate) struct CpuNoGpuCapabilities {
    pub sink: HostImplFrameSinkId,
}
impl CoreGpuCapabilities for CpuNoGpuCapabilities {
    fn WorkerContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        assert_eq!(sink, self.sink);
        None
    }
    fn ClientBecameVisible(
        &self,
        _provider: HostImplContextProviderId,
    ) -> Box<super::host_owners::ContextVisibility> {
        panic!("CPU endpoint has no GPU context; source provider precondition violated")
    }
    fn ClientBecameNotVisible(
        &self,
        _provider: HostImplContextProviderId,
        _visibility: Option<Box<super::host_owners::ContextVisibility>>,
    ) {
        panic!("CPU endpoint has no GPU context; source provider precondition violated")
    }
    fn LockRasterContext(
        &self,
        _provider: HostImplContextProviderId,
    ) -> super::host_owners::RasterContextLock {
        panic!("CPU endpoint has no raster context to lock; source provider precondition violated")
    }
    fn WorkerClientBecameVisible(
        &self,
        _lock: &mut super::host_owners::RasterContextLock,
    ) -> Box<super::host_owners::ContextVisibility> {
        panic!("CPU endpoint has no GPU worker context; source provider precondition violated")
    }
    fn WorkerClientBecameNotVisible(
        &self,
        _lock: &mut super::host_owners::RasterContextLock,
        _visibility: Option<Box<super::host_owners::ContextVisibility>>,
    ) {
        panic!("CPU endpoint has no GPU worker context; source provider precondition violated")
    }
}

pub(crate) struct CoreServices {
    owners: HostCoreOwners,
    lifecycle: Arc<HostLifecycle>,
    resources: RasterClientResources,
    features: Arc<HostPictureFeatures>,
    config: CoreConfig,
    executor: Arc<dyn CompositorExecutor>,
    events: Arc<dyn EventSink>,
    stats: Arc<RenderingStats>,
    gpu: Box<dyn CoreGpuCapabilities>,
    provider_identity: HostImplTaskRunnerProviderId,
}
impl CoreServices {
    pub(crate) fn new(
        owners: HostCoreOwners,
        lifecycle: Arc<HostLifecycle>,
        resources: RasterClientResources,
        features: Arc<HostPictureFeatures>,
        config: CoreConfig,
        executor: Arc<dyn CompositorExecutor>,
        events: Arc<dyn EventSink>,
        stats: Arc<RenderingStats>,
        gpu: Box<dyn CoreGpuCapabilities>,
        provider_identity: HostImplTaskRunnerProviderId,
    ) -> Self {
        Self {
            owners,
            lifecycle,
            resources,
            features,
            config,
            executor,
            events,
            stats,
            gpu,
            provider_identity,
        }
    }
    fn CheckMutator(&self, mutator: &super::input::MutatorHost) {
        assert_eq!(
            mutator.0.identity(),
            self.owners.animation().identity(),
            "same native animation owner"
        );
    }
}
impl CpuHostCoreServices for CoreServices {
    fn CreateChildLocalSurfaceIdAllocator(
        &mut self,
    ) -> crate::runtime::host_owners::ChildLocalSurfaceIdAllocator {
        self.owners.CreateChildLocalSurfaceIdAllocator()
    }
    fn CreateAverageLagTrackingManager(
        &mut self,
    ) -> crate::runtime::host_owners::AverageLagTrackingManager {
        self.owners.CreateAverageLagTrackingManager()
    }
    fn CreateEventsMetricsManager(&mut self) -> crate::runtime::host_owners::EventsMetricsManager {
        self.owners.CreateEventsMetricsManager()
    }
    fn DefaultGlobalTileState(&self) -> compositor_trees::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        Default::default()
    }
    fn CreateFrameSorter(&mut self) -> compositor_trees::runtime::host_owners::FrameSorter {
        self.owners.CreateFrameSorter()
    }
    fn CreateFrameTrackers(
        &mut self,
        single_threaded: bool,
    ) -> crate::runtime::host_metrics::FrameSequenceTrackers {
        self.owners.CreateFrameTrackers(single_threaded)
    }
    fn ResolveSequencedTaskRunner(
        &self,
        runner: HostImplTaskRunnerId,
    ) -> std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner> {
        self.owners.ResolveSequencedTaskRunner(runner)
    }
    fn RouteHostRepeatingClosure(
        &self,
        task: HostImplTask,
    ) -> compositor_values::task_runner::RepeatingClosure {
        self.owners.RouteHostRepeatingClosure(task)
    }
    fn CreateColorSpaceCache(&mut self, capacity: usize) -> crate::runtime::host_owners::ColorSpaceCache {
        self.owners.CreateColorSpaceCache(capacity)
    }
    fn NewSequenceChecker(&self) -> crate::runtime::host_owners::SequenceChecker {
        self.owners.NewSequenceChecker()
    }
    fn InvalidFrameSinkId(
        &self,
    ) -> crate::runtime::types::FrameSinkId
    {
        super::types::FrameSinkId::default()
    }
    fn CreateImageAnimationTaskRunner(
        &mut self,
        runner: HostImplTaskRunnerId,
    ) -> Box<dyn compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTaskRunner> {
        self.owners.CreateImageAnimationTaskRunner(runner)
    }
    fn CreateStubCompositorFrameReportingController(
        &mut self,
    ) -> Box<crate::runtime::host_metrics::ReportingController> {
        Box::new(self.owners.CreateReportingController(false))
    }
    fn CreateCompositorFrameReportingController(
        &mut self,
        should_report_histograms: bool,
        id: i32,
        is_trees_in_viz_client: bool,
    ) -> Box<crate::runtime::host_metrics::ReportingController> {
        Box::new(self.owners.CreateReportingControllerForHost(
            should_report_histograms,
            id,
            is_trees_in_viz_client,
        ))
    }
    fn ShouldScrollJankV4MetricReportAndroidAppJankStats(&self) -> bool {
        self.config.report_android_scroll_jank
    }
    fn ReportingSetScrollJankOsReporter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: HostImplWeak,
    ) {
        controller.0.ReportingSetScrollJankOsReporter(owner)
    }
    fn CreateClientResourceProvider(
        &mut self,
        main: HostImplTaskRunnerId,
        impl_runner: HostImplTaskRunnerId,
        flush: HostImplTask,
    ) -> Box<compositor_trees::runtime::host_owners::ClientResourceProvider> {
        self.resources.ConfigureReleaseCapabilities(
            main,
            impl_runner,
            self.owners.ResolveSequencedTaskRunner(main),
            self.owners.ResolveSequencedTaskRunner(impl_runner),
            self.owners.RouteHostRepeatingClosure(flush),
        );
        Box::new(super::host_owners::ClientResourceProvider(Box::new(
            self.resources.clone(),
        )))
    }
    fn MutatorSetDelegate(
        &mut self,
        mutator: &mut compositor_trees::runtime::input::MutatorHost,
        owner: Option<compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    ) {
        self.CheckMutator(mutator);
        self.owners.MutatorSetDelegate(owner)
    }
    fn MutatorCreateEvents(
        &mut self,
        mutator: &mut compositor_trees::runtime::input::MutatorHost,
    ) -> Box<crate::runtime::host_owners::MutatorEvents> {
        self.CheckMutator(mutator);
        Box::new(self.owners.MutatorCreateEvents())
    }
    fn AllocateLayerTreeIdentity(
        &mut self,
    ) -> (
        compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeId,
        layerize_commit::property_tree_services::PropertyTreesOwnerId,
    ) {
        self.owners.AllocateLayerTreeIdentity()
    }
    fn TraceHostCreated(&self, id: i32) {
        self.events
            .Emit("cc", format!("LayerTreeHostImpl created {id}"))
    }
    fn TraceHostDeleted(&self, id: i32) {
        self.events
            .Emit("cc", format!("LayerTreeHostImpl deleted {id}"))
    }
    fn ReportingSetFrameSorter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        sorter: &mut compositor_trees::runtime::host_owners::FrameSorter,
    ) {
        controller.0.ReportingSetFrameSorter(sorter)
    }
    fn ReportingSetFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) {
        controller
            .0
            .ReportingSetFrameSequenceTrackerCollection(trackers)
    }
    fn ReportingSetEventLatencyTracker(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: Option<compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    ) {
        controller.0.ReportingSetEventLatencyTracker(owner)
    }
    fn TrackersUpdateSmoothMainThreadHistory(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        modifier: i32,
    ) {
        trackers.0.TrackersUpdateSmoothMainThreadHistory(modifier)
    }
    fn TrackersSetCustomResultsAddedCallback(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        callback: HostImplWeak,
    ) {
        trackers.0.TrackersSetCustomResultsAddedCallback(callback)
    }
    fn ResourceProviderShutdownAndReleaseAllResources(
        &mut self,
        provider: &mut compositor_trees::runtime::host_owners::ClientResourceProvider,
        client: &mut dyn HostUIResourceReleaseClient,
    ) {
        provider.0.ShutdownAndReleaseAllResources(client)
    }
    fn MutatorClearMutators(
        &mut self,
        mutator: &mut compositor_trees::runtime::input::MutatorHost,
    ) {
        self.CheckMutator(mutator);
        self.owners.MutatorClearMutators()
    }
    fn ReportingClearFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
    ) {
        controller.0.ReportingClearFrameSequenceTrackerCollection()
    }
    fn MonotonicTimeNow(&self) -> compositor_scheduler::TimeTicks {
        self.executor.Now()
    }
    fn BrowserControlsFeatureEnabled(
        &self,
        feature: compositor_input::browser_controls::BrowserControlsFeature,
    ) -> bool {
        match feature {
            BrowserControlsFeature::ScrollSnapAnimation => self.config.scroll_snap_animation,
            BrowserControlsFeature::HeightChangeCancelAnimations => {
                self.config.height_change_cancel_animations
            }
            BrowserControlsFeature::SmoothScroll => self.config.smooth_scroll,
        }
    }
    fn BindRenderFrameMetadataObserverToCurrentSequence(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
    ) {
        observer.0.BindToCurrentSequence()
    }
    fn SetRecordRenderingStats(&mut self, stats: HostImplRenderingStatsId, enabled: bool) {
        self.stats.SetRecordRenderingStats(stats, enabled)
    }
    fn ResourcePoolSetResourceUsageLimits(
        &mut self,
        pool: &mut crate::cc::resources::resource_pool::ResourcePool,
        bytes: usize,
        resources: usize,
    ) {
        pool.SetResourceUsageLimits(bytes, resources)
    }
    fn DelegateSetNeedsPrepareTilesOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.lifecycle.SetNeedsPrepareTiles(delegate)
    }
    fn FrameSinkWorkerContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.gpu.WorkerContextProvider(sink)
    }
    fn ClientBecameVisible(
        &mut self,
        provider: HostImplContextProviderId,
    ) -> Box<crate::runtime::host_owners::ContextVisibility> {
        self.gpu.ClientBecameVisible(provider)
    }
    fn ClientBecameNotVisible(
        &mut self,
        provider: HostImplContextProviderId,
        visibility: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    ) {
        self.gpu.ClientBecameNotVisible(provider, visibility)
    }
    fn LockRasterContext(
        &mut self,
        provider: HostImplContextProviderId,
    ) -> crate::runtime::host_owners::RasterContextLock {
        self.gpu.LockRasterContext(provider)
    }
    fn WorkerClientBecameVisible(
        &mut self,
        lock: &mut crate::runtime::host_owners::RasterContextLock,
    ) -> Box<crate::runtime::host_owners::ContextVisibility> {
        self.gpu.WorkerClientBecameVisible(lock)
    }
    fn WorkerClientBecameNotVisible(
        &mut self,
        lock: &mut crate::runtime::host_owners::RasterContextLock,
        visibility: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    ) {
        self.gpu.WorkerClientBecameNotVisible(lock, visibility)
    }
    fn DelegateSetNeedsCommitOnImplThread(
        &mut self,
        delegate: HostImplDelegateId,
        reason: compositor_trees::runtime::input::BeginMainFrameReason,
    ) {
        self.lifecycle.SetNeedsCommit(delegate, reason)
    }
    fn DelegateRenewTreePriority(&mut self, delegate: HostImplDelegateId) {
        self.lifecycle.RenewTreePriority(delegate)
    }
    fn TraceCanDrawReason(&self, reason: &'static str) {
        self.events.Emit("cc", format!("CanDraw: {reason}"))
    }
    fn ChildLocalSurfaceIdAllocatorCurrent<'a>(
        &self,
        allocator: &'a crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
    ) -> &'a compositor_values::surface_id::LocalSurfaceId {
        allocator.0.CurrentLocalSurfaceId()
    }
    fn FrameSequenceTrackerActiveTypes(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) -> compositor_tree::commit_types::ActiveFrameSequenceTrackers {
        trackers.0.FrameSequenceTrackerActiveTypes()
    }
    fn TakeSavedEventsMetrics(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
    ) -> Vec<crate::runtime::input::EventMetrics> {
        manager.0.TakeSavedEventsMetrics()
    }
    fn SaveActiveEventMetrics(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager) {
        manager.0.SaveActiveEventMetrics()
    }
    fn TrackersStartPinchZoom(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) {
        trackers.0.TrackersStartPinchZoom()
    }
    fn TrackersStopPinchZoom(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) {
        trackers.0.TrackersStopPinchZoom()
    }
    fn DelegateSetHasActiveThreadedScroll(&mut self, delegate: HostImplDelegateId, active: bool) {
        self.lifecycle.SetHasActiveThreadedScroll(delegate, active)
    }
    fn DelegateSetWaitingForScrollEvent(&mut self, delegate: HostImplDelegateId, waiting: bool) {
        self.lifecycle.SetWaitingForScrollEvent(delegate, waiting)
    }
    fn NewContentForCheckerboardedScrollsEnabled(&self) -> bool {
        self.config.new_content_for_checkerboarded_scrolls
    }
    fn NewContentForCheckerboardedScrollsPerScroll(&self) -> bool {
        self.config.new_content_per_scroll
    }
    fn RenderFrameMetadataObserverDidEndScroll(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
    ) {
        observer.0.DidEndScroll()
    }
    fn DelegateSetDeferBeginMainFrameFromImpl(
        &mut self,
        delegate: HostImplDelegateId,
        defer: bool,
    ) {
        self.lifecycle
            .SetDeferBeginMainFrameFromImpl(delegate, defer)
    }
    fn MutatorHasScrollLinkedAnimation(
        &self,
        mutator: &compositor_trees::runtime::input::MutatorHost,
        scroller: compositor_input::input_types::ElementId,
    ) -> bool {
        self.CheckMutator(mutator);
        self.owners.animation().HasScrollLinkedAnimation(scroller)
    }
    fn SetDidScrollForMetrics(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
        did_scroll: bool,
    ) {
        manager.0.SetDidScroll(did_scroll)
    }
    fn DelegateSetNeedsOneBeginImplFrameOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.lifecycle.SetNeedsOneBeginImplFrame(delegate)
    }
    fn DelegateIsInsideDraw(&self, delegate: HostImplDelegateId) -> bool {
        let _ = delegate;
        self.lifecycle.IsInsideDraw()
    }
    fn DelegateSetNeedsRedrawOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.lifecycle.SetNeedsRedraw(delegate)
    }
    fn ImageAnimationTraceEnabled(&self, event: &'static str) -> bool {
        let _ = event;
        self.config.image_animation_trace_enabled
    }
    fn ImageAnimationTrace(
        &mut self,
        event: &'static str,
        value: compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTraceValue<'_>,
    ) {
        let description = match value {
            ImageAnimationTraceValue::None => String::new(),
            ImageAnimationTraceValue::Duration(d) => format!("{}us", d.InMicroseconds()),
            ImageAnimationTraceValue::State(s) => s.to_string(),
            ImageAnimationTraceValue::Frame { index, duration } => {
                format!("frame={index} duration={}us", duration.InMicroseconds())
            }
        };
        self.events.Emit(event, description)
    }
    fn IsImplThread(&self, provider: HostImplTaskRunnerProviderId) -> bool {
        assert_eq!(provider, self.provider_identity);
        self.executor.RunsTasksInCurrentSequence()
    }
    fn SettingsFeatures(&self) -> &dyn compositor_scheduler::settings::LayerTreeSettingsFeatures {
        self.features.as_ref()
    }
}
