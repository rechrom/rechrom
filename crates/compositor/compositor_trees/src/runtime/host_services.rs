//! Concrete injected service assembly for the canonical CPU host. Each field
//! is an independent native capability; no field owns a Page/Host/tree, and no
//! source compositor decision is implemented in this forwarding assembly.
//! The embedding supplies actual clock/task/Viz/raster/metrics capabilities.
use compositor_scheduler::begin_frame::BeginFrameArgs;
use layerize_commit::geometry::*;
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureMutationServices;
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReadEnvironment;
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationServices;
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReleaseServices;
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices;
use compositor_input::compositor_input_interfaces::InputScrollbarHost;
use compositor_input::input_handler::InputHandlerWeak;
use compositor_input::input_handler::InputTraceField;
use compositor_input::input_handler::InputTraceValue;
use compositor_input::input_handler_types::InputFeature;
use compositor_input::input_handler_types::ScrollInputType;
use compositor_input::input_handler_types::ScrollTrackingType;
use compositor_input::input_handler_types::ScrollingThread;
use compositor_input::input_types::InputLayerId;
use compositor_input::input_types::InputScrollNodeId;
use crate::cc::trees::layer_tree_host_impl::services::*;
use crate::cc::trees::layer_tree_impl::services::*;
use compositor_layers::cc::layers::layer_impl::context::LayerImplServices;
use compositor_tile::tile_priority::TilePriorityTrace;
use layerize_commit::property_types::*;
use compositor_resource::resource_types::SharedImageFormat;
use compositor_scheduler::TimeDelta;
use compositor_scheduler::TimeTicks;
use compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId;
use compositor_input::input_types::ElementId;
use crate::cc::trees::layer_tree_impl::LayerTreeImpl;
use crate::cc::trees::layer_tree_settings::LayerTreeSettings;
use crate::cc::{
    input::scrollbar::{ScrollbarOrientation, ScrollbarPart},
    trees::{frame_data::FrameData, presentation_time_callback_buffer::PendingCallbacks},
};
use std::collections::BTreeMap;

/// Constructors and direct platform operations at the host source callsites.
// Kept: engine service injected by the compositor facade (its CoreServices
// owns the engine task queue, host lifecycle and the injected raster resources).
pub trait CpuHostCoreServices {
    fn CreateChildLocalSurfaceIdAllocator(&mut self) -> crate::runtime::host_owners::ChildLocalSurfaceIdAllocator;

    fn CreateAverageLagTrackingManager(&mut self) -> crate::runtime::host_owners::AverageLagTrackingManager;

    fn CreateEventsMetricsManager(&mut self) -> crate::runtime::host_owners::EventsMetricsManager;

    fn DefaultGlobalTileState(&self) -> crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority;

    fn CreateFrameSorter(&mut self) -> crate::runtime::host_owners::FrameSorter;

    fn CreateFrameTrackers(&mut self, single_threaded: bool) -> crate::runtime::host_metrics::FrameSequenceTrackers;

    fn ResolveSequencedTaskRunner(
        &self,
        runner: HostImplTaskRunnerId,
    ) -> std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>;

    fn RouteHostRepeatingClosure(
        &self,
        task: HostImplTask,
    ) -> compositor_values::task_runner::RepeatingClosure;

    fn CreateColorSpaceCache(&mut self, capacity: usize) -> crate::runtime::host_owners::ColorSpaceCache;

    fn NewSequenceChecker(&self) -> crate::runtime::host_owners::SequenceChecker;

    fn InvalidFrameSinkId(
        &self,
    ) -> crate::runtime::types::FrameSinkId;

    fn CreateImageAnimationTaskRunner(
        &mut self,
        runner: HostImplTaskRunnerId,
    ) -> Box<dyn compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTaskRunner>;

    fn CreateStubCompositorFrameReportingController(
        &mut self,
    ) -> Box<crate::runtime::host_metrics::ReportingController>;

    fn CreateCompositorFrameReportingController(
        &mut self,
        should_report_histograms: bool,
        id: i32,
        is_trees_in_viz_client: bool,
    ) -> Box<crate::runtime::host_metrics::ReportingController>;

    fn ShouldScrollJankV4MetricReportAndroidAppJankStats(&self) -> bool;

    fn ReportingSetScrollJankOsReporter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: HostImplWeak,
    );

    fn CreateClientResourceProvider(
        &mut self,
        main: HostImplTaskRunnerId,
        impl_runner: HostImplTaskRunnerId,
        flush: HostImplTask,
    ) -> Box<crate::runtime::host_owners::ClientResourceProvider>;

    fn MutatorSetDelegate(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
        owner: Option<crate::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    );

    fn MutatorCreateEvents(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    ) -> Box<crate::runtime::host_owners::MutatorEvents>;

    fn AllocateLayerTreeIdentity(
        &mut self,
    ) -> (
        crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        layerize_commit::property_tree_services::PropertyTreesOwnerId,
    );

    fn TraceHostCreated(&self, id: i32);

    fn TraceHostDeleted(&self, id: i32);

    fn ReportingSetFrameSorter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        sorter: &mut crate::runtime::host_owners::FrameSorter,
    );

    fn ReportingSetFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    );

    fn ReportingSetEventLatencyTracker(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: Option<crate::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    );

    fn TrackersUpdateSmoothMainThreadHistory(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        modifier: i32,
    );

    fn TrackersSetCustomResultsAddedCallback(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        callback: HostImplWeak,
    );

    fn ResourceProviderShutdownAndReleaseAllResources(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
    );

    fn MutatorClearMutators(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    );

    fn ReportingClearFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
    );

    fn MonotonicTimeNow(&self) -> compositor_scheduler::TimeTicks;

    fn BrowserControlsFeatureEnabled(
        &self,
        feature: compositor_input::browser_controls::BrowserControlsFeature,
    ) -> bool;

    fn BindRenderFrameMetadataObserverToCurrentSequence(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
    );

    fn SetRecordRenderingStats(&mut self, stats: HostImplRenderingStatsId, enabled: bool);

    fn ResourcePoolSetResourceUsageLimits(
        &mut self,
        pool: &mut crate::cc::resources::resource_pool::ResourcePool,
        bytes: usize,
        resources: usize,
    );

    fn DelegateSetNeedsPrepareTilesOnImplThread(&mut self, delegate: HostImplDelegateId);

    fn FrameSinkWorkerContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId>;

    fn ClientBecameVisible(
        &mut self,
        provider: HostImplContextProviderId,
    ) -> Box<crate::runtime::host_owners::ContextVisibility>;

    fn ClientBecameNotVisible(
        &mut self,
        provider: HostImplContextProviderId,
        visibility: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    );

    fn LockRasterContext(
        &mut self,
        provider: HostImplContextProviderId,
    ) -> crate::runtime::host_owners::RasterContextLock;

    fn WorkerClientBecameVisible(
        &mut self,
        lock: &mut crate::runtime::host_owners::RasterContextLock,
    ) -> Box<crate::runtime::host_owners::ContextVisibility>;

    fn WorkerClientBecameNotVisible(
        &mut self,
        lock: &mut crate::runtime::host_owners::RasterContextLock,
        visibility: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    );

    fn DelegateSetNeedsCommitOnImplThread(
        &mut self,
        delegate: HostImplDelegateId,
        reason: crate::runtime::input::BeginMainFrameReason,
    );

    fn DelegateRenewTreePriority(&mut self, delegate: HostImplDelegateId);

    fn TraceCanDrawReason(&self, reason: &'static str);

    fn ChildLocalSurfaceIdAllocatorCurrent<'a>(
        &self,
        allocator: &'a crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
    ) -> &'a compositor_values::surface_id::LocalSurfaceId;

    fn FrameSequenceTrackerActiveTypes(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) -> compositor_tree::commit_types::ActiveFrameSequenceTrackers;

    fn TakeSavedEventsMetrics(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
    ) -> Vec<crate::runtime::input::EventMetrics>;

    fn SaveActiveEventMetrics(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager);

    fn TrackersStartPinchZoom(&mut self, trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers);

    fn TrackersStopPinchZoom(&mut self, trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers);

    fn DelegateSetHasActiveThreadedScroll(&mut self, delegate: HostImplDelegateId, active: bool);

    fn DelegateSetWaitingForScrollEvent(&mut self, delegate: HostImplDelegateId, waiting: bool);

    fn NewContentForCheckerboardedScrollsEnabled(&self) -> bool;

    fn NewContentForCheckerboardedScrollsPerScroll(&self) -> bool;

    fn RenderFrameMetadataObserverDidEndScroll(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
    );

    fn DelegateSetDeferBeginMainFrameFromImpl(&mut self, delegate: HostImplDelegateId, defer: bool);

    fn MutatorHasScrollLinkedAnimation(
        &self,
        mutator: &crate::runtime::input::MutatorHost,
        scroller: compositor_input::input_types::ElementId,
    ) -> bool;

    fn SetDidScrollForMetrics(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager, did_scroll: bool);

    fn DelegateSetNeedsOneBeginImplFrameOnImplThread(&mut self, delegate: HostImplDelegateId);

    fn DelegateIsInsideDraw(&self, delegate: HostImplDelegateId) -> bool;

    fn DelegateSetNeedsRedrawOnImplThread(&mut self, delegate: HostImplDelegateId);

    fn ImageAnimationTraceEnabled(&self, event: &'static str) -> bool;

    fn ImageAnimationTrace(
        &mut self,
        event: &'static str,
        value: compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTraceValue<'_>,
    );

    fn IsImplThread(&self, provider: HostImplTaskRunnerProviderId) -> bool;

    fn SettingsFeatures(&self) -> &dyn compositor_scheduler::settings::LayerTreeSettingsFeatures;
}
pub struct CpuHostServices {
    pub tile_execution: std::sync::Arc<std::sync::Mutex<crate::runtime::tile_execution::TileExecution>>,
    pub client:
        Option<Box<dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientHostCapabilities>>,
    pub client_worklet:
        Box<dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientWorkletCapabilities>,

    pub picture_environment: Box<dyn HostPictureReadEnvironment>,
    pub picture_services: Box<dyn LayerImplServices>,
    pub picture_tile_services: Box<dyn HostPictureTileServices>,
    pub picture_mutation_services: Box<dyn HostPictureMutationServices>,
    pub picture_registration_services: Box<dyn HostPictureRegistrationServices>,
    pub picture_release_services: Box<dyn HostPictureReleaseServices>,
    pub core: Box<dyn CpuHostCoreServices>,
    pub debug: Box<dyn HostImplDebugServices>,
    pub ui: Box<dyn HostUIResourceServices>,
    pub animation: Option<Box<dyn HostImplHServices>>,
    pub scrollbar_layer: Box<dyn HostImplLayerServices>,
    pub worklet: Box<dyn HostImplJServices>,
    pub begin_frame: Box<dyn HostImplEServices>,
    pub activation: Box<dyn HostImplFServices>,
    pub lifecycle: Box<dyn HostImplAServices>,
    pub input_environment: Box<dyn HostImplInputEnvironmentServices>,
    pub scrollbar_registration: Box<dyn HostImplScrollbarRegistrationServices>,
    pub browser_controls: Box<dyn HostImplBrowserControlsServices>,
    pub frame_build: Box<dyn HostImplBServices>,
    pub resources: Box<dyn HostImplCServices>,
    pub frame_sink: Box<dyn HostImplGServices>,
    pub tree_environment: Box<dyn HostImplTreeHostServices>,
    pub metadata: Box<dyn HostImplDServices>,
    pub task_runners: Box<dyn HostImplTaskRunnerServices>,
    pub resource_returns: Box<dyn HostImplResourceReturnServices>,
    pub frame_sink_callbacks: Box<dyn HostFrameSinkCallbackServices>,
    pub draw: Box<dyn crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawServices>,
    pub surface: Box<dyn compositor_layers::cc::layers::render_surface_impl::services::RenderSurfaceServices>,
}
impl CpuHostServices {
    pub fn WithClientFacet(
        &mut self,
        callback: &mut dyn FnMut(
            &mut dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientHostCapabilities,
            &mut CpuHostServices,
        ),
    ) {
        let mut facet = self
            .client
            .take()
            .expect("native client facet already lent");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(facet.as_mut(), self)
        }));
        assert!(
            self.client.is_none(),
            "source client facet replaced during callback"
        );
        self.client = Some(facet);
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }
    pub fn WithAnimationFacet(
        &mut self,
        callback: &mut dyn FnMut(&mut dyn HostImplHServices, &mut CpuHostServices),
    ) {
        let mut facet = self
            .animation
            .take()
            .expect("native animation facet already lent");
        // Restore the same allocation even if an external callback unwinds.
        // No default object/second animation state is installed in the slot.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(facet.as_mut(), self);
        }));
        assert!(
            self.animation.is_none(),
            "animation facet replaced during its live call"
        );
        self.animation = Some(facet);
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }

    pub fn TileExecution(&self) -> std::sync::Arc<std::sync::Mutex<crate::runtime::tile_execution::TileExecution>> {
        self.tile_execution.clone()
    }
    pub fn PictureReadEnvironment(&self) -> &dyn HostPictureReadEnvironment {
        self.picture_environment.as_ref()
    }
    pub fn WithPictureExternalParts(
        &mut self,
        callback: &mut dyn FnMut(
            &dyn HostPictureReadEnvironment,
            &mut dyn LayerImplServices,
            &mut dyn HostPictureTileServices,
            &mut dyn HostPictureMutationServices,
            &mut dyn HostPictureRegistrationServices,
            &mut dyn HostPictureReleaseServices,
        ),
    ) {
        callback(
            self.picture_environment.as_ref(),
            self.picture_services.as_mut(),
            self.picture_tile_services.as_mut(),
            self.picture_mutation_services.as_mut(),
            self.picture_registration_services.as_mut(),
            self.picture_release_services.as_mut(),
        );
    }

    pub fn CreateChildLocalSurfaceIdAllocator(&mut self) -> crate::runtime::host_owners::ChildLocalSurfaceIdAllocator {
        self.core.CreateChildLocalSurfaceIdAllocator()
    }

    pub fn CreateAverageLagTrackingManager(&mut self) -> crate::runtime::host_owners::AverageLagTrackingManager {
        self.core.CreateAverageLagTrackingManager()
    }

    pub fn CreateEventsMetricsManager(&mut self) -> crate::runtime::host_owners::EventsMetricsManager {
        self.core.CreateEventsMetricsManager()
    }

    pub fn CreateTileManager(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        runner: HostImplTaskRunnerId,
        image_worker: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
        task_limit: usize,
        running_on_renderer: bool,
        settings: crate::cc::tiles::tile_manager_settings::TileManagerSettings,
    ) -> crate::cc::tiles::tile_manager::TileManager {
        let origin = self.core.ResolveSequencedTaskRunner(runner);
        let mut execution = self
            .tile_execution
            .lock()
            .expect("independent native tile capabilities");
        crate::runtime::host_types::CreateResidentTileManager(
            &mut execution,
            owner,
            origin,
            image_worker,
            task_limit,
            running_on_renderer,
            settings,
        )
    }

    pub fn DefaultGlobalTileState(&self) -> crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        self.core.DefaultGlobalTileState()
    }

    pub fn CreateFrameSorter(&mut self) -> crate::runtime::host_owners::FrameSorter {
        self.core.CreateFrameSorter()
    }

    pub fn CreateFrameTrackers(&mut self, single_threaded: bool) -> crate::runtime::host_metrics::FrameSequenceTrackers {
        self.core.CreateFrameTrackers(single_threaded)
    }

    pub fn ResolveSequencedTaskRunner(
        &self,
        runner: HostImplTaskRunnerId,
    ) -> std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner> {
        self.core.ResolveSequencedTaskRunner(runner)
    }

    pub fn RouteHostRepeatingClosure(
        &self,
        task: HostImplTask,
    ) -> compositor_values::task_runner::RepeatingClosure {
        self.core.RouteHostRepeatingClosure(task)
    }

    pub fn CreateColorSpaceCache(&mut self, capacity: usize) -> crate::runtime::host_owners::ColorSpaceCache {
        self.core.CreateColorSpaceCache(capacity)
    }

    pub fn NewSequenceChecker(&self) -> crate::runtime::host_owners::SequenceChecker {
        self.core.NewSequenceChecker()
    }

    pub fn InvalidFrameSinkId(
        &self,
    ) -> crate::runtime::types::FrameSinkId {
        self.core.InvalidFrameSinkId()
    }

    pub fn CreateImageAnimationTaskRunner(
        &mut self,
        runner: HostImplTaskRunnerId,
    ) -> Box<dyn compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTaskRunner> {
        self.core.CreateImageAnimationTaskRunner(runner)
    }

    pub fn CreateStubCompositorFrameReportingController(
        &mut self,
    ) -> Box<crate::runtime::host_metrics::ReportingController> {
        self.core.CreateStubCompositorFrameReportingController()
    }

    pub fn CreateCompositorFrameReportingController(
        &mut self,
        should_report_histograms: bool,
        id: i32,
        is_trees_in_viz_client: bool,
    ) -> Box<crate::runtime::host_metrics::ReportingController> {
        self.core.CreateCompositorFrameReportingController(
            should_report_histograms,
            id,
            is_trees_in_viz_client,
        )
    }

    pub fn ShouldScrollJankV4MetricReportAndroidAppJankStats(&self) -> bool {
        self.core
            .ShouldScrollJankV4MetricReportAndroidAppJankStats()
    }

    pub fn ReportingSetScrollJankOsReporter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: HostImplWeak,
    ) {
        self.core
            .ReportingSetScrollJankOsReporter(controller, owner)
    }

    pub fn CreateClientResourceProvider(
        &mut self,
        main: HostImplTaskRunnerId,
        impl_runner: HostImplTaskRunnerId,
        flush: HostImplTask,
    ) -> Box<crate::runtime::host_owners::ClientResourceProvider> {
        self.core
            .CreateClientResourceProvider(main, impl_runner, flush)
    }

    pub fn MutatorSetDelegate(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
        owner: Option<crate::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    ) {
        self.core.MutatorSetDelegate(mutator, owner)
    }

    pub fn MutatorCreateEvents(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    ) -> Box<crate::runtime::host_owners::MutatorEvents> {
        self.core.MutatorCreateEvents(mutator)
    }

    pub fn AllocateLayerTreeIdentity(
        &mut self,
    ) -> (
        crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        layerize_commit::property_tree_services::PropertyTreesOwnerId,
    ) {
        self.core.AllocateLayerTreeIdentity()
    }

    pub fn TraceHostCreated(&self, id: i32) {
        self.core.TraceHostCreated(id)
    }

    pub fn TraceHostDeleted(&self, id: i32) {
        self.core.TraceHostDeleted(id)
    }

    pub fn ReportingSetFrameSorter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        sorter: &mut crate::runtime::host_owners::FrameSorter,
    ) {
        self.core.ReportingSetFrameSorter(controller, sorter)
    }

    pub fn ReportingSetFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) {
        self.core
            .ReportingSetFrameSequenceTrackerCollection(controller, trackers)
    }

    pub fn ReportingSetEventLatencyTracker(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: Option<crate::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    ) {
        self.core.ReportingSetEventLatencyTracker(controller, owner)
    }

    pub fn TrackersUpdateSmoothMainThreadHistory(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        modifier: i32,
    ) {
        self.core
            .TrackersUpdateSmoothMainThreadHistory(trackers, modifier)
    }

    pub fn TrackersSetCustomResultsAddedCallback(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        callback: HostImplWeak,
    ) {
        self.core
            .TrackersSetCustomResultsAddedCallback(trackers, callback)
    }

    pub fn ResourceProviderShutdownAndReleaseAllResources(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
    ) {
        self.core
            .ResourceProviderShutdownAndReleaseAllResources(provider, client)
    }

    pub fn MutatorClearMutators(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    ) {
        self.core.MutatorClearMutators(mutator)
    }

    pub fn ReportingClearFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
    ) {
        self.core
            .ReportingClearFrameSequenceTrackerCollection(controller)
    }

    pub fn MonotonicTimeNow(&self) -> compositor_scheduler::TimeTicks {
        self.core.MonotonicTimeNow()
    }

    pub fn BrowserControlsFeatureEnabled(
        &self,
        feature: compositor_input::browser_controls::BrowserControlsFeature,
    ) -> bool {
        self.core.BrowserControlsFeatureEnabled(feature)
    }

    pub fn BindRenderFrameMetadataObserverToCurrentSequence(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
    ) {
        self.core
            .BindRenderFrameMetadataObserverToCurrentSequence(observer)
    }

    pub fn SetRecordRenderingStats(&mut self, stats: HostImplRenderingStatsId, enabled: bool) {
        self.core.SetRecordRenderingStats(stats, enabled)
    }

    pub fn ResourcePoolSetResourceUsageLimits(
        &mut self,
        pool: &mut crate::cc::resources::resource_pool::ResourcePool,
        bytes: usize,
        resources: usize,
    ) {
        self.core
            .ResourcePoolSetResourceUsageLimits(pool, bytes, resources)
    }

    pub fn DelegateSetNeedsPrepareTilesOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.core.DelegateSetNeedsPrepareTilesOnImplThread(delegate)
    }

    pub fn FrameSinkWorkerContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.core.FrameSinkWorkerContextProvider(sink)
    }

    pub fn ClientBecameVisible(
        &mut self,
        provider: HostImplContextProviderId,
    ) -> Box<crate::runtime::host_owners::ContextVisibility> {
        self.core.ClientBecameVisible(provider)
    }

    pub fn ClientBecameNotVisible(
        &mut self,
        provider: HostImplContextProviderId,
        visibility: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    ) {
        self.core.ClientBecameNotVisible(provider, visibility)
    }

    pub fn LockRasterContext(
        &mut self,
        provider: HostImplContextProviderId,
    ) -> crate::runtime::host_owners::RasterContextLock {
        self.core.LockRasterContext(provider)
    }

    pub fn WorkerClientBecameVisible(
        &mut self,
        lock: &mut crate::runtime::host_owners::RasterContextLock,
    ) -> Box<crate::runtime::host_owners::ContextVisibility> {
        self.core.WorkerClientBecameVisible(lock)
    }

    pub fn WorkerClientBecameNotVisible(
        &mut self,
        lock: &mut crate::runtime::host_owners::RasterContextLock,
        visibility: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    ) {
        self.core.WorkerClientBecameNotVisible(lock, visibility)
    }

    pub fn DelegateSetNeedsCommitOnImplThread(
        &mut self,
        delegate: HostImplDelegateId,
        reason: crate::runtime::input::BeginMainFrameReason,
    ) {
        self.core
            .DelegateSetNeedsCommitOnImplThread(delegate, reason)
    }

    pub fn DelegateRenewTreePriority(&mut self, delegate: HostImplDelegateId) {
        self.core.DelegateRenewTreePriority(delegate)
    }

    pub fn TraceCanDrawReason(&self, reason: &'static str) {
        self.core.TraceCanDrawReason(reason)
    }

    pub fn ChildLocalSurfaceIdAllocatorCurrent<'a>(
        &self,
        allocator: &'a crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
    ) -> &'a compositor_values::surface_id::LocalSurfaceId {
        self.core.ChildLocalSurfaceIdAllocatorCurrent(allocator)
    }

    pub fn FrameSequenceTrackerActiveTypes(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) -> compositor_tree::commit_types::ActiveFrameSequenceTrackers {
        self.core.FrameSequenceTrackerActiveTypes(trackers)
    }

    pub fn TakeSavedEventsMetrics(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
    ) -> Vec<crate::runtime::input::EventMetrics> {
        self.core.TakeSavedEventsMetrics(manager)
    }

    pub fn SaveActiveEventMetrics(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager) {
        self.core.SaveActiveEventMetrics(manager)
    }

    pub fn TrackersStartPinchZoom(&mut self, trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers) {
        self.core.TrackersStartPinchZoom(trackers)
    }

    pub fn TrackersStopPinchZoom(&mut self, trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers) {
        self.core.TrackersStopPinchZoom(trackers)
    }

    pub fn DelegateSetHasActiveThreadedScroll(&mut self, delegate: HostImplDelegateId, active: bool) {
        self.core
            .DelegateSetHasActiveThreadedScroll(delegate, active)
    }

    pub fn DelegateSetWaitingForScrollEvent(&mut self, delegate: HostImplDelegateId, waiting: bool) {
        self.core
            .DelegateSetWaitingForScrollEvent(delegate, waiting)
    }

    pub fn NewContentForCheckerboardedScrollsEnabled(&self) -> bool {
        self.core.NewContentForCheckerboardedScrollsEnabled()
    }

    pub fn NewContentForCheckerboardedScrollsPerScroll(&self) -> bool {
        self.core.NewContentForCheckerboardedScrollsPerScroll()
    }

    pub fn RenderFrameMetadataObserverDidEndScroll(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
    ) {
        self.core.RenderFrameMetadataObserverDidEndScroll(observer)
    }

    pub fn DelegateSetDeferBeginMainFrameFromImpl(
        &mut self,
        delegate: HostImplDelegateId,
        defer: bool,
    ) {
        self.core
            .DelegateSetDeferBeginMainFrameFromImpl(delegate, defer)
    }

    pub fn MutatorHasScrollLinkedAnimation(
        &self,
        mutator: &crate::runtime::input::MutatorHost,
        scroller: compositor_input::input_types::ElementId,
    ) -> bool {
        self.core.MutatorHasScrollLinkedAnimation(mutator, scroller)
    }

    pub fn SetDidScrollForMetrics(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager, did_scroll: bool) {
        self.core.SetDidScrollForMetrics(manager, did_scroll)
    }

    pub fn DelegateSetNeedsOneBeginImplFrameOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.core
            .DelegateSetNeedsOneBeginImplFrameOnImplThread(delegate)
    }

    pub fn DelegateIsInsideDraw(&self, delegate: HostImplDelegateId) -> bool {
        self.core.DelegateIsInsideDraw(delegate)
    }

    pub fn DelegateSetNeedsRedrawOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.core.DelegateSetNeedsRedrawOnImplThread(delegate)
    }

    pub fn ImageAnimationTraceEnabled(&self, event: &'static str) -> bool {
        self.core.ImageAnimationTraceEnabled(event)
    }

    pub fn ImageAnimationTrace(
        &mut self,
        event: &'static str,
        value: compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTraceValue<'_>,
    ) {
        self.core.ImageAnimationTrace(event, value)
    }

    pub fn IsImplThread(&self, provider: HostImplTaskRunnerProviderId) -> bool {
        self.core.IsImplThread(provider)
    }

    pub fn SettingsFeatures(&self) -> &dyn compositor_scheduler::settings::LayerTreeSettingsFeatures {
        self.core.SettingsFeatures()
    }
}
impl HostImplDebugServices for CpuHostServices {
    fn VlogIsOn(&self, level: i32) -> bool {
        self.debug.VlogIsOn(level)
    }

    fn GetClientNameForMetrics(&self) -> Option<&str> {
        self.debug.GetClientNameForMetrics()
    }

    fn DumpCompositorFrameSwitch(&self) -> Option<String> {
        self.debug.DumpCompositorFrameSwitch()
    }

    fn WriteFileInCurrentDirectory(&self, filename: &str, data: &str) -> bool {
        self.debug.WriteFileInCurrentDirectory(filename, data)
    }

    fn BeginVisibilityTrace(&self, owner_id: u64) {
        self.debug.BeginVisibilityTrace(owner_id)
    }

    fn EndVisibilityTrace(&self, owner_id: u64) {
        self.debug.EndVisibilityTrace(owner_id)
    }
}
impl HostUIResourceServices for CpuHostServices {
    fn TraceUIResourceEvent(&mut self, name: &'static str) {
        self.ui.TraceUIResourceEvent(name)
    }

    fn UIResourceContextProviderExists(&self, sink: HostImplFrameSinkId) -> bool {
        self.ui.UIResourceContextProviderExists(sink)
    }

    fn UIResourceSharedImageInterfaceExists(&self, sink: HostImplFrameSinkId) -> bool {
        self.ui.UIResourceSharedImageInterfaceExists(sink)
    }

    fn UIResourceSupportsScanoutSharedImages(&self, sink: HostImplFrameSinkId) -> bool {
        self.ui.UIResourceSupportsScanoutSharedImages(sink)
    }

    fn CanCreateNativeBufferForFormat(&self, format: SharedImageFormat) -> bool {
        self.ui.CanCreateNativeBufferForFormat(format)
    }

    fn ScaleToCeiledSize(&self, size: Size, scale: f32) -> Size {
        self.ui.ScaleToCeiledSize(size, scale)
    }

    fn SRGBColorSpace(&self) -> crate::runtime::resources::RasterColorSpace {
        self.ui.SRGBColorSpace()
    }

    fn CreateUIResourceSharedImageForSoftwareCompositor(
        &mut self,
        sink: HostImplFrameSinkId,
        format: SharedImageFormat,
        size: Size,
        color_space: &crate::runtime::resources::RasterColorSpace,
        usage: HostUISharedImageUsage,
        debug_label: &'static str,
    ) -> Option<crate::runtime::resources::RasterSharedImage> {
        self.ui.CreateUIResourceSharedImageForSoftwareCompositor(
            sink,
            format,
            size,
            color_space,
            usage,
            debug_label,
        )
    }

    fn MapUIResourceSharedImage(&mut self, image: &crate::runtime::resources::RasterSharedImage) -> crate::runtime::host_resources::SharedMapping {
        self.ui.MapUIResourceSharedImage(image)
    }

    fn CreateUIResourceSharedImage(
        &mut self,
        sink: HostImplFrameSinkId,
        format: SharedImageFormat,
        size: Size,
        color_space: &crate::runtime::resources::RasterColorSpace,
        usage: HostUISharedImageUsage,
        debug_label: &'static str,
        pixels: &[u8],
    ) -> Option<crate::runtime::resources::RasterSharedImage> {
        self.ui.CreateUIResourceSharedImage(
            sink,
            format,
            size,
            color_space,
            usage,
            debug_label,
            pixels,
        )
    }

    fn MakeN32Premul(&self, size: Size) -> crate::runtime::host_resources::UIImageInfo {
        self.ui.MakeN32Premul(size)
    }

    fn NewUIResourceSourceBitmap<'a>(&mut self) -> crate::runtime::host_resources::SourceBitmap<'a> {
        self.ui.NewUIResourceSourceBitmap()
    }

    fn WrapUIResourcePixels<'a>(
        &mut self,
        info: crate::runtime::host_resources::UIImageInfo,
        pixels: &'a mut [u8],
        row_bytes: usize,
    ) -> Option<crate::runtime::host_resources::UISurface<'a>> {
        self.ui.WrapUIResourcePixels(info, pixels, row_bytes)
    }

    fn RasterUIResourceSurface<'a>(&mut self, info: crate::runtime::host_resources::UIImageInfo) -> Option<crate::runtime::host_resources::UISurface<'a>> {
        self.ui.RasterUIResourceSurface(info)
    }

    fn MakeUITransferableResource(
        &mut self,
        image: crate::runtime::resources::RasterSharedImage,
        sync_token: crate::runtime::resources::RasterSyncToken,
    ) -> crate::runtime::resources::RasterTransferableResource {
        self.ui.MakeUITransferableResource(image, sync_token)
    }

    fn OnCanDrawStateChanged(&mut self, delegate: HostImplDelegateId, can_draw: bool) {
        self.ui.OnCanDrawStateChanged(delegate, can_draw)
    }

    fn NotifyLatencyInfoSwapPromiseMonitor(
        &mut self,
        monitor: HostImplLatencyMonitorId,
    ) -> Option<Box<layerize_commit::swap_promise::SwapPromise>> {
        self.ui.NotifyLatencyInfoSwapPromiseMonitor(monitor)
    }

    fn OptionalImplThreadTaskRunner(
        &self,
        provider: HostImplTaskRunnerProviderId,
    ) -> Option<HostImplTaskRunnerId> {
        self.ui.OptionalImplThreadTaskRunner(provider)
    }

    fn RunsTasksInCurrentSequence(&self, runner: HostImplTaskRunnerId) -> bool {
        self.ui.RunsTasksInCurrentSequence(runner)
    }
}
impl HostImplHServices for CpuHostServices {
    fn MutatorHasImplOnlyScrollAnimatingElement(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .MutatorHasImplOnlyScrollAnimatingElement(host)
    }

    fn MutatorHasImplOnlyAutoScrollAnimatingElement(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .MutatorHasImplOnlyAutoScrollAnimatingElement(host)
    }

    fn MutatorTickAnimations(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        time: compositor_scheduler::TimeTicks,
        is_active: bool,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) -> HostAnimationTickResult {
        self.animation
            .as_mut()
            .expect("native animation facet is currently lent")
            .MutatorTickAnimations(owner, time, is_active, events, target)
    }

    fn MutatorHasInvalidationAnimation(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .MutatorHasInvalidationAnimation(host)
    }

    fn MutatorHasPropertyAnimation(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .MutatorHasPropertyAnimation(host)
    }

    fn MutatorHasViewTransition(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .MutatorHasViewTransition(host)
    }

    fn MutatorUpdateAnimationState(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        start_ready: bool,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) -> bool {
        self.animation
            .as_mut()
            .expect("native animation facet currently lent")
            .MutatorUpdateAnimationState(owner, start_ready, events, target)
    }
    fn MutatorActivateAnimations(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) -> bool {
        self.animation
            .as_mut()
            .expect("native animation facet currently lent")
            .MutatorActivateAnimations(owner, events, target)
    }
    fn MutatorEventsIsEmpty(&self, events: &crate::runtime::host_owners::MutatorEvents) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .MutatorEventsIsEmpty(events)
    }

    fn TrackersStartSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        kind: HostAnimationSequence,
    ) {
        self.animation
            .as_mut()
            .expect("native animation facet is currently lent")
            .TrackersStartSequence(trackers, kind)
    }

    fn TrackersStopSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        kind: HostAnimationSequence,
    ) {
        self.animation
            .as_mut()
            .expect("native animation facet is currently lent")
            .TrackersStopSequence(trackers, kind)
    }

    fn DidCompletePageScaleAnimationOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.animation
            .as_mut()
            .expect("native animation facet is currently lent")
            .DidCompletePageScaleAnimationOnImplThread(delegate)
    }

    fn VideoFrameControllerOnBeginFrame(
        &mut self,
        controller: HostImplVideoFrameControllerId,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    ) {
        self.animation
            .as_mut()
            .expect("native animation facet is currently lent")
            .VideoFrameControllerOnBeginFrame(controller, args)
    }

    fn SetVideoNeedsBeginFrames(&mut self, delegate: HostImplDelegateId, needs: bool) {
        self.animation
            .as_mut()
            .expect("native animation facet is currently lent")
            .SetVideoNeedsBeginFrames(delegate, needs)
    }

    fn GlobalTileStateTreePriority(
        &self,
        global: &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    ) -> compositor_scheduler::services::TreePriority {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .GlobalTileStateTreePriority(global)
    }

    fn NewHostTraceValue(&self) -> Box<crate::runtime::host::TraceValue> {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .NewHostTraceValue()
    }

    fn NewHostTraceValueJSON(&self) -> crate::runtime::host::TraceValue {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .NewHostTraceValueJSON()
    }

    fn HostTraceCategoryEnabled(&self, category: &str) -> bool {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .HostTraceCategoryEnabled(category)
    }

    fn TraceTileDeletion(
        &self,
        category: &str,
        event: &str,
        id: compositor_tile::tile_types::TileTraceId,
        flow: &str,
    ) {
        self.animation
            .as_ref()
            .expect("native animation facet currently lent")
            .TraceTileDeletion(category, event, id, flow);
    }
    fn TraceTileSnapshot(
        &self,
        category: &str,
        value: &mut dyn layerize_commit::property_types::PropertyTrace,
        name: &str,
        id: compositor_tile::tile_types::TileTraceId,
    ) {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .TraceTileSnapshot(category, value, name, id);
    }
    fn TraceRasterSourceIdRef(
        &self,
        id: compositor_tile::prioritized_tile_types::RasterSourceTraceId,
        value: &mut dyn layerize_commit::property_types::PropertyTrace,
        name: &str,
    ) {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .TraceRasterSourceIdRef(id, value, name);
    }

    fn TileManagerBasicStateAsValueInto(
        &self,
        manager: &crate::cc::tiles::tile_manager::TileManager,
        value: &mut crate::runtime::host::TraceValue,
    ) {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .TileManagerBasicStateAsValueInto(manager, value)
    }

    fn TraceSetHostIdRef(
        &self,
        id: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        value: &mut crate::runtime::host::TraceValue,
        name: &str,
    ) {
        self.animation
            .as_ref()
            .expect("native animation facet is currently lent")
            .TraceSetHostIdRef(id, value, name)
    }
}
impl HostImplLayerServices for CpuHostServices {
    fn Layer_Scrollbar_orientation(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> ScrollbarOrientation {
        self.scrollbar_layer
            .Layer_Scrollbar_orientation(tree, layer)
    }

    fn Layer_Scrollbar_scroll_element_id(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> ElementId {
        self.scrollbar_layer
            .Layer_Scrollbar_scroll_element_id(tree, layer)
    }

    fn Layer_Scrollbar_OverlayScrollbarOpacity(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.scrollbar_layer
            .Layer_Scrollbar_OverlayScrollbarOpacity(tree, layer)
    }

    fn Layer_Scrollbar_UsesAuraOverlayAnimator(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.scrollbar_layer
            .Layer_Scrollbar_UsesAuraOverlayAnimator(tree, layer)
    }

    fn Layer_Scrollbar_has_find_in_page_tickmarks(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.scrollbar_layer
            .Layer_Scrollbar_has_find_in_page_tickmarks(tree, layer)
    }

    fn Layer_Scrollbar_JumpOnTrackClick(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.scrollbar_layer
            .Layer_Scrollbar_JumpOnTrackClick(tree, layer)
    }

    fn Layer_Scrollbar_current_pos(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.scrollbar_layer
            .Layer_Scrollbar_current_pos(tree, layer)
    }

    fn Layer_Scrollbar_scroll_layer_length(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.scrollbar_layer
            .Layer_Scrollbar_scroll_layer_length(tree, layer)
    }

    fn Layer_Scrollbar_ComputeThumbQuadRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.scrollbar_layer
            .Layer_Scrollbar_ComputeThumbQuadRect(tree, layer)
    }

    fn Layer_Scrollbar_SupportsDragSnapBack(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.scrollbar_layer
            .Layer_Scrollbar_SupportsDragSnapBack(tree, layer)
    }

    fn Layer_Scrollbar_ForwardTrackRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.scrollbar_layer
            .Layer_Scrollbar_ForwardTrackRect(tree, layer)
    }

    fn Layer_Scrollbar_BackTrackRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.scrollbar_layer
            .Layer_Scrollbar_BackTrackRect(tree, layer)
    }

    fn Layer_Scrollbar_BackButtonRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.scrollbar_layer
            .Layer_Scrollbar_BackButtonRect(tree, layer)
    }

    fn Layer_Scrollbar_ForwardButtonRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.scrollbar_layer
            .Layer_Scrollbar_ForwardButtonRect(tree, layer)
    }

    fn Layer_Scrollbar_ThumbThickness(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> i32 {
        self.scrollbar_layer
            .Layer_Scrollbar_ThumbThickness(tree, layer)
    }

    fn Layer_Scrollbar_ThumbLength(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> i32 {
        self.scrollbar_layer
            .Layer_Scrollbar_ThumbLength(tree, layer)
    }

    fn Layer_Scrollbar_TrackLength(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.scrollbar_layer
            .Layer_Scrollbar_TrackLength(tree, layer)
    }

    fn Layer_Scrollbar_ScreenSpaceTransform(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
        self.scrollbar_layer
            .Layer_Scrollbar_ScreenSpaceTransform(tree, layer)
    }

    fn Layer_Scrollbar_IdentifyScrollbarPart(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
        position: PointF,
    ) -> ScrollbarPart {
        self.scrollbar_layer
            .Layer_Scrollbar_IdentifyScrollbarPart(tree, layer, position)
    }

    fn Layer_Scrollbar_is_overlay_scrollbar(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.scrollbar_layer
            .Layer_Scrollbar_is_overlay_scrollbar(tree, layer)
    }

    fn Layer_Scrollbar_bounds(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> layerize_commit::geometry::Size {
        self.scrollbar_layer.Layer_Scrollbar_bounds(tree, layer)
    }

    fn Layer_Scrollbar_device_scale_factor(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.scrollbar_layer
            .Layer_Scrollbar_device_scale_factor(tree, layer)
    }

    fn Layer_Scrollbar_ComputeHitTestableExpandedThumbQuadRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.scrollbar_layer
            .Layer_Scrollbar_ComputeHitTestableExpandedThumbQuadRect(tree, layer)
    }

    fn Layer_Scrollbar_thumb_thickness_scale_factor(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.scrollbar_layer
            .Layer_Scrollbar_thumb_thickness_scale_factor(tree, layer)
    }

    fn Layer_Scrollbar_SetThumbThicknessScaleFactor(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
        scale: f32,
    ) {
        self.scrollbar_layer
            .Layer_Scrollbar_SetThumbThicknessScaleFactor(tree, layer, scale)
    }

    fn Layer_Scrollbar_CanScrollOrientation(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.scrollbar_layer
            .Layer_Scrollbar_CanScrollOrientation(tree, layer)
    }

    fn Layer_Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
        opacity: f32,
        fade_out_animation: bool,
    ) {
        self.scrollbar_layer
            .Layer_Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
                tree,
                layer,
                opacity,
                fade_out_animation,
            )
    }
}
impl HostImplJServices for CpuHostServices {
    fn NotifyAnimationWorkletStateChange(
        &mut self,
        delegate: HostImplDelegateId,
        state: AnimationWorkletMutationState,
        tree_type: ElementListType,
    ) {
        self.worklet
            .NotifyAnimationWorkletStateChange(delegate, state, tree_type)
    }

    fn SetNeedsImplSideInvalidation(
        &mut self,
        delegate: HostImplDelegateId,
        needs_first_draw_on_activation: bool,
    ) {
        self.worklet
            .SetNeedsImplSideInvalidation(delegate, needs_first_draw_on_activation)
    }

    fn IsInSynchronousComposite(&self, delegate: HostImplDelegateId) -> bool {
        self.worklet.IsInSynchronousComposite(delegate)
    }

    fn IsReadyToActivate(&self, delegate: HostImplDelegateId) -> bool {
        self.worklet.IsReadyToActivate(delegate)
    }

    fn RouteFirstScrollCallback(
        &mut self,
        target: HostImplWeak,
        payload: FirstScrollTrackingPayload,
    ) -> crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallback {
        self.worklet.RouteFirstScrollCallback(target, payload)
    }

    fn UnboundedClientIdentity(
        &mut self,
        owner: LayerTreeHostId,
    ) -> crate::runtime::host_types::UnboundedClientIdentity {
        self.worklet.UnboundedClientIdentity(owner)
    }
}
impl HostImplEServices for CpuHostServices {
    fn ScaleToEnclosingRect(&self, rect: Rect, scale: f32) -> Rect {
        self.begin_frame.ScaleToEnclosingRect(rect, scale)
    }

    fn IsLowEndDevice(&self) -> bool {
        self.begin_frame.IsLowEndDevice()
    }

    fn FrameTokenValue(&self, token: &crate::runtime::metadata::FrameTokenGenerator) -> u32 {
        self.begin_frame.FrameTokenValue(token)
    }

    fn BeginFrameTrace(&mut self) -> &mut dyn compositor_scheduler::trace_sink::TraceSink {
        self.begin_frame.BeginFrameTrace()
    }

    fn TrackersNotifyBeginImplFrame(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    ) {
        self.begin_frame
            .TrackersNotifyBeginImplFrame(trackers, args)
    }

    fn ReportingSetNeedsRasterPropertiesAnimated(
        &mut self,
        reporter: &mut crate::runtime::host_metrics::ReportingController,
        animated: bool,
    ) {
        self.begin_frame
            .ReportingSetNeedsRasterPropertiesAnimated(reporter, animated)
    }

    fn DevtoolsDidBeginFrame(
        &mut self,
        id: i32,
        time: compositor_scheduler::TimeTicks,
        sequence: u64,
    ) {
        self.begin_frame.DevtoolsDidBeginFrame(id, time, sequence)
    }

    fn LocalSurfaceIdIsNewerThan(
        &self,
        target: &compositor_values::surface_id::LocalSurfaceId,
        upcoming: &compositor_values::surface_id::LocalSurfaceId,
    ) -> bool {
        self.begin_frame.LocalSurfaceIdIsNewerThan(target, upcoming)
    }

    fn TrackersNotifyFrameEnd(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        current: &compositor_scheduler::begin_frame::BeginFrameArgs,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    ) {
        self.begin_frame
            .TrackersNotifyFrameEnd(trackers, current, args)
    }

    fn TraceDidNotProduceFrame(
        &self,
        ack: &crate::runtime::frame::BeginFrameAck,
        reason_name: &str,
    ) {
        self.begin_frame.TraceDidNotProduceFrame(ack, reason_name)
    }

    fn FrameSinkDidNotProduceFrame(
        &mut self,
        sink: HostImplFrameSinkId,
        ack: &crate::runtime::frame::BeginFrameAck,
        reason: crate::cc::scheduler::scheduler::FrameSkippedReason,
    ) {
        self.begin_frame
            .FrameSinkDidNotProduceFrame(sink, ack, reason)
    }

    fn DropSavedEventMetricsForNoFrameUpdate(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager) {
        self.begin_frame
            .DropSavedEventMetricsForNoFrameUpdate(manager)
    }

    fn DidChangeBeginFrameSourcePaused(&mut self, delegate: HostImplDelegateId, paused: bool) {
        self.begin_frame
            .DidChangeBeginFrameSourcePaused(delegate, paused)
    }

    fn SynchronousTaskGraphRunnerRunUntilIdle(
        &mut self,
        runner: &mut std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>,
    ) {
        self.begin_frame
            .SynchronousTaskGraphRunnerRunUntilIdle(runner)
    }

    fn TraceBuildHitTestData(&self) {
        self.begin_frame.TraceBuildHitTestData()
    }
}
impl HostImplFServices for CpuHostServices {
    fn DelegateDidLoseLayerTreeFrameSink(&mut self, delegate: HostImplDelegateId) {
        self.activation.DelegateDidLoseLayerTreeFrameSink(delegate)
    }

    fn LagTrackingClear(&mut self, lag: &mut crate::runtime::host_owners::AverageLagTrackingManager) {
        self.activation.LagTrackingClear(lag)
    }

    fn FrameSorterReset(&mut self, sorter: &mut crate::runtime::host_owners::FrameSorter, reset_fcp: bool) {
        self.activation.FrameSorterReset(sorter, reset_fcp)
    }

    fn TraceActivateSyncTree(
        &self,
        trace: &mut dyn FnMut() -> compositor_tree::commit_types::BeginMainFrameTraceId,
    ) {
        self.activation.TraceActivateSyncTree(trace)
    }

    fn TracePendingTreeActivated(
        &self,
        tree: LayerTreeId,
        local: &compositor_values::surface_id::LocalSurfaceId,
    ) {
        self.activation.TracePendingTreeActivated(tree, local)
    }

    fn TraceTreeSynchronization(&self, name: &str, count: Option<usize>) {
        self.activation.TraceTreeSynchronization(name, count)
    }

    fn PromoteScrollTimelinesPendingToActive(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    ) {
        self.activation
            .PromoteScrollTimelinesPendingToActive(mutator)
    }

    fn InvalidPreviousSurfaceScreenshot(&self) {
        self.activation.InvalidPreviousSurfaceScreenshot()
    }

    fn DelegateDidActivateSyncTree(&mut self, delegate: HostImplDelegateId) {
        self.activation.DelegateDidActivateSyncTree(delegate)
    }

    fn RunTreeActivationCallback(&mut self, callback: &compositor_values::task_runner::RepeatingClosure) {
        self.activation.RunTreeActivationCallback(callback)
    }

    fn VerboseLogActivatedTree(&self, tree: &LayerTreeImpl) {
        self.activation.VerboseLogActivatedTree(tree)
    }

    fn ReportingSetVisible(
        &mut self,
        reporting: &mut crate::runtime::host_metrics::ReportingController,
        visible: bool,
    ) {
        self.activation.ReportingSetVisible(reporting, visible)
    }

    fn LayerContextSetVisible(
        &mut self,
        layer_context: &mut crate::runtime::host_owners::LayerContext,
        visible: bool,
    ) {
        self.activation
            .LayerContextSetVisible(layer_context, visible)
    }

    fn ResourceProviderSetVisible(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        visible: bool,
    ) {
        self.activation
            .ResourceProviderSetVisible(provider, visible)
    }

    fn ImageDecodeFactory(&self) -> &crate::runtime::host_owners::ImageDecodeFactory {
        self.activation.ImageDecodeFactory()
    }

    fn ImageDecodeContextProvider(
        &self,
        provider: Option<HostImplContextProviderId>,
    ) -> Option<crate::runtime::host_owners::RasterContextProvider> {
        self.activation.ImageDecodeContextProvider(provider)
    }

    fn ImageDecodeDarkModeFilter(
        &self,
        id: Option<HostImplDarkModeFilterId>,
    ) -> Option<&crate::runtime::host_owners::DarkModeFilter> {
        self.activation.ImageDecodeDarkModeFilter(id)
    }

    fn CreateRasterQueryQueue(
        &mut self,
        worker: HostImplContextProviderId,
    ) -> Box<crate::runtime::host_owners::RasterQueryQueue> {
        self.activation.CreateRasterQueryQueue(worker)
    }

    fn CreateSynchronousTaskGraphRunner(&mut self) -> Box<std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>> {
        self.activation.CreateSynchronousTaskGraphRunner()
    }

    fn FrameSinkSharedImageInterface(
        &self,
        sink: HostImplFrameSinkId,
    ) -> HostSharedImageInterfaceId {
        self.activation.FrameSinkSharedImageInterface(sink)
    }

    fn ContextProviderSharedImageInterface(
        &self,
        provider: HostImplContextProviderId,
    ) -> HostSharedImageInterfaceId {
        self.activation
            .ContextProviderSharedImageInterface(provider)
    }

    fn CreateZeroCopyRasterBufferProvider(
        &mut self,
        interface: HostSharedImageInterfaceId,
        is_software: bool,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider> {
        self.activation
            .CreateZeroCopyRasterBufferProvider(interface, is_software)
    }

    fn CreateGpuRasterBufferProvider(
        &mut self,
        interface: HostSharedImageInterfaceId,
        compositor: HostImplContextProviderId,
        worker: HostImplContextProviderId,
        overlay_candidate: bool,
        max_tile_size: Size,
        queries: Option<&crate::runtime::host_owners::RasterQueryQueue>,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider> {
        self.activation.CreateGpuRasterBufferProvider(
            interface,
            compositor,
            worker,
            overlay_candidate,
            max_tile_size,
            queries,
        )
    }

    fn MissingWorkerContextForcingZeroCopy(&self) {
        self.activation.MissingWorkerContextForcingZeroCopy()
    }

    fn CreateOneCopyRasterBufferProvider(
        &mut self,
        interface: HostSharedImageInterfaceId,
        runner: HostImplTaskRunnerId,
        compositor: HostImplContextProviderId,
        worker: HostImplContextProviderId,
        use_partial_raster: bool,
        max_staging_bytes: i32,
        overlay_candidate: bool,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider> {
        self.activation.CreateOneCopyRasterBufferProvider(
            interface,
            runner,
            compositor,
            worker,
            use_partial_raster,
            max_staging_bytes,
            overlay_candidate,
        )
    }
}
impl HostImplAServices for CpuHostServices {
    fn TraceHostImplAEvent(&self, name: &'static str) {
        self.lifecycle.TraceHostImplAEvent(name)
    }

    fn DelegateDidPrepareTiles(&mut self, delegate: HostImplDelegateId) {
        self.lifecycle.DelegateDidPrepareTiles(delegate)
    }

    fn CreateLatencyInfoSwapPromiseMonitor(
        &mut self,
        latency: Option<&mut crate::runtime::input::LatencyInfo>,
        owner: HostImplWeak,
    ) -> Box<dyn crate::cc::trees::layer_tree_host_impl::services::HostLatencyInfoSwapPromiseMonitor> {
        self.lifecycle
            .CreateLatencyInfoSwapPromiseMonitor(latency, owner)
    }

    fn GetScopedEventMetricsMonitor(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
        callback: crate::runtime::input::EventMetricsDoneCallback,
    ) -> Box<dyn crate::runtime::input::EventMetricsScopedMonitor> {
        self.lifecycle
            .GetScopedEventMetricsMonitor(manager, callback)
    }
}
impl HostImplInputEnvironmentServices
    for CpuHostServices
{
    fn InputFeatureEnabled(&self, feature: compositor_input::input_handler_types::InputFeature) -> bool {
        self.input_environment.InputFeatureEnabled(feature)
    }

    fn InputScrollEventDispatchMode(&self) -> String {
        self.input_environment.InputScrollEventDispatchMode()
    }

    fn InputLateScrollDeadlineRatio(&self) -> f64 {
        self.input_environment.InputLateScrollDeadlineRatio()
    }

    fn InputTrackerType(
        &self,
        kind: compositor_input::input_handler_types::ScrollTrackingType,
    ) -> crate::runtime::input::FrameSequenceTrackerType {
        self.input_environment.InputTrackerType(kind)
    }

    fn InputDrivingThread(
        &self,
        thread: compositor_input::input_handler_types::ScrollingThread,
    ) -> crate::runtime::input::SmoothEffectDrivingThread {
        self.input_environment.InputDrivingThread(thread)
    }

    fn InputHistogramCounts(&self, name: &str, value: f32) {
        self.input_environment.InputHistogramCounts(name, value)
    }

    fn InputHistogramTimes(&self, name: &str, value: compositor_scheduler::TimeDelta) {
        self.input_environment.InputHistogramTimes(name, value)
    }

    fn InputBeginTrace(
        &self,
        event: &str,
        fields: &[compositor_input::input_handler::InputTraceField],
    ) -> Box<dyn crate::runtime::input::InputTraceSpan> {
        self.input_environment.InputBeginTrace(event, fields)
    }

    fn InputInstantTrace(
        &self,
        event: &str,
        fields: &[compositor_input::input_handler::InputTraceField],
    ) {
        self.input_environment.InputInstantTrace(event, fields)
    }
}
impl HostImplScrollbarRegistrationServices
    for CpuHostServices
{
    fn PostDelayedAnimationTaskOnImplThread(
        &mut self,
        delegate: HostImplDelegateId,
        task: compositor_input::scrollbar_animation::ScrollbarAnimationTask,
        delay: compositor_scheduler::TimeDelta,
    ) {
        self.scrollbar_registration
            .PostDelayedAnimationTaskOnImplThread(delegate, task, delay)
    }

    fn TraceScrollbarNeedsAnimate(&self) {
        self.scrollbar_registration.TraceScrollbarNeedsAnimate()
    }

    fn PostDelayedAutoscrollTask(
        &mut self,
        owner: HostImplWeak,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
        delay: compositor_scheduler::TimeDelta,
    ) {
        self.scrollbar_registration
            .PostDelayedAutoscrollTask(owner, task, delay)
    }
}
impl HostImplBrowserControlsServices
    for CpuHostServices
{
    fn EmitBrowserControlsDiagnostic(
        &mut self,
        event: compositor_input::browser_controls::BrowserControlsDiagnostic,
    ) {
        self.browser_controls.EmitBrowserControlsDiagnostic(event)
    }
}
impl HostImplBServices for CpuHostServices {
    fn TraceEmptyDamageRect(&self) {
        self.frame_build.TraceEmptyDamageRect()
    }

    fn TraceCalculateRenderPassesBegin(&self, size: u64, requires_high_res: bool) {
        self.frame_build
            .TraceCalculateRenderPassesBegin(size, requires_high_res)
    }

    fn TraceCalculateRenderPassesEnd(
        &self,
        result: crate::cc::scheduler::draw_result::DrawResult,
        missing_tiles: Option<i32>,
    ) {
        self.frame_build
            .TraceCalculateRenderPassesEnd(result, missing_tiles)
    }

    fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool {
        self.frame_build.ShouldRecordSubsampledMetric(probability)
    }

    fn CrashKey(&mut self, name: &str, value: HostCrashKeyValue) -> Box<dyn HostCrashKey> {
        self.frame_build.CrashKey(name, value)
    }

    fn DumpWillBeCheck(&self, condition: bool, message: &str) {
        self.frame_build.DumpWillBeCheck(condition, message)
    }

    fn AddVisibleContentArea(&mut self, stats: HostImplRenderingStatsId, area: i64) {
        self.frame_build.AddVisibleContentArea(stats, area)
    }

    fn AddApproximatedVisibleContentArea(&mut self, stats: HostImplRenderingStatsId, area: i64) {
        self.frame_build
            .AddApproximatedVisibleContentArea(stats, area)
    }

    fn TickWorkletAnimations(&mut self, host: &mut crate::runtime::input::MutatorHost) {
        self.frame_build.TickWorkletAnimations(host)
    }

    fn TracePrepareToDraw(&self, source_frame_number: i32) {
        self.frame_build.TracePrepareToDraw(source_frame_number)
    }

    fn VerboseLogFrame(&self, frame: &FrameData) {
        self.frame_build.VerboseLogFrame(frame)
    }

    fn BeginMainFrameReasonScroll(&self) -> crate::runtime::input::BeginMainFrameReason {
        self.frame_build.BeginMainFrameReasonScroll()
    }

    fn RectOutset(&self, rect: &mut Rect, amount: i32) {
        self.frame_build.RectOutset(rect, amount)
    }

    fn RectInsetsString(&self, outer: Rect, inner: Rect) -> String {
        self.frame_build.RectInsetsString(outer, inner)
    }
}
impl HostImplCServices for CpuHostServices {
    fn TraceHostImplCEvent(&mut self, category: &'static str, name: &'static str) {
        self.resources.TraceHostImplCEvent(category, name)
    }

    fn LayerContextSetTargetLocalSurfaceId(
        &mut self,
        context: &mut crate::runtime::host_owners::LayerContext,
        id: &compositor_values::surface_id::LocalSurfaceId,
    ) {
        self.resources
            .LayerContextSetTargetLocalSurfaceId(context, id)
    }

    fn DelegateNotifyReadyToActivate(&mut self, delegate: HostImplDelegateId) {
        self.resources.DelegateNotifyReadyToActivate(delegate)
    }

    fn DelegateNotifyReadyToDraw(&mut self, delegate: HostImplDelegateId) {
        self.resources.DelegateNotifyReadyToDraw(delegate)
    }

    fn UpdateDisplayTile(
        &mut self,
        context: &mut crate::runtime::host_owners::LayerContext,
        layer: &dyn PictureLayerDisplayRead,
        tiling: &crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
        tile: &crate::cc::tiles::tile::Tile,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        sink: HostImplFrameSinkId,
        update_damage: bool,
    ) {
        self.resources.UpdateDisplayTile(
            context,
            layer,
            tiling,
            tile,
            provider,
            sink,
            update_damage,
        )
    }

    fn DelegateDidReceiveCompositorFrameAckOnImplThread(&mut self, delegate: HostImplDelegateId) {
        self.resources
            .DelegateDidReceiveCompositorFrameAckOnImplThread(delegate)
    }

    fn PresentationFeedbackFailed(&self, details: &crate::runtime::metadata::FrameTimingDetails) -> bool {
        self.resources.PresentationFeedbackFailed(details)
    }

    fn DelegateDidPresentCompositorFrameOnImplThread(
        &mut self,
        delegate: HostImplDelegateId,
        frame_token: u32,
        callbacks: PendingCallbacks<crate::runtime::metadata::PresentationFeedback, crate::runtime::metadata::FrameTimingDetails>,
        details: &crate::runtime::metadata::FrameTimingDetails,
    ) {
        self.resources
            .DelegateDidPresentCompositorFrameOnImplThread(
                delegate,
                frame_token,
                callbacks,
                details,
            )
    }

    fn PostCompositorTask(
        &mut self,
        runner: HostImplTaskRunnerId,
        location: compositor_values::task_runner::TaskLocation,
        task: HostImplPostedCompositorTask<crate::runtime::metadata::FrameTimingDetails>,
    ) {
        self.resources.PostCompositorTask(runner, location, task)
    }

    fn LagTrackingDidPresentCompositorFrame(
        &mut self,
        manager: &mut crate::runtime::host_owners::AverageLagTrackingManager,
        frame_token: u32,
        details: &crate::runtime::metadata::FrameTimingDetails,
    ) {
        self.resources
            .LagTrackingDidPresentCompositorFrame(manager, frame_token, details)
    }

    fn DelegateNotifyCompositorMetricsTrackerResults(
        &mut self,
        delegate: HostImplDelegateId,
        results: &crate::runtime::host_metrics::CustomTrackerResults,
    ) {
        self.resources
            .DelegateNotifyCompositorMetricsTrackerResults(delegate, results)
    }

    fn FrameTrackersNotifyPauseFrameProduction(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) {
        self.resources
            .FrameTrackersNotifyPauseFrameProduction(trackers)
    }

    fn DelegateOnDrawForLayerTreeFrameSink(
        &mut self,
        delegate: HostImplDelegateId,
        resourceless: bool,
        skip: bool,
    ) {
        self.resources
            .DelegateOnDrawForLayerTreeFrameSink(delegate, resourceless, skip)
    }

    fn DelegateNotifyTransitionRequestFinished(
        &mut self,
        delegate: HostImplDelegateId,
        sequence_id: u32,
        rects: HostViewTransitionElementResourceRects,
    ) {
        self.resources
            .DelegateNotifyTransitionRequestFinished(delegate, sequence_id, rects)
    }

    fn LocalSurfaceIdIsNewerThanOrEmbeddingChanged(
        &self,
        current: &compositor_values::surface_id::LocalSurfaceId,
        other: &compositor_values::surface_id::LocalSurfaceId,
    ) -> bool {
        self.resources
            .LocalSurfaceIdIsNewerThanOrEmbeddingChanged(current, other)
    }

    fn ResourceProviderSetEvicted(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        evicted: bool,
    ) {
        self.resources.ResourceProviderSetEvicted(provider, evicted)
    }

    fn HasCustomMetricRecorder(&self) -> bool {
        self.resources.HasCustomMetricRecorder()
    }

    fn CustomMetricRecorderReportEventLatency(
        &mut self,
        args: &BeginFrameArgs,
        latencies: Vec<crate::runtime::host_metrics::EventLatencyData>,
    ) {
        self.resources
            .CustomMetricRecorderReportEventLatency(args, latencies)
    }
    #[cfg(target_os = "android")]
    fn RenderFrameMetadataObserverReportScrollJankStats(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
        total: u32,
        janky: u32,
    ) {
        self.resources
            .RenderFrameMetadataObserverReportScrollJankStats(observer, total, janky)
    }
}
impl HostImplGServices for CpuHostServices {
    fn MutatorSetLayerTreeMutator(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        mutator: Option<Box<crate::runtime::host_owners::LayerTreeMutator>>,
    ) {
        self.frame_sink.MutatorSetLayerTreeMutator(host, mutator)
    }

    fn TraceHostImplGEvent(&mut self, category: &'static str, name: &'static str) {
        self.frame_sink.TraceHostImplGEvent(category, name)
    }

    fn TraceQueueImageDecode(&mut self, image: &crate::runtime::paint::CpuPaintImage, frame_index: usize) {
        self.frame_sink.TraceQueueImageDecode(image, frame_index)
    }

    fn CreateDrawImageForDecode(
        &mut self,
        image: &layerize_commit::paint::DrawImage,
        scale_adjustment: f32,
        frame_index: usize,
        color: HostTargetColorParams<crate::runtime::resources::RasterColorSpace>,
    ) -> layerize_commit::paint::DrawImage {
        self.frame_sink
            .CreateDrawImageForDecode(image, scale_adjustment, frame_index, color)
    }

    fn SendExplicitDecodeRequestsImmediately(&self) -> bool {
        self.frame_sink.SendExplicitDecodeRequestsImmediately()
    }

    fn DelegateNotifyImageDecodeRequestFinished(
        &mut self,
        delegate: HostImplDelegateId,
        request_id: i32,
        speculative: bool,
        succeeded: bool,
    ) {
        self.frame_sink.DelegateNotifyImageDecodeRequestFinished(
            delegate,
            request_id,
            speculative,
            succeeded,
        )
    }

    fn MutatorTakeTimeUpdatedEvents(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
    ) {
        self.frame_sink.MutatorTakeTimeUpdatedEvents(host, events)
    }

    fn DelegateClearHistory(&mut self, delegate: HostImplDelegateId) {
        self.frame_sink.DelegateClearHistory(delegate)
    }

    fn DelegateCommitDurationSampleCountForTesting(&self, delegate: HostImplDelegateId) -> usize {
        self.frame_sink
            .DelegateCommitDurationSampleCountForTesting(delegate)
    }

    fn ResourcePoolInvalidateResources(&mut self, pool: &mut crate::cc::resources::resource_pool::ResourcePool) {
        self.frame_sink.ResourcePoolInvalidateResources(pool)
    }

    fn RasterContextOrderingBarrier(&mut self, lock: &mut crate::runtime::host_owners::RasterContextLock) {
        self.frame_sink.RasterContextOrderingBarrier(lock)
    }

    fn FrameTrackersClearAll(&mut self, trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers) {
        self.frame_sink.FrameTrackersClearAll(trackers)
    }

    fn FrameSinkAccess(&mut self, sink: HostImplFrameSinkId) -> HostFrameSinkAccess<'_> {
        self.frame_sink.FrameSinkAccess(sink)
    }

    fn ResourceProviderReleaseAllExportedResources(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        lose: bool,
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
    ) {
        self.frame_sink
            .ResourceProviderReleaseAllExportedResources(provider, pool, lose, client)
    }

    fn FrameSinkCreateLayerContext(
        &mut self,
        sink: HostImplFrameSinkId,
        target: HostImplWeak,
        draw_mode: HostDrawMode,
        settings: &crate::cc::trees::layer_tree_settings::LayerTreeSettings,
    ) -> Box<crate::runtime::host_owners::LayerContext> {
        self.frame_sink
            .FrameSinkCreateLayerContext(sink, target, draw_mode, settings)
    }

    fn FrameSinkIdIsValid(
        &self,
        id: &crate::runtime::types::FrameSinkId,
    ) -> bool {
        self.frame_sink.FrameSinkIdIsValid(id)
    }

    fn CreateResourcePool(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        context: Option<HostImplContextProviderId>,
        runner: HostImplTaskRunnerId,
        expiration: TimeDelta,
        disallow_non_exact_reuse: bool,
    ) -> Box<crate::cc::resources::resource_pool::ResourcePool> {
        self.frame_sink.CreateResourcePool(
            provider,
            context,
            runner,
            expiration,
            disallow_non_exact_reuse,
        )
    }

    fn DelegateDidObserveFirstScrollDelay(
        &mut self,
        delegate: HostImplDelegateId,
        frame: i32,
        delay: TimeDelta,
        timestamp: TimeTicks,
    ) {
        self.frame_sink
            .DelegateDidObserveFirstScrollDelay(delegate, frame, delay, timestamp)
    }

    fn MutatorImplOnlyAutoScrollAnimationCreate(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        id: ElementId,
        target: &PointF,
        current: PointF,
        velocity: f32,
        start_offset: TimeDelta,
    ) {
        self.frame_sink.MutatorImplOnlyAutoScrollAnimationCreate(
            host,
            id,
            target,
            current,
            velocity,
            start_offset,
        )
    }

    fn MutatorImplOnlyScrollAnimationCreate(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        id: ElementId,
        target: PointF,
        current: PointF,
        delayed_by: TimeDelta,
        start_offset: TimeDelta,
    ) {
        self.frame_sink.MutatorImplOnlyScrollAnimationCreate(
            host,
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
        map: std::collections::BTreeMap<PaintImageId, HostImageDecodingMode>,
    ) {
        self.frame_sink
            .UpdateCheckerImageDecodingHints(manager, map)
    }

    fn RecordAppliedScrollObservation(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
        id: ElementId,
    ) {
        self.frame_sink.RecordAppliedScrollObservation(manager, id)
    }

    fn NewContentForCheckerboardedScrollsPerFrame(&self) -> bool {
        self.frame_sink.NewContentForCheckerboardedScrollsPerFrame()
    }

    fn MutatorScrollAnimationAbort(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        id: ElementId,
    ) {
        self.frame_sink.MutatorScrollAnimationAbort(host, id)
    }

    fn FrameTrackersStartScrollSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        sequence: crate::runtime::input::FrameSequenceTrackerType,
        thread: crate::runtime::input::SmoothEffectDrivingThread,
    ) {
        self.frame_sink
            .FrameTrackersStartScrollSequence(trackers, sequence, thread)
    }

    fn FrameTrackersStopSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        sequence: crate::runtime::input::FrameSequenceTrackerType,
    ) {
        self.frame_sink
            .FrameTrackersStopSequence(trackers, sequence)
    }

    fn MutatorTickScrollAnimations(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        time: TimeTicks,
        trees: &PropertyTreesFor,
    ) {
        self.frame_sink
            .MutatorTickScrollAnimations(host, time, trees)
    }

    fn MutatorElementHasImplOnlyScrollAnimation(
        &self,
        host: &crate::runtime::input::MutatorHost,
        id: ElementId,
    ) -> bool {
        self.frame_sink
            .MutatorElementHasImplOnlyScrollAnimation(host, id)
    }

    fn MutatorImplOnlyScrollAnimationUpdateTarget(
        &mut self,
        host: &mut crate::runtime::input::MutatorHost,
        delta: Vector2dF,
        max_offset: PointF,
        time: TimeTicks,
        delayed_by: TimeDelta,
        id: ElementId,
    ) -> Option<PointF> {
        self.frame_sink.MutatorImplOnlyScrollAnimationUpdateTarget(
            host, delta, max_offset, time, delayed_by, id,
        )
    }

    fn ChildLocalSurfaceIdAllocatorUpdateFromParent(
        &mut self,
        allocator: &mut crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
        id: &compositor_values::surface_id::LocalSurfaceId,
    ) {
        self.frame_sink
            .ChildLocalSurfaceIdAllocatorUpdateFromParent(allocator, id)
    }

    fn DelegateReturnResource(
        &mut self,
        delegate: HostImplDelegateId,
        resource: crate::runtime::resources::RasterReturnedResource,
    ) {
        self.frame_sink.DelegateReturnResource(delegate, resource)
    }

    fn FrameSinkNotifyNewLocalSurfaceIdExpectedWhilePaused(&mut self, sink: HostImplFrameSinkId) {
        self.frame_sink
            .FrameSinkNotifyNewLocalSurfaceIdExpectedWhilePaused(sink)
    }
}
impl HostImplTreeHostServices for CpuHostServices {
    fn SelectionEdgeVisibilityUsesFullEdge(&self) -> bool {
        self.tree_environment.SelectionEdgeVisibilityUsesFullEdge()
    }

    fn ViewTransitionCaptureAndDisplay(&self) -> bool {
        self.tree_environment.ViewTransitionCaptureAndDisplay()
    }

    fn IsCCSlimmingEnabled(&self) -> bool {
        self.tree_environment.IsCCSlimmingEnabled()
    }

    fn VideoFrameControllerClient(&self, owner: LayerTreeHostId) -> &crate::runtime::host_owners::VideoFrameControllerClient {
        self.tree_environment.VideoFrameControllerClient(owner)
    }

    fn TaskRunnerProvider(&self, id: HostImplTaskRunnerProviderId) -> &crate::runtime::host_owners::TaskRunnerProvider {
        self.tree_environment.TaskRunnerProvider(id)
    }

    fn WithLayerTreeFrameSink(
        &self,
        id: HostImplFrameSinkId,
        callback: &mut dyn FnMut(&crate::runtime::frame_sink::FrameSink),
    ) {
        self.tree_environment.WithLayerTreeFrameSink(id, callback)
    }
    fn FrameSinkRasterContext(&self, id: HostImplFrameSinkId) -> Option<&crate::runtime::host_owners::RasterContextProvider> {
        self.tree_environment.FrameSinkRasterContext(id)
    }

    fn TraceDidActivateLayerTree(&self, owner: LayerTreeHostId, frame: i32) {
        self.tree_environment
            .TraceDidActivateLayerTree(owner, frame)
    }

    fn MissingPropertyNodeForElementId(
        &self,
        mutation: crate::cc::trees::layer_tree_impl::PropertyMutation,
    ) {
        self.tree_environment
            .MissingPropertyNodeForElementId(mutation)
    }

    fn TraceDelegatedInkMetadataPush(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata) {
        self.tree_environment
            .TraceDelegatedInkMetadataPush(metadata)
    }

    fn TraceLayersUpdatedCount(&self, count: usize) {
        self.tree_environment.TraceLayersUpdatedCount(count)
    }

    fn TraceImageInvalidationCounts(
        &self,
        no_images: usize,
        no_invalidation: usize,
        invalidated: usize,
    ) {
        self.tree_environment
            .TraceImageInvalidationCounts(no_images, no_invalidation, invalidated)
    }

    fn PushMutatorPropertiesTo(
        &mut self,
        state: &crate::cc::trees::commit_state::ThreadUnsafeCommitState,
        target: &mut crate::runtime::input::MutatorHost,
        trees: &crate::cc::trees::layer_tree_impl::services::MainPropertyTreesFor,
    ) {
        self.tree_environment
            .PushMutatorPropertiesTo(state, target, trees)
    }

    fn CreateRenderSurface(
        &mut self,
        tree: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        id: compositor_input::input_types::ElementId,
    ) -> Box<crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        self.tree_environment.CreateRenderSurface(tree, id)
    }

    fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32) {
        self.tree_environment
            .ReportUnexpectedOopifPageScaleOnce(scale)
    }
}
impl HostImplDServices for CpuHostServices {
    fn MakeEventMetricsSet(
        &self,
        main: Vec<compositor_values::event_metrics::EventMetrics>,
        saved: Vec<crate::runtime::input::EventMetrics>,
        raster: Vec<compositor_values::event_metrics::EventMetrics>,
    ) -> crate::runtime::input::EventMetricsSet {
        self.metadata.MakeEventMetricsSet(main, saved, raster)
    }

    fn CollectScrollEventsFromFrame(
        &mut self,
        manager: &mut crate::runtime::host_owners::AverageLagTrackingManager,
        token: u32,
        events: &crate::runtime::input::EventMetricsSet,
    ) {
        self.metadata
            .CollectScrollEventsFromFrame(manager, token, events)
    }

    fn FrameSinkSetSourceFrameNumber(&mut self, sink: HostImplFrameSinkId, number: i32) {
        self.metadata.FrameSinkSetSourceFrameNumber(sink, number)
    }

    fn PostCompositorFrameDump(&mut self, frame: &crate::runtime::host_types::CpuFrame, client: bool, viz: bool, token: u32) {
        self.metadata
            .PostCompositorFrameDump(frame, client, viz, token)
    }

    fn VerboseLogCompositorFrame(&self, frame: &crate::runtime::host_types::CpuFrame) {
        self.metadata.VerboseLogCompositorFrame(frame)
    }

    fn FrameSinkExportFrameTiming(&mut self, sink: HostImplFrameSinkId) {
        self.metadata.FrameSinkExportFrameTiming(sink)
    }

    fn TraceSubmitCompositorFrame(&self, trace_id: i64, latency: &[crate::runtime::input::LatencyInfo]) {
        self.metadata.TraceSubmitCompositorFrame(trace_id, latency)
    }

    fn FrameSinkSubmitCompositorFrame(
        &mut self,
        sink: HostImplFrameSinkId,
        frame: crate::runtime::host_types::CpuFrame,
        hit_test_data_changed: bool,
    ) {
        self.metadata
            .FrameSinkSubmitCompositorFrame(sink, frame, hit_test_data_changed)
    }

    fn MutatorNextFrameHasPendingRAF(&self, host: &crate::runtime::input::MutatorHost) -> bool {
        self.metadata.MutatorNextFrameHasPendingRAF(host)
    }

    fn MutatorHasCanvasInvalidation(&self, host: &crate::runtime::input::MutatorHost) -> bool {
        self.metadata.MutatorHasCanvasInvalidation(host)
    }

    fn MutatorHasJSAnimation(&self, host: &crate::runtime::input::MutatorHost) -> bool {
        self.metadata.MutatorHasJSAnimation(host)
    }

    fn MutatorMainThreadAnimationsCount(&self, host: &crate::runtime::input::MutatorHost) -> usize {
        self.metadata.MutatorMainThreadAnimationsCount(host)
    }

    fn MutatorHasSmilAnimation(&self, host: &crate::runtime::input::MutatorHost) -> bool {
        self.metadata.MutatorHasSmilAnimation(host)
    }

    fn StopDrawSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        kind: HostDrawSequence,
    ) {
        self.metadata.StopDrawSequence(trackers, kind)
    }

    fn DidDrawDevtoolsFrame(&self, id: i32, sequence: u64) {
        self.metadata.DidDrawDevtoolsFrame(id, sequence)
    }

    fn IssueImplThreadRenderingStatsEvent(&mut self, stats: HostImplRenderingStatsId) {
        self.metadata.IssueImplThreadRenderingStatsEvent(stats)
    }

    fn FrameSinksToThrottleUpdated(
        &mut self,
        delegate: HostImplDelegateId,
        ids: &std::collections::BTreeSet<
            crate::runtime::types::FrameSinkId,
        >,
    ) {
        self.metadata.FrameSinksToThrottleUpdated(delegate, ids)
    }

    fn NewContentForCheckerboardedScrollsMode(&self) -> HostCheckerboardMode {
        self.metadata.NewContentForCheckerboardedScrollsMode()
    }

    fn TileManagerMemoryStats<'a>(
        &self,
        manager: &'a crate::cc::tiles::tile_manager::TileManager,
    ) -> &'a crate::cc::resources::memory_history::Entry {
        self.metadata.TileManagerMemoryStats(manager)
    }

    fn TraceScrollDeltaThisFrame(&self, delta: Vector2dF) {
        self.metadata.TraceScrollDeltaThisFrame(delta)
    }

    fn IsNewTrace(&self) -> bool {
        self.metadata.IsNewTrace()
    }

    fn TraceFrameViewerSnapshot(&self, id: i32, value: &crate::runtime::host::TraceValue) {
        self.metadata.TraceFrameViewerSnapshot(id, value)
    }

    fn UpdateHudTexture(
        &mut self,
        layer: &mut crate::runtime::layer::CompositorLayer,
        mode: crate::cc::layers::draw_mode::DrawMode,
        sink: HostImplFrameSinkId,
        provider: Option<&mut crate::runtime::host_owners::ClientResourceProvider>,
        caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
        passes: &mut Vec<Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>>,
    ) {
        self.metadata
            .UpdateHudTexture(layer, mode, sink, provider, caps, passes)
    }

    fn ConstructTransitionDirective(
        &self,
        request: &layerize_commit::view_transition_request::ViewTransitionRequest,
        elements: &BTreeMap<ViewTransitionElementResourceId, crate::runtime::frame::RenderPassId>,
        colors: &compositor_values::display_color_spaces::RasterDisplayColorSpaces,
        delay: bool,
    ) -> crate::runtime::metadata::TransitionDirective {
        self.metadata
            .ConstructTransitionDirective(request, elements, colors, delay)
    }

    fn MakeFrameDeadline(
        &self,
        time: TimeTicks,
        frames: u32,
        interval: TimeDelta,
        lower_bound: bool,
    ) -> crate::runtime::metadata::FrameDeadline {
        self.metadata
            .MakeFrameDeadline(time, frames, interval, lower_bound)
    }

    fn DelegatedInkIsHovering(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata) -> bool {
        self.metadata.DelegatedInkIsHovering(metadata)
    }

    fn ObserveRenderFrameSubmission(
        &mut self,
        observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
        render_metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata,
        metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        force: bool,
    ) {
        self.metadata
            .ObserveRenderFrameSubmission(observer, render_metadata, metadata, force)
    }

    fn AddRendererSwapLatencyTimestamp(&self, latency: &mut crate::runtime::input::LatencyInfo, time: TimeTicks) {
        self.metadata.AddRendererSwapLatencyTimestamp(latency, time)
    }

    fn PrepareSendResourcesToParent(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        resources: &[crate::cc::trees::layer_tree_impl::services::ResourceId],
        output: &mut Vec<crate::runtime::resources::RasterTransferableResource>,
        interface: HostSharedImageInterfaceId,
    ) {
        self.metadata
            .PrepareSendResourcesToParent(provider, resources, output, interface)
    }

    fn RecordCompositorFrameQuadCount(&self, client: &str, count: usize) {
        self.metadata.RecordCompositorFrameQuadCount(client, count)
    }

    fn TraceNoDamageEarlyOut(&self) {
        self.metadata.TraceNoDamageEarlyOut()
    }

    fn FrameSinkSetCurrentLocalSurfaceId(
        &mut self,
        sink: HostImplFrameSinkId,
        id: &compositor_values::surface_id::LocalSurfaceId,
    ) {
        self.metadata.FrameSinkSetCurrentLocalSurfaceId(sink, id)
    }

    fn IncrementFrameToken(&self, token: &mut crate::runtime::metadata::FrameTokenGenerator) -> u32 {
        self.metadata.IncrementFrameToken(token)
    }

    fn HasMainThreadAnimation(&self, types: &compositor_tree::commit_types::ActiveFrameSequenceTrackers) -> bool {
        self.metadata.HasMainThreadAnimation(types)
    }

    fn HasCompositorThreadAnimation(&self, types: &compositor_tree::commit_types::ActiveFrameSequenceTrackers) -> bool {
        self.metadata.HasCompositorThreadAnimation(types)
    }

    fn CloneDelegatedInkMetadata(
        &self,
        metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata,
    ) -> Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata> {
        self.metadata.CloneDelegatedInkMetadata(metadata)
    }

    fn SetDelegatedInkFrameTime(&self, metadata: &mut viz_common::compositor_frame_metadata::DelegatedInkMetadata, time: TimeTicks) {
        self.metadata.SetDelegatedInkFrameTime(metadata, time)
    }

    fn TraceDelegatedInkOnCompositorFrame(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata) {
        self.metadata.TraceDelegatedInkOnCompositorFrame(metadata)
    }

    fn VideoFrameControllerDidDrawFrame(&mut self, controller: HostImplVideoFrameControllerId) {
        self.metadata.VideoFrameControllerDidDrawFrame(controller)
    }

    fn LayerContextUpdateDisplayTreeFrom(
        &mut self,
        layer_context: &mut crate::runtime::host_owners::LayerContext,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        resource_provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        shared_image_interface: HostSharedImageInterfaceId,
        damage: Rect,
        has_damage: bool,
        is_flush: bool,
        latency_info: Vec<crate::runtime::input::LatencyInfo>,
        tracked: layerize_commit::viz_metadata::TrackedElementRects,
    ) -> TimeTicks {
        self.metadata.LayerContextUpdateDisplayTreeFrom(
            layer_context,
            tree,
            resource_provider,
            shared_image_interface,
            damage,
            has_damage,
            is_flush,
            latency_info,
            tracked,
        )
    }
}
impl HostImplTaskRunnerServices for CpuHostServices {
    fn MainThreadTaskRunner(
        &self,
        provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
    ) -> HostImplTaskRunnerId {
        self.task_runners.MainThreadTaskRunner(provider)
    }

    fn ImplThreadTaskRunner(
        &self,
        provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
    ) -> HostImplTaskRunnerId {
        self.task_runners.ImplThreadTaskRunner(provider)
    }

    fn HasImplThread(
        &self,
        provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
    ) -> bool {
        self.task_runners.HasImplThread(provider)
    }
}
// cc::LayerTreeFrameSink::context_provider(): one inherent query, so the two
// service facets that expose it (resource return, color context) resolve to it.
impl CpuHostServices {
    pub fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.resource_returns.FrameSinkContextProvider(sink)
    }
}
impl HostImplResourceReturnServices
    for CpuHostServices
{
    fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.resource_returns.FrameSinkContextProvider(sink)
    }

    fn PostDelayedCompositorTask(
        &mut self,
        runner: HostImplTaskRunnerId,
        location: compositor_values::task_runner::TaskLocation,
        task: HostImplPostedCompositorTask<crate::runtime::metadata::FrameTimingDetails>,
        delay: TimeDelta,
    ) {
        self.resource_returns
            .PostDelayedCompositorTask(runner, location, task, delay)
    }

    fn ReceiveReturnsFromParent(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        resources: Vec<crate::runtime::resources::RasterReturnedResource>,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
    ) {
        self.resource_returns
            .ReceiveReturnsFromParent(provider, resources, pool, client)
    }

    fn ResourcePoolReduceResourceUsage(&mut self, pool: &mut crate::cc::resources::resource_pool::ResourcePool) {
        self.resource_returns.ResourcePoolReduceResourceUsage(pool)
    }

    fn ContextHasSupport(&self, provider: HostImplContextProviderId) -> bool {
        self.resource_returns.ContextHasSupport(provider)
    }

    fn ContextSupportFlushPendingWork(&mut self, provider: HostImplContextProviderId) {
        self.resource_returns
            .ContextSupportFlushPendingWork(provider)
    }
}
impl HostFrameSinkCallbackServices
    for CpuHostServices
{
    fn DelegateSetBeginFrameSource(
        &mut self,
        delegate: HostImplDelegateId,
        source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
    ) {
        self.frame_sink_callbacks
            .DelegateSetBeginFrameSource(delegate, source)
    }
}
impl
    crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawServices for CpuHostServices
{
    fn SizeOopifEffectSurfacesAtExternalScale(&self) -> bool {
        self.draw.SizeOopifEffectSurfacesAtExternalScale()
    }

    fn AllowUndamagedNonrootRenderPassToSkip(&self) -> bool {
        self.draw.AllowUndamagedNonrootRenderPassToSkip()
    }

    fn ViewTransitionsNewRoundingChange(&self) -> bool {
        self.draw.ViewTransitionsNewRoundingChange()
    }

    fn LogDoubleBlur(&self, first: &str, second: &str) {
        self.draw.LogDoubleBlur(first, second)
    }

    fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32) {
        self.draw.LogMaxTextureExceeded(maximum, width, height)
    }

    fn TraceCategoryEnabled(&self) -> bool {
        self.draw.TraceCategoryEnabled()
    }

    fn TraceRenderSurfaceReasonCount(&self, name: &str, count: usize) {
        self.draw.TraceRenderSurfaceReasonCount(name, count)
    }

    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.draw.TraceScope(name, count)
    }
}
impl
    compositor_layers::cc::layers::render_surface_impl::services::RenderSurfaceServices for CpuHostServices
{
    fn NextStableIdSequenceValue(&self) -> i32 {
        self.surface.NextStableIdSequenceValue()
    }

    fn TraceMaskLayerGpuMemoryUsage(&self, bytes: usize) {
        self.surface.TraceMaskLayerGpuMemoryUsage(bytes)
    }

    fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32) {
        self.surface.LogMaxTextureExceeded(maximum, width, height)
    }

    fn CreateRenderPass(
        &mut self,
        num_contributors: i32,
    ) -> Box<crate::cc::layers::render_surface_impl::RenderPass> {
        self.surface.CreateRenderPass(num_contributors)
    }
}
/// Ownership transfers and source non-owning identities at HostImpl's native
/// constructor. Services are lent only for this call; they do not become host
/// state or retain a callable owner pointer.
pub struct HostInit {
    pub owner: LayerTreeHostId,
    pub settings: LayerTreeSettings,
    pub delegate: HostImplDelegateId,
    pub task_runner_provider: HostImplTaskRunnerProviderId,
    pub rendering_stats: HostImplRenderingStatsId,
    pub task_graph_runner: HostImplTaskGraphRunnerId,
    pub mutator_host: Box<crate::runtime::input::MutatorHost>,
    pub dark_mode_filter: Option<HostImplDarkModeFilterId>,
    pub id: i32,
    pub image_worker_task_runner: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
    pub scheduling_delegate: HostImplSchedulingDelegateId,
}
impl CpuHostServices {
    pub fn CreateHost(
        &mut self,
        init: HostInit,
    ) -> crate::cc::trees::layer_tree_host_impl::LayerTreeHostImpl {
        crate::cc::trees::layer_tree_host_impl::LayerTreeHostImpl::new(
            init.owner,
            &init.settings,
            init.delegate,
            init.task_runner_provider,
            init.rendering_stats,
            init.task_graph_runner,
            init.mutator_host,
            init.dark_mode_filter,
            init.id,
            init.image_worker_task_runner,
            init.scheduling_delegate,
            &mut HostImplContext { services: self },
        )
    }
}

impl
    crate::cc::trees::client_layer_tree_host_impl::services::ClientHostCapabilities for CpuHostServices
{
    fn TracePendingTreeWaiting(
        &self,
        pending: LayerTreeId,
        active_lsid: &compositor_values::surface_id::LocalSurfaceId,
    ) {
        self.client
            .as_ref()
            .expect("native client facet lent")
            .TracePendingTreeWaiting(pending, active_lsid)
    }
    fn ClientInvalidateFrameSink(&mut self, sink: HostImplFrameSinkId, needs_redraw: bool) {
        self.client
            .as_mut()
            .expect("native client facet lent")
            .ClientInvalidateFrameSink(sink, needs_redraw)
    }
    fn ClientHistogramBoolean(&self, name: &'static str, value: bool) {
        self.client
            .as_ref()
            .expect("native client facet lent")
            .ClientHistogramBoolean(name, value)
    }
    fn ClientFirstContentfulPaintReceived(&self, sorter: &crate::runtime::host_owners::FrameSorter) -> bool {
        self.client
            .as_ref()
            .expect("native client facet lent")
            .ClientFirstContentfulPaintReceived(sorter)
    }
    fn ClientOnFirstContentfulPaintReceived(&mut self, sorter: &mut crate::runtime::host_owners::FrameSorter) {
        self.client
            .as_mut()
            .expect("native client facet lent")
            .ClientOnFirstContentfulPaintReceived(sorter)
    }
    fn ClientScopedBatchResourceRelease(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
    ) -> Box<dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientBatchResourceRelease> {
        self.client
            .as_mut()
            .expect("native client facet lent")
            .ClientScopedBatchResourceRelease(provider)
    }
    fn ClientHandleRemovedScrollAnimatingElements(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        active: bool,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) {
        self.client
            .as_mut()
            .expect("native client facet lent")
            .ClientHandleRemovedScrollAnimatingElements(owner, active, target)
    }
    fn ClientVerboseLog(&self, message: &str) {
        self.client
            .as_ref()
            .expect("native client facet lent")
            .ClientVerboseLog(message)
    }
}
impl
    crate::cc::trees::client_layer_tree_host_impl::services::ClientWorkletCapabilities
    for CpuHostServices
{
    fn ClientTraceCommitComplete(
        &self,
        trace: compositor_tree::commit_types::BeginMainFrameTraceId,
    ) {
        self.client_worklet.ClientTraceCommitComplete(trace)
    }
    fn ClientScrollingThreadIsRaster(&self, trackers: &crate::runtime::host_metrics::FrameSequenceTrackers) -> bool {
        self.client_worklet.ClientScrollingThreadIsRaster(trackers)
    }
    fn ClientCurrentFrameHadRAF(&self, mutator: &crate::runtime::input::MutatorHost) -> bool {
        self.client_worklet.ClientCurrentFrameHadRAF(mutator)
    }
    fn ClientMutatorHasViewTransition(&self, mutator: &crate::runtime::input::MutatorHost) -> bool {
        self.client_worklet.ClientMutatorHasViewTransition(mutator)
    }
    fn ClientTakePendingTrackerInfos(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    ) -> Vec<crate::cc::trees::client_layer_tree_host_impl::services::TrackedAnimationSequenceInfo> {
        self.client_worklet.ClientTakePendingTrackerInfos(mutator)
    }
    fn ClientStartSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        sequence: crate::cc::trees::client_layer_tree_host_impl::services::ClientSequence,
    ) {
        self.client_worklet.ClientStartSequence(trackers, sequence)
    }
    fn ClientStartCustomSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        id: usize,
    ) {
        self.client_worklet.ClientStartCustomSequence(trackers, id)
    }
    fn ClientStopCustomSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        id: usize,
    ) {
        self.client_worklet.ClientStopCustomSequence(trackers, id)
    }
    fn ClientTakeImagesToInvalidate(
        &mut self,
        tracker: compositor_tile::tile_manager_services::CheckerImageTrackerId,
    ) -> compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageIdFlatSet {
        self.client_worklet.ClientTakeImagesToInvalidate(tracker)
    }
    fn ClientHasOngoingWorkletDispatch(&self, painter: &crate::runtime::host_owners::PaintWorkletLayerPainter) -> bool {
        self.client_worklet.ClientHasOngoingWorkletDispatch(painter)
    }
    fn ClientNotifyPaintWorkletStateChange(
        &mut self,
        delegate: HostImplDelegateId,
        state: crate::cc::scheduler::scheduler_state_machine::PaintWorkletState,
    ) {
        self.client_worklet
            .ClientNotifyPaintWorkletStateChange(delegate, state)
    }
    fn ClientDispatchWorklets(
        &mut self,
        painter: &mut crate::runtime::host_owners::PaintWorkletLayerPainter,
        jobs: crate::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap,
        owner: HostImplWeak,
    ) -> Option<crate::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap> {
        self.client_worklet
            .ClientDispatchWorklets(painter, jobs, owner)
    }
}
impl CpuHostServices {
    pub fn CreateClientHost(
        &mut self,
        init: HostInit,
    ) -> crate::cc::trees::client_layer_tree_host_impl::ClientLayerTreeHostImpl {
        crate::cc::trees::client_layer_tree_host_impl::ClientLayerTreeHostImpl::Create(
            init.owner,
            &init.settings,
            init.delegate,
            init.task_runner_provider,
            init.rendering_stats,
            init.task_graph_runner,
            init.mutator_host,
            init.dark_mode_filter,
            init.id,
            init.image_worker_task_runner,
            init.scheduling_delegate,
            &mut HostImplContext { services: self },
        )
    }
}
