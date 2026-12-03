//! External live services consumed by LayerTreeHostImpl. Native owner state and
//! all cc decisions stay in translated sources; geometry/raster/Viz/platform
//! operations are supplied through typed borrowed objects and host services.
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::property_tree_services::PropertyTreeTransform;
use compositor_resource::resource_types::SharedImageFormat;
use compositor_tree::region_backend::SkRegionBackend;
use crate::cc::base::region::Region;
// Source dependency: ui/gfx/display_color_spaces.h:36-45.
pub use compositor_draw::surface_id::ContentColorUsage;
/// CheckedNumeric<uint32_t> retains invalid state through additional additions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedU32(Option<u32>);
impl Default for CheckedU32 {
    fn default() -> Self {
        Self(Some(0))
    }
}
impl CheckedU32 {
    pub fn FromValue(value: u32) -> Self {
        Self(Some(value))
    }
    pub fn IsValid(self) -> bool {
        self.0.is_some()
    }
    pub fn ValueOrDie(self) -> u32 {
        self.0.expect("CheckedNumeric<uint32_t> invalid")
    }
    pub fn AddCheckedRectArea(&mut self, rect: Rect) {
        let area = rect
            .width
            .checked_mul(rect.height)
            .and_then(|a| u32::try_from(a).ok());
        self.0 = self
            .0
            .zip(area)
            .and_then(|(total, area)| total.checked_add(area));
    }
}
pub trait HostImplDebugServices {
    fn VlogIsOn(&self, level: i32) -> bool;
    fn GetClientNameForMetrics(&self) -> Option<&str>;
    fn DumpCompositorFrameSwitch(&self) -> Option<String>;
    fn WriteFileInCurrentDirectory(&self, filename: &str, data: &str) -> bool;
    fn BeginVisibilityTrace(&self, owner_id: u64);
    fn EndVisibilityTrace(&self, owner_id: u64);
}
pub trait HostImplFrameLayerList {
    fn will_draw_layers(&self) -> &[i32];
}
pub trait HostImplFrameMetadata {
    fn set_content_color_usage(&mut self, usage: ContentColorUsage);
    fn content_color_usage(&self) -> ContentColorUsage;
}
pub trait HostImplTrackedElementRect {
    fn visible_bounds(&self) -> Rect;
    fn should_exclude_fixed_and_sticky_occlusions(&self) -> bool;
}
pub trait HostImplImageDecodeCache {
    /// Safe value identity for the source non-owning ImageDecodeCache*.
    fn ImageDecodeCacheIdentity(&self) -> compositor_tile::tile_manager_services::ImageDecodeCacheId;
    fn ClearCache(&mut self);
    fn SetShouldAggressivelyFreeResources(&mut self, aggressive: bool);
}
pub trait HostImplImageDecodeFactory {
    type ImageDecodeCache: HostImplImageDecodeCache;
    type RasterContextProvider;
    type DarkModeFilter: ?Sized;
    type ColorType;
    fn ToClosestSkColorType(&self, format: SharedImageFormat) -> Self::ColorType;
    fn CreateGpuImageDecodeCache(
        &self,
        provider: Self::RasterContextProvider,
        color: Self::ColorType,
        budget: usize,
        max_texture_size: i32,
        filter: Option<&Self::DarkModeFilter>,
    ) -> Box<Self::ImageDecodeCache>;
    fn CreateSoftwareImageDecodeCache(
        &self,
        color: Self::ColorType,
        budget: usize,
    ) -> Box<Self::ImageDecodeCache>;
}

/// Stable identities replace source non-owning service pointers. Resolving a
/// service always uses the current call's HostImplContext, never an owner copy.
macro_rules! service_identity {
    ($($name:ident),+ $(,)?) => {$ (
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(pub u64);
    )+};
}
service_identity!(
    HostImplDelegateId,
    HostImplSchedulingDelegateId,
    HostImplTaskRunnerProviderId,
    HostImplTaskGraphRunnerId,
    HostImplRenderingStatsId,
    HostImplDarkModeFilterId,
    HostImplFrameSinkId,
    HostImplVideoFrameControllerId,
    HostImplLatencyMonitorId,
    HostImplTaskRunnerId,
    HostImplContextProviderId
);

pub trait HostLatencyInfoSwapPromiseMonitor:
    compositor_input::metrics::LatencyInfoSwapPromiseMonitor
{
    fn identity(&self) -> HostImplLatencyMonitorId;
}


/// Only external service borrows are retained during a host call. Native tree,
/// input, animation and commit state remains resident inside LayerTreeHostImpl.
pub struct HostImplContext<'a> {
    pub services: &'a mut dyn HostImplServices,
}

/// The initial facet is deliberately platform-only. Source management methods
/// are translated on LayerTreeHostImpl and extend this facet with synchronous
/// external operations as their concrete call sites are translated.
pub trait HostImplServices:
    HostImplDebugServices
    + HostUIResourceServices
    + HostImplHServices
    + HostImplLayerServices
    + HostImplJServices
    + HostImplEServices
    + HostImplFServices
    + HostImplAServices
    + HostImplInputEnvironmentServices
    + HostImplScrollbarRegistrationServices
    + HostImplBrowserControlsServices
    + HostImplBServices
    + HostImplCServices
    + HostImplGServices
    + HostImplTreeHostServices
    + crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawServices
    + HostImplDServices
    + compositor_layers::cc::layers::render_surface_impl::services::RenderSurfaceServices
{
    /// Source AnimationHost callbacks synchronously mutate the current Host.
    /// Lend the one resident external H facet separately from the remaining
    /// services, so a live mutation target never aliases that facet's owner.
    fn WithClientFacet(
        &mut self,
        callback: &mut dyn FnMut(
            &mut dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientHostCapabilities,
            &mut dyn HostImplServices,
        ),
    );
    fn WithAnimationFacet(
        &mut self,
        callback: &mut dyn FnMut(&mut dyn HostImplHServices, &mut dyn HostImplServices),
    );
    fn TileExecution(&self) -> std::sync::Arc<std::sync::Mutex<crate::runtime::tile_execution::TileExecution>>;
    fn PictureReadEnvironment(&self) -> &dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReadEnvironment;

    /// Pure split of independent external capability fields during this call.
    /// Source host/tree/manager state is not lent to or retained by any facet.
    fn WithPictureExternalParts(
        &mut self,
        callback: &mut dyn FnMut(
            &dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReadEnvironment,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
            &mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices,
            &mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureMutationServices,
            &mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationServices,
            &mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReleaseServices,
        ),
    ) ;

    // Exact external native constructors at source HostImpl initializer points.
    fn CreateChildLocalSurfaceIdAllocator(&mut self) -> crate::runtime::host_owners::ChildLocalSurfaceIdAllocator;
    fn CreateAverageLagTrackingManager(&mut self) -> crate::runtime::host_owners::AverageLagTrackingManager;
    fn CreateEventsMetricsManager(&mut self) -> crate::runtime::host_owners::EventsMetricsManager;
    fn CreateTileManager(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        runner: HostImplTaskRunnerId,
        image_worker: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
        task_limit: usize,
        running_on_renderer: bool,
        settings: crate::cc::tiles::tile_manager_settings::TileManagerSettings,
    ) -> crate::cc::tiles::tile_manager::TileManager;
    fn DefaultGlobalTileState(&self) -> crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority;
    fn CreateFrameSorter(&mut self) -> crate::runtime::host_owners::FrameSorter;
    fn CreateFrameTrackers(&mut self, single_threaded: bool) -> crate::runtime::host_metrics::FrameSequenceTrackers;
    fn ResolveSequencedTaskRunner(
        &self,
        runner: HostImplTaskRunnerId,
    ) -> std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>;
    fn RouteHostRepeatingClosure(&self, task: HostImplTask)
        -> compositor_values::task_runner::RepeatingClosure;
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
        client: &mut dyn HostUIResourceReleaseClient,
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

/// Typed weak routing token; callbacks cannot own or recover a retained host.
#[derive(Clone, Debug)]
pub struct HostImplWeak {
    pub owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
    pub alive: std::sync::Weak<()>,
}
impl HostImplWeak {
    pub fn IsValid(&self) -> bool {
        self.alive.upgrade().is_some()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostImplTaskKind {
    ResetHasInputForFrameInterval,
    MaybeFlushPendingWork,
}
#[derive(Clone, Debug)]
pub struct HostImplTask {
    pub target: HostImplWeak,
    pub kind: HostImplTaskKind,
}

/// Immediate fields of the resident external tiles value; no copied policy.
pub trait HostImplGlobalTileState {
    fn set_tree_priority(&mut self, priority: crate::cc::tiles::tile_priority::TreePriority);
    fn set_viewport_size(&mut self, size: Size);
    fn hard_memory_limit_in_bytes(&self) -> usize;
    fn soft_memory_limit_in_bytes(&self) -> usize;
    fn num_resources_limit(&self) -> usize;
    fn set_hard_memory_limit_in_bytes(&mut self, value: usize);
    fn set_soft_memory_limit_in_bytes(&mut self, value: usize);
    fn set_num_resources_limit(&mut self, value: usize);
    fn set_memory_limit_policy(&mut self, value: compositor_resource::resource_types::TileMemoryLimitPolicy);
}


use crate::cc::trees::layer_tree_impl::services::LayerTreeHostId;
use std::sync::{Arc, Weak};

// Source dependencies: cc/resources/ui_resource_bitmap.h; native gfx/Skia/GPU
// owners remain external to cc. The enum is the source UIResourceBitmap format.
// The bitmap is a shared cc value (the main LayerTreeHost creates it).
pub use layerize_commit::ui_resource::{HostUIBitmapFormat, HostUIResourceBitmap};
// gpu::SharedImageUsageSet bits the UI-resource raster capability takes.
pub use cc_raster::ui_resource::HostUISharedImageUsage;
pub trait HostUISharedImage<T> {
    fn creation_sync_token(&self) -> T;
    fn UpdateDestructionSyncToken(&mut self, token: &T);
}
pub trait HostUISharedMapping {
    fn GetMemoryForPlane(&mut self, plane: usize) -> &mut [u8];
}
pub trait HostUIResourceImageInfo {
    fn minRowBytes(&self) -> usize;
}
// The SkBitmap/SkCanvas/SkSurface primitives of the UI-resource raster
// capability (cc_raster::ui_resource).
pub use cc_raster::ui_resource::{
    HostUICanvas, HostUIPixmap, HostUISourceBitmap, HostUISurface,
};
/// Scope-owned one-shot equivalent of BindOnce(OnUIResourceReleased, AsWeakPtr,
/// uid). It stores only a stable identity and lifetime token, never a host ref.
pub struct HostUIResourceReleaseTask {
    owner: LayerTreeHostId,
    uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    alive: Weak<()>,
}
impl HostUIResourceReleaseTask {
    pub fn new(
        owner: LayerTreeHostId,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        alive: &Arc<()>,
    ) -> Self {
        Self {
            owner,
            uid,
            alive: Arc::downgrade(alive),
        }
    }
    pub fn Run(
        self,
        sync_token: &crate::runtime::resources::RasterSyncToken,
        lost: bool,
        client: &mut dyn HostUIResourceReleaseClient,
    ) {
        let Some(_alive) = self.alive.upgrade() else {
            return;
        };
        assert_eq!(
            self.owner,
            client.OwnerId(),
            "resource callback routed to another owner"
        );
        client.OnUIResourceReleased(self.uid, sync_token, lost);
    }
}
pub trait HostUIResourceReleaseClient {
    fn OwnerId(&self) -> LayerTreeHostId;
    fn OnUIResourceReleased(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        sync_token: &crate::runtime::resources::RasterSyncToken,
        lost: bool,
    );
}
pub trait HostUIResourceProvider {
    fn ImportResource(
        &mut self,
        resource: crate::runtime::resources::RasterTransferableResource,
        release: HostUIResourceReleaseTask,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId;
    /// May synchronously invoke stored once callbacks with this live client.
    /// The caller has already moved the UI data into the deleted map.
    fn RemoveImportedResource(
        &mut self,
        id: crate::cc::trees::layer_tree_impl::services::ResourceId,
        client: &mut dyn HostUIResourceReleaseClient,
    );
}

pub trait HostUIResourceServices {
    fn TraceUIResourceEvent(&mut self, name: &'static str);
    fn UIResourceContextProviderExists(&self, sink: HostImplFrameSinkId) -> bool;
    fn UIResourceSharedImageInterfaceExists(&self, sink: HostImplFrameSinkId) -> bool;
    fn UIResourceSupportsScanoutSharedImages(&self, sink: HostImplFrameSinkId) -> bool;
    fn CanCreateNativeBufferForFormat(&self, format: SharedImageFormat) -> bool;
    fn ScaleToCeiledSize(&self, size: Size, scale: f32) -> Size;
    fn SRGBColorSpace(&self) -> crate::runtime::resources::RasterColorSpace;
    fn CreateUIResourceSharedImageForSoftwareCompositor(
        &mut self,
        sink: HostImplFrameSinkId,
        format: SharedImageFormat,
        size: Size,
        color_space: &crate::runtime::resources::RasterColorSpace,
        usage: HostUISharedImageUsage,
        debug_label: &'static str,
    ) -> Option<crate::runtime::resources::RasterSharedImage>;
    fn MapUIResourceSharedImage(&mut self, image: &crate::runtime::resources::RasterSharedImage) -> crate::runtime::host_resources::SharedMapping;
    fn CreateUIResourceSharedImage(
        &mut self,
        sink: HostImplFrameSinkId,
        format: SharedImageFormat,
        size: Size,
        color_space: &crate::runtime::resources::RasterColorSpace,
        usage: HostUISharedImageUsage,
        debug_label: &'static str,
        pixels: &[u8],
    ) -> Option<crate::runtime::resources::RasterSharedImage>;
    fn MakeN32Premul(&self, size: Size) -> crate::runtime::host_resources::UIImageInfo;
    fn NewUIResourceSourceBitmap<'a>(&mut self) -> crate::runtime::host_resources::SourceBitmap<'a>;
    fn WrapUIResourcePixels<'a>(
        &mut self,
        info: crate::runtime::host_resources::UIImageInfo,
        pixels: &'a mut [u8],
        row_bytes: usize,
    ) -> Option<crate::runtime::host_resources::UISurface<'a>>;
    fn RasterUIResourceSurface<'a>(&mut self, info: crate::runtime::host_resources::UIImageInfo) -> Option<crate::runtime::host_resources::UISurface<'a>>;
    fn MakeUITransferableResource(
        &mut self,
        image: crate::runtime::resources::RasterSharedImage,
        sync_token: crate::runtime::resources::RasterSyncToken,
    ) -> crate::runtime::resources::RasterTransferableResource;
    fn OnCanDrawStateChanged(&mut self, delegate: HostImplDelegateId, can_draw: bool);
    fn NotifyLatencyInfoSwapPromiseMonitor(
        &mut self,
        monitor: HostImplLatencyMonitorId,
    ) -> Option<Box<layerize_commit::swap_promise::SwapPromise>>;
    fn OptionalImplThreadTaskRunner(
        &self,
        provider: HostImplTaskRunnerProviderId,
    ) -> Option<HostImplTaskRunnerId>;
    fn RunsTasksInCurrentSequence(&self, runner: HostImplTaskRunnerId) -> bool;
}

/// Extra concrete-InputHandler primitive corresponding to the source static_cast.
pub trait HostImplInputHandler {
    fn set_external_pinch_gesture_active(&mut self, active: bool);
    fn pinch_gesture_active(&self) -> bool;
    fn set_force_smooth_wheel_scrolling_for_testing(&mut self, enabled: bool);
}
impl HostImplInputHandler for crate::cc::input::input_handler::InputHandler {
    fn set_external_pinch_gesture_active(&mut self, active: bool) {
        crate::cc::input::input_handler::InputHandler::set_external_pinch_gesture_active(
            self, active,
        );
    }

    fn pinch_gesture_active(&self) -> bool {
        crate::cc::input::input_handler::InputHandler::pinch_gesture_active(self)
    }

    fn set_force_smooth_wheel_scrolling_for_testing(&mut self, enabled: bool) {
        crate::cc::input::input_handler::InputHandler::set_force_smooth_wheel_scrolling_for_testing(
            self, enabled,
        );
    }
}

// Compatibility name for callers that predate the canonical source module.
// The value itself is the translated cc/layers/draw_mode.h type.
pub use crate::cc::layers::draw_mode::DrawMode as HostDrawMode;
/// perfetto NamedTrack::FromPointer uses the exact resident identity; no tree copy.
pub struct HostImplNamedTrack {
    pub name: &'static str,
    pub tree: Option<crate::cc::trees::layer_tree_impl::services::LayerTreeId>,
}


// Source dependency: cc/trees/mutator_host.h:29-38 (shared cc value).
pub use layerize_commit::mutator_host::HostAnimationTickResult;
// Source dependency: cc/metrics/frame_sequence_metrics.h:29-49.
// Named projection into external cc/metrics/FrameSequenceTrackerType. Not a
// substitute tracker or a second metric state. Backend maps these names exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum HostAnimationSequence {
    kCompositorAnimation = 0,
    kCompositorRasterAnimation = 14,
    kCompositorNativeAnimation = 15,
    kSETCompositorAnimation = 13,
}
pub use compositor_layers::cc::layers::layer_impl::layer_tree_host_impl::HostTraceValue;

// Merge these method declarations into HostImplServices.
pub trait HostImplHServices {
    fn MutatorHasImplOnlyScrollAnimatingElement(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool;
    fn MutatorHasImplOnlyAutoScrollAnimatingElement(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool;
    // Source: cc/trees/layer_tree_host_impl.cc:5315-5325.
    // The actual animation owner is already held by this facet. Pass only the
    // invoking Host identity; callbacks borrow that same Host synchronously.
    fn MutatorTickAnimations(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        time: compositor_scheduler::TimeTicks,
        is_active: bool,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) -> HostAnimationTickResult;
    fn MutatorHasInvalidationAnimation(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool;
    fn MutatorHasPropertyAnimation(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool;
    fn MutatorHasViewTransition(
        &self,
        host: &crate::runtime::input::MutatorHost,
    ) -> bool;
    fn MutatorUpdateAnimationState(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        start_ready: bool,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) -> bool;
    fn MutatorActivateAnimations(
        &mut self,
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
    ) -> bool;
    fn MutatorEventsIsEmpty(&self, events: &crate::runtime::host_owners::MutatorEvents) -> bool;
    fn TrackersStartSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        kind: HostAnimationSequence,
    );
    fn TrackersStopSequence(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        kind: HostAnimationSequence,
    );
    fn DidCompletePageScaleAnimationOnImplThread(&mut self, delegate: HostImplDelegateId);
    fn VideoFrameControllerOnBeginFrame(
        &mut self,
        controller: HostImplVideoFrameControllerId,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    );
    fn SetVideoNeedsBeginFrames(&mut self, delegate: HostImplDelegateId, needs: bool);
    fn GlobalTileStateTreePriority(
        &self,
        global: &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    ) -> compositor_scheduler::services::TreePriority;
    fn NewHostTraceValue(&self) -> Box<crate::runtime::host::TraceValue>;
    fn NewHostTraceValueJSON(&self) -> crate::runtime::host::TraceValue;
    fn HostTraceCategoryEnabled(&self, category: &str) -> bool;
    fn TraceTileDeletion(
        &self,
        category: &str,
        event: &str,
        id: compositor_tile::tile_types::TileTraceId,
        flow: &str,
    );
    fn TraceTileSnapshot(
        &self,
        category: &str,
        value: &mut dyn layerize_commit::property_types::PropertyTrace,
        name: &str,
        id: compositor_tile::tile_types::TileTraceId,
    );
    fn TraceRasterSourceIdRef(
        &self,
        id: compositor_tile::prioritized_tile_types::RasterSourceTraceId,
        value: &mut dyn layerize_commit::property_types::PropertyTrace,
        name: &str,
    );
    fn TileManagerBasicStateAsValueInto(
        &self,
        manager: &crate::cc::tiles::tile_manager::TileManager,
        value: &mut crate::runtime::host::TraceValue,
    );
    // viz::TracedValue::SetIDRef/Id external trace-format operation only.
    fn TraceSetHostIdRef(
        &self,
        id: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        value: &mut crate::runtime::host::TraceValue,
        name: &str,
    );
}

// Trace interface name projections only: no tree copy, geometry/state decisions.
pub struct HostFrameTraceValue<'a, V: HostTraceValue>(pub &'a mut V);
impl<V: HostTraceValue> compositor_draw::frame_data_boundary::FrameDataTraceValue
    for HostFrameTraceValue<'_, V>
{
    fn SetBoolean(&mut self, n: &str, v: bool) {
        self.0.SetBoolean(n, v);
    }
    fn BeginArray(&mut self, n: &str) {
        self.0.BeginArray(n);
    }
    fn BeginDictionary(&mut self) {
        self.0.BeginDictionaryUnnamed();
    }
    fn EndDictionary(&mut self) {
        self.0.EndDictionary();
    }
    fn EndArray(&mut self) {
        self.0.EndArray();
    }
}
pub struct HostFrameTraceJson<V: HostTraceValue>(pub V);
impl<V: HostTraceValue> compositor_draw::frame_data_boundary::FrameDataTraceValue for HostFrameTraceJson<V> {
    fn SetBoolean(&mut self, n: &str, v: bool) {
        self.0.SetBoolean(n, v);
    }
    fn BeginArray(&mut self, n: &str) {
        self.0.BeginArray(n);
    }
    fn BeginDictionary(&mut self) {
        self.0.BeginDictionaryUnnamed();
    }
    fn EndDictionary(&mut self) {
        self.0.EndDictionary();
    }
    fn EndArray(&mut self) {
        self.0.EndArray();
    }
}
impl<V: HostTraceValue> compositor_draw::frame_data_boundary::FrameDataTraceJson for HostFrameTraceJson<V> {
    fn ToFormattedJSON(&self) -> String {
        self.0.ToFormattedJSON()
    }
}
pub struct HostFrameTraceServices<'a>(pub &'a dyn HostImplServices);
impl compositor_draw::frame_data_boundary::FrameDataTraceServices
    for HostFrameTraceServices<'_>
{
    type TracedValueJSON = HostFrameTraceJson<crate::runtime::host::TraceValue>;
    fn GetClientNameForMetrics(&self) -> Option<&str> {
        self.0.GetClientNameForMetrics()
    }
    fn TraceCategoryEnabled(&self, category: &str) -> bool {
        self.0.HostTraceCategoryEnabled(category)
    }
    fn NewTracedValueJSON(&self) -> Self::TracedValueJSON {
        HostFrameTraceJson(self.0.NewHostTraceValueJSON())
    }
}

use layerize_commit::geometry::PointF;
use compositor_input::input_types::InputLayerId;
use compositor_input::input_types::ElementId;
use crate::cc::input::scrollbar::{ScrollbarOrientation, ScrollbarPart};
/// Synchronous calls into the external LayerImpl/ScrollbarLayerImplBase owner.
/// The caller validates a resident ID and lends the actual canonical tree for
/// this one call. Implementations forward to real layer methods; they retain
/// no tree borrow and contain no compositor/input policy or copied layer data.
pub trait HostImplLayerServices {
    fn Layer_Scrollbar_orientation(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> ScrollbarOrientation;
    fn Layer_Scrollbar_scroll_element_id(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> ElementId;
    fn Layer_Scrollbar_OverlayScrollbarOpacity(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32;
    fn Layer_Scrollbar_UsesAuraOverlayAnimator(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool;
    fn Layer_Scrollbar_has_find_in_page_tickmarks(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool;
    fn Layer_Scrollbar_JumpOnTrackClick(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool;
    fn Layer_Scrollbar_current_pos(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32;
    fn Layer_Scrollbar_scroll_layer_length(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32;
    fn Layer_Scrollbar_ComputeThumbQuadRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect;
    fn Layer_Scrollbar_SupportsDragSnapBack(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool;
    fn Layer_Scrollbar_ForwardTrackRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect;
    fn Layer_Scrollbar_BackTrackRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect;
    fn Layer_Scrollbar_BackButtonRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect;
    fn Layer_Scrollbar_ForwardButtonRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect;
    fn Layer_Scrollbar_ThumbThickness(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> i32;
    fn Layer_Scrollbar_ThumbLength(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> i32;
    fn Layer_Scrollbar_TrackLength(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32;
    fn Layer_Scrollbar_ScreenSpaceTransform(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>;
    fn Layer_Scrollbar_IdentifyScrollbarPart(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
        position: PointF,
    ) -> ScrollbarPart;
    fn Layer_Scrollbar_is_overlay_scrollbar(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool;
    fn Layer_Scrollbar_bounds(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> layerize_commit::geometry::Size;
    fn Layer_Scrollbar_device_scale_factor(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32;
    fn Layer_Scrollbar_ComputeHitTestableExpandedThumbQuadRect(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect;
    fn Layer_Scrollbar_thumb_thickness_scale_factor(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32;
    fn Layer_Scrollbar_SetThumbThicknessScaleFactor(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
        scale: f32,
    );
    fn Layer_Scrollbar_CanScrollOrientation(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool;
    fn Layer_Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        layer: &InputLayerId,
        opacity: f32,
        fade_out_animation: bool,
    );
}

use crate::cc::trees::layer_tree_impl::services::ElementListType;
use compositor_scheduler::TimeTicks;
// Source dependency: cc/trees/mutator_host_delegate.h:27-32 (shared cc value).
pub use layerize_commit::mutator_host::AnimationWorkletMutationState;
// Source: cc/trees/layer_tree_host_impl.cc:173-179.

// Source dependency: components/viz/common/surfaces/child_local_surface_id_allocator.h:39.
pub trait HostChildLocalSurfaceIdAllocator {
    fn GenerateId(&mut self);
}
// Source dependency: components/viz/common/frame_timing_details.h:30.
pub trait HostFrameTimingDetails {
    fn PresentationTimestamp(&self) -> TimeTicks;
}
// Source dependency: ui/latency/latency_info.h:64-67,163 (a viz frame value,
// viz_common::latency_info).
pub use viz_common::latency_info::LatencyComponentType as HostScrollLatencyComponent;
pub trait HostScrollLatency {
    fn FindLatency(&self, component: HostScrollLatencyComponent, timestamp: &mut TimeTicks)
        -> bool;
}
// Source: cc/trees/layer_tree_host_impl.cc:6279-6288.
#[derive(Clone, Copy, Debug)]
pub struct FirstScrollTrackingPayload {
    pub source_frame_number: i32,
    pub event_creation: TimeTicks,
}
// Source dependency: cc/trees/layer_context.h:69-74.
pub trait HostUnboundedLayerContext {
    fn SetUnboundedFrameSinkId(
        &mut self,
        frame_sink: &crate::runtime::types::FrameSinkId,
        local: &compositor_values::surface_id::LocalSurfaceId,
    );
    fn DismissUnboundedFrameSink(&mut self);
    fn SetUnboundedLocalSurfaceId(&mut self, local: &compositor_values::surface_id::LocalSurfaceId);
}
// Direct delegate/platform forwarding only; all branching, native flash state,
// scroll mutation and callback arithmetic are in translated chunk J.
pub trait HostImplJServices {
    // Source: cc/trees/layer_tree_host_impl.cc:6143.
    fn NotifyAnimationWorkletStateChange(
        &mut self,
        delegate: HostImplDelegateId,
        state: AnimationWorkletMutationState,
        tree_type: ElementListType,
    );
    // Source: cc/trees/layer_tree_host_impl.cc:6234,6247,6253-6254.
    fn SetNeedsImplSideInvalidation(
        &mut self,
        delegate: HostImplDelegateId,
        needs_first_draw_on_activation: bool,
    );
    // Source: cc/trees/layer_tree_host_impl.cc:6238,6242.
    fn IsInSynchronousComposite(&self, delegate: HostImplDelegateId) -> bool;
    fn IsReadyToActivate(&self, delegate: HostImplDelegateId) -> bool;
    // Source: cc/trees/layer_tree_host_impl.cc:6279-6288.
    // The root wraps a typed weak identity and payload in the successful callback.
    // Invocation resolves the current live HostImpl/context and synchronously
    // calls canonical OnFirstScrollPresented on the same compositor sequence.
    // Invalid weak targets do nothing; no second task/async queue is permitted.
    fn RouteFirstScrollCallback(
        &mut self,
        target: HostImplWeak,
        payload: FirstScrollTrackingPayload,
    ) -> crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallback;
    // Source: cc/trees/layer_tree_host_impl.cc:6447; cc/trees/unbounded_frame_sink_handler.cc:20-21.
    fn UnboundedClientIdentity(
        &mut self,
        owner: LayerTreeHostId,
    ) -> crate::runtime::host_types::UnboundedClientIdentity;
}
// Native borrow-only bridges are owned by the translated HostImpl writer:
// WithActiveTree/WithPendingTree/WithRecycleTree(context, FnOnce(tree,live_context)).
// WithInputHandler(context, FnOnce(Option<&mut crate::cc::input::input_handler::InputHandler>,live_input_facade)).
// WithScrollbarAnimationController(id,context,FnOnce(Option<&mut controller>,client)).
// WithScrollbarFlashControllers(context,FnOnce(&mut resident controller map,
//     &mut flashed_scrollbars_, &mut previously_visible_scrollable_elements_,client)).
// Scrollbar map values are Option<Box<controller>> to retain source factory-null slots.
// The approved pub LayerTreeImpl::OnScrollOffsetAnimated(id,index,offset,
//     &mut LayerTreeContext) bridge uses only its resident sibling field split,
// validates owner identity, and calls canonical ScrollTree::OnScrollOffsetAnimated.
// Source: cc/trees/layer_tree_host_impl.cc:5996-6012; cc/trees/property_tree.cc:1867-1885.

use layerize_commit::geometry::RRectF;
// gfx and Viz fields stay owned by the surrounding backend. Values below are
// exact public Viz wire outputs, not a resident tree/render-state copy.
// Source dependency: components/viz/common/hit_test/hit_test_region_list.h:20-64.
pub mod HostHitTestFlags {
    pub const kHitTestMine: u32 = 0x01;
    pub const kHitTestIgnore: u32 = 0x02;
    pub const kHitTestChildSurface: u32 = 0x04;
    pub const kHitTestAsk: u32 = 0x08;
    pub const kHitTestMouse: u32 = 0x10;
    pub const kHitTestTouch: u32 = 0x20;
    pub const kHitTestNotActive: u32 = 0x40;
    pub const kNotAsyncHitTest: u32 = 0;
    pub const kOverlappedRegion: u32 = 1;
    pub const kIrregularClip: u32 = 2;
    pub const kRegionNotActive: u32 = 4;
    pub const kAsyncHitTestReasonCount: u32 = 3;
}
// Source dependency: components/viz/common/hit_test/hit_test_region_list.h:66-88.
pub struct HostHitTestRegion {
    pub flags: u32,
    pub async_hit_test_reasons: u32,
    pub frame_sink_id: crate::runtime::types::FrameSinkId,
    pub rect: RRectF,
    pub transform: layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
}
impl Default for HostHitTestRegion {
    fn default() -> Self {
        Self {
            flags: 0,
            async_hit_test_reasons: 0,
            frame_sink_id: Default::default(),
            rect: Default::default(),
            transform: Default::default(),
        }
    }
}
// Source dependency: components/viz/common/hit_test/hit_test_region_list.h:90-123.
pub struct HostHitTestRegionList {
    pub flags: u32,
    pub async_hit_test_reasons: u32,
    pub bounds: Rect,
    pub transform: layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
    pub regions: Vec<HostHitTestRegion>,
}
impl Default for HostHitTestRegionList {
    fn default() -> Self {
        Self {
            flags: 0,
            async_hit_test_reasons: 0,
            bounds: Default::default(),
            transform: Default::default(),
            regions: Vec::new(),
        }
    }
}
// Source consumers: cc/trees/layer_tree_host_impl.cc:3780-3930. Each query reads
// the current native layer; this facade does not cache/copy a SurfaceLayer.
pub trait HostImplHitTestLayer {
    fn draws_content(&self) -> bool;
    /// Source IsSurfaceLayer()/static_cast<SurfaceLayerImpl*> share one actual
    /// subtype projection. Non-surface layers do not invent surface fields.
    fn AsHitTestSurfaceLayer(&self) -> Option<&dyn HostHitTestSurfaceLayer>;
    fn is_clipped(&self) -> bool;
}
pub trait HostHitTestSurfaceLayer {
    fn has_pointer_events_none(&self) -> bool;
    fn surface_hit_testable(&self) -> bool;
    fn surface_range_is_valid(&self) -> bool;
    fn surface_range_end(&self) -> &crate::runtime::types::SurfaceId  ;
}
// Source dependency: components/viz/common/surfaces/surface_id.h frame_sink_id().
pub trait HostHitTestSurfaceId {
    type FrameSinkId;
    fn frame_sink_id(&self) -> Self::FrameSinkId;
}
// Source dependency: gpu/config/gpu_feature_info.h:27-34.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum HostGpuFeatureStatus {
    kGpuFeatureStatusEnabled = 0,
    kGpuFeatureStatusBlocklisted = 1,
    kGpuFeatureStatusDisabled = 2,
    kGpuFeatureStatusSoftware = 3,
    kGpuFeatureStatusUndefined = 4,
    kGpuFeatureStatusMax = 5,
}
// Source dependency: gpu/config/gpu_feature_type.h:13-28.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum HostGpuFeatureType {
    GPU_FEATURE_TYPE_ACCELERATED_2D_CANVAS = 0,
    GPU_FEATURE_TYPE_ACCELERATED_WEBGL = 1,
    GPU_FEATURE_TYPE_ACCELERATED_VIDEO_DECODE = 2,
    GPU_FEATURE_TYPE_ACCELERATED_VIDEO_ENCODE = 3,
    GPU_FEATURE_TYPE_GPU_TILE_RASTERIZATION = 4,
    GPU_FEATURE_TYPE_ACCELERATED_WEBGL2 = 5,
    GPU_FEATURE_TYPE_ACCELERATED_GL = 6,
    GPU_FEATURE_TYPE_VULKAN = 7,
    GPU_FEATURE_TYPE_ACCELERATED_WEBGPU = 8,
    GPU_FEATURE_TYPE_SKIA_GRAPHITE = 9,
    GPU_FEATURE_TYPE_WEBNN = 10,
    GPU_FEATURE_TYPE_DIRECT_RENDERING_DISPLAY_COMPOSITOR = 11,
    GPU_FEATURE_TYPE_WEBGPU_ON_VK_VIA_GL_INTEROP = 12,
    NUMBER_OF_GPU_FEATURE_TYPES = 13,
}
// Live calls on the existing RAII lock; owner supplies context/GPU interfaces.
// Source consumer: cc/trees/layer_tree_host_impl.cc:3537-3579.
pub trait HostRasterContextLock {
    fn max_texture_size(&self) -> i32;
    fn BestSupportedTextureFormat(&self) -> compositor_resource::resource_types::SharedImageFormat;
    fn supports_scanout_shared_images(&self) -> bool;
    fn FeatureStatus(&self, feature: HostGpuFeatureType) -> HostGpuFeatureStatus;
    fn msaa_is_slow(&self) -> bool;
    fn avoid_stencil_buffers(&self) -> bool;
    fn BestSupportedRenderbufferFormat(&self) -> compositor_resource::resource_types::SharedImageFormat;
}
// Extend HostImplServices with this live facet. No callback below makes cc state
// decisions; canonical frame/damage/input/animation code owns all sequencing.
pub trait HostImplEServices {
    fn ScaleToEnclosingRect(&self, rect: Rect, scale: f32) -> Rect;
    fn IsLowEndDevice(&self) -> bool;
    fn FrameTokenValue(&self, token: &crate::runtime::metadata::FrameTokenGenerator) -> u32;
    fn BeginFrameTrace(&mut self) -> &mut dyn compositor_scheduler::trace_sink::TraceSink;
    fn TrackersNotifyBeginImplFrame(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    );
    fn ReportingSetNeedsRasterPropertiesAnimated(
        &mut self,
        reporter: &mut crate::runtime::host_metrics::ReportingController,
        animated: bool,
    );
    fn DevtoolsDidBeginFrame(
        &mut self,
        id: i32,
        time: compositor_scheduler::TimeTicks,
        sequence: u64,
    );
    fn LocalSurfaceIdIsNewerThan(
        &self,
        target: &compositor_values::surface_id::LocalSurfaceId,
        upcoming: &compositor_values::surface_id::LocalSurfaceId,
    ) -> bool;
    fn TrackersNotifyFrameEnd(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        current: &compositor_scheduler::begin_frame::BeginFrameArgs,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    );
    fn TraceDidNotProduceFrame(
        &self,
        ack: &crate::runtime::frame::BeginFrameAck,
        reason_name: &str,
    );
    fn FrameSinkDidNotProduceFrame(
        &mut self,
        sink: HostImplFrameSinkId,
        ack: &crate::runtime::frame::BeginFrameAck,
        reason: crate::cc::scheduler::scheduler::FrameSkippedReason,
    );
    fn DropSavedEventMetricsForNoFrameUpdate(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager);
    fn DidChangeBeginFrameSourcePaused(&mut self, delegate: HostImplDelegateId, paused: bool);
    fn SynchronousTaskGraphRunnerRunUntilIdle(
        &mut self,
        runner: &mut std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>,
    );
    fn TraceBuildHitTestData(&self);
}

// Canonical PropertyTrees pure live sibling bridge required by source
// cc/trees/layer_tree_host_impl.cc:3890-3892. Add to existing canonical impl:
// pub fn ClippedHitTestRegionIsRectangle(&self,id:i32)->bool {
//   self.effect_tree_.ClippedHitTestRegionIsRectangle(
//     id,&self.transform_tree_,&self.cached_data_)
// }

pub enum HostRasterTaskGraphRunner<'a> {
    Injected(HostImplTaskGraphRunnerId),
    Synchronous(&'a std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostSharedImageInterfaceId(pub u64);
pub trait HostImplFServices {
    fn DelegateDidLoseLayerTreeFrameSink(&mut self, delegate: HostImplDelegateId);
    fn LagTrackingClear(&mut self, lag: &mut crate::runtime::host_owners::AverageLagTrackingManager);
    fn FrameSorterReset(&mut self, sorter: &mut crate::runtime::host_owners::FrameSorter, reset_fcp: bool);
    // Source lambda is evaluated at most once, and only when trace event is enabled.
    fn TraceActivateSyncTree(
        &self,
        trace: &mut dyn FnMut() -> compositor_tree::commit_types::BeginMainFrameTraceId,
    );
    fn TracePendingTreeActivated(
        &self,
        tree: LayerTreeId,
        local: &compositor_values::surface_id::LocalSurfaceId,
    );
    fn TraceTreeSynchronization(&self, name: &str, count: Option<usize>);
    fn PromoteScrollTimelinesPendingToActive(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
    );
    fn InvalidPreviousSurfaceScreenshot(&self);
    fn DelegateDidActivateSyncTree(&mut self, delegate: HostImplDelegateId);
    fn RunTreeActivationCallback(&mut self, callback: &compositor_values::task_runner::RepeatingClosure);
    fn VerboseLogActivatedTree(&self, tree: &LayerTreeImpl);
    fn ReportingSetVisible(
        &mut self,
        reporting: &mut crate::runtime::host_metrics::ReportingController,
        visible: bool,
    );
    fn LayerContextSetVisible(
        &mut self,
        layer_context: &mut crate::runtime::host_owners::LayerContext,
        visible: bool,
    );
    fn ResourceProviderSetVisible(
        &mut self,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        visible: bool,
    );
    fn ImageDecodeFactory(&self) -> &crate::runtime::host_owners::ImageDecodeFactory;
    fn ImageDecodeContextProvider(
        &self,
        provider: Option<HostImplContextProviderId>,
    ) -> <crate::runtime::host_owners::ImageDecodeFactory as HostImplImageDecodeFactory>::RasterContextProvider;
    fn ImageDecodeDarkModeFilter(
        &self,
        id: Option<HostImplDarkModeFilterId>,
    ) -> Option<&<crate::runtime::host_owners::ImageDecodeFactory as HostImplImageDecodeFactory>::DarkModeFilter>;
    fn CreateRasterQueryQueue(
        &mut self,
        worker: HostImplContextProviderId,
    ) -> Box<crate::runtime::host_owners::RasterQueryQueue>;
    fn CreateSynchronousTaskGraphRunner(&mut self) -> Box<std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>>;
    fn FrameSinkSharedImageInterface(
        &self,
        sink: HostImplFrameSinkId,
    ) -> HostSharedImageInterfaceId;
    fn ContextProviderSharedImageInterface(
        &self,
        provider: HostImplContextProviderId,
    ) -> HostSharedImageInterfaceId;
    fn CreateZeroCopyRasterBufferProvider(
        &mut self,
        interface: HostSharedImageInterfaceId,
        is_software: bool,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider>;
    fn CreateGpuRasterBufferProvider(
        &mut self,
        interface: HostSharedImageInterfaceId,
        compositor: HostImplContextProviderId,
        worker: HostImplContextProviderId,
        overlay_candidate: bool,
        max_tile_size: Size,
        queries: Option<&crate::runtime::host_owners::RasterQueryQueue>,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider>;
    fn MissingWorkerContextForcingZeroCopy(&self);
    fn CreateOneCopyRasterBufferProvider(
        &mut self,
        interface: HostSharedImageInterfaceId,
        runner: HostImplTaskRunnerId,
        compositor: HostImplContextProviderId,
        worker: HostImplContextProviderId,
        use_partial_raster: bool,
        max_staging_bytes: i32,
        overlay_candidate: bool,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider>;
}
// This trace-only live adapter has no main-thread layer owner or fallback path.
pub struct HostPendingSynchronizationTrace<'a>(pub &'a dyn HostImplServices);
impl layerize_commit::main_callbacks::SynchronizationTrace
    for HostPendingSynchronizationTrace<'_>
{
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.0.TraceTreeSynchronization(name, count);
    }
}

use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
use crate::cc::trees::layer_tree_impl::LayerTreeImpl;

pub trait HostImplAServices {
    fn TraceHostImplAEvent(&self, name: &'static str);
    fn DelegateDidPrepareTiles(&mut self, delegate: HostImplDelegateId);
    fn CreateLatencyInfoSwapPromiseMonitor(
        &mut self,
        latency: Option<&mut crate::runtime::input::LatencyInfo>,
        owner: HostImplWeak,
    ) -> Box<dyn HostLatencyInfoSwapPromiseMonitor>;
    fn GetScopedEventMetricsMonitor(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
        callback: crate::runtime::input::EventMetricsDoneCallback,
    ) -> Box<dyn crate::runtime::input::EventMetricsScopedMonitor>;
}

pub trait HostImplBrowserControlsServices {
    fn EmitBrowserControlsDiagnostic(
        &mut self,
        event: compositor_input::browser_controls::BrowserControlsDiagnostic,
    );
}

// Integrated HostImpl source chunks B/C/G typed boundaries.
pub mod host_impl_chunk_b {
    use super::*;
    use compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken;
    use layerize_commit::geometry::Rect;
    use crate::cc::trees::layer_tree_impl::services::Color4f;
    use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
    use crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
    use layerize_commit::property_types::ViewTransitionElementResourceId;
    use crate::cc::{
        base::region::Region,
        layers::{
            append_quads_context::AppendQuadsContext, append_quads_data::AppendQuadsData,
            draw_mode::DrawMode, effect_tree_layer_list_iterator::IteratorContext,
        },
        trees::frame_data::FrameData,
    };
    use std::collections::BTreeSet;
    // Pure split of original LTI fields. Constructor belongs to LTI, whose private
    // fields are borrowed here; it performs no rendering/layout decision.
    pub struct RenderPassState<'a> {
        pub tree_id: LayerTreeId,
        pub layer_list: &'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>,
        pub property_trees: &'a mut PropertyTreesFor,
        pub render_surface_list: &'a [i32],
        pub unoccluded_screen_space_region: &'a Region<crate::runtime::skia::SkRegion>,
    }
    impl IteratorContext for RenderPassState<'_> {
        fn id(&self) -> LayerTreeId {
            self.tree_id
        }
        fn num_layers(&self) -> usize {
            use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
            self.layer_list.len()
        }
        fn LayerAtReverseIndex(&self, index: usize) -> Option<&crate::runtime::layer::CompositorLayer> {
            use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
            let len = self.layer_list.len();
            if index < len {
                Some(self.layer_list.LayerAt(len - 1 - index))
            } else {
                None
            }
        }
        fn property_trees(&self) -> &PropertyTreesFor {
            self.property_trees
        }
    }
    impl compositor_draw::frame_data_boundary::FrameDataSurfaceList
        for RenderPassState<'_>
    {
        fn ActiveTreeId(&self) -> LayerTreeId {
            self.tree_id
        }
        fn GetActiveRenderSurfaceList(&self) -> &[i32] {
            self.render_surface_list
        }
    }
    // Native Viz materials needed for source casts; other variants are left opaque.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HostQuadMaterial {
        kSharedElement,
        kCompositorRenderPass,
        Other,
    }
    pub trait HostDrawPass
    {
        fn Create() -> Box<Self>;
        fn SetNew(
            &mut self,
            id: crate::runtime::frame::RenderPassId,
            output: Rect,
            damage: Rect,
            transform: layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
        );
        fn set_damage_rect(&mut self, rect: Rect);
        fn set_has_transparent_background(&mut self, value: bool);
        fn copy_requests(&self) -> &Vec<Box<viz_common::copy_output_request::CopyOutputRequest>>;
        fn copy_requests_mut(&mut self) -> &mut Vec<Box<viz_common::copy_output_request::CopyOutputRequest>>;
        fn quad_count(&self) -> usize;
        fn quad_material(&self, index: usize) -> HostQuadMaterial;
        fn quad_shared_element_resource_id(&self, index: usize) -> ViewTransitionElementResourceId;
        fn quad_render_pass_id(&self, index: usize) -> Option<crate::runtime::frame::RenderPassId>;
        fn EraseQuadAndInvalidateAllPointers(&mut self, index: usize);
        fn quad_has_shared_quad_state(&self, index: usize) -> bool;
        fn subtree_capture_id_is_valid(&self) -> bool;
        fn filters_is_empty(&self) -> bool;
        fn backdrop_filters_is_empty(&self) -> bool;
        fn view_transition_element_resource_id(&self) -> ViewTransitionElementResourceId;
        fn CreateAndAppendSharedQuadState(&mut self) -> crate::runtime::frame::SharedQuadStateHandle;
        fn SetSharedQuadStateAll(
            &mut self,
            state: crate::runtime::frame::SharedQuadStateHandle,
            transform: layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            quad_layer_rect: Rect,
            visible_quad_layer_rect: Rect,
            mask_filter_info: layerize_commit::property_types::MaskFilterInfo,
            clip_rect: Option<Rect>,
            are_contents_opaque: bool,
            opacity: f32,
            blend_mode: compositor_tree::property_types::BlendMode,
            sorting_context: i32,
            layer_id: u32,
            fast_rounded_corner: bool,
        );
        fn CreateAndAppendSolidColorDrawQuad(&mut self) -> crate::runtime::frame::DrawQuadHandle;
        fn SolidColorDrawQuadSetNew(
            &mut self,
            quad: crate::runtime::frame::DrawQuadHandle,
            state: crate::runtime::frame::SharedQuadStateHandle,
            rect: Rect,
            visible: Rect,
            color: Color4f,
            force_anti_aliasing_off: bool,
        );
    }
    pub trait HostDrawSurface {
        fn GetDamageRect(&self) -> Rect;
        fn contributes_to_drawn_surface(&self) -> bool;
        fn ViewTransitionElementResourceId(
            &self,
            trees: &PropertyTreesFor,
        ) -> ViewTransitionElementResourceId;
        fn CreateViewTransitionCaptureRenderPass(
            &self,
            tokens: &BTreeSet<ViewTransitionToken>,
            c: &mut crate::runtime::surface::RenderPassContext<'_, '_>,
        ) -> Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>;
        fn CreateRenderPass(
            &self,
            tokens: &BTreeSet<ViewTransitionToken>,
            c: &mut crate::runtime::surface::RenderPassContext<'_, '_>,
        ) -> Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>;
        fn render_pass_id(&self) -> crate::runtime::frame::RenderPassId;
        fn view_transition_capture_render_pass_id(&self) -> crate::runtime::frame::RenderPassId;
        fn HasCopyRequest(&self, trees: &PropertyTreesFor) -> bool;
        fn AppendQuads(
            &self,
            c: &AppendQuadsContext,
            target: &mut crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>,
            data: &mut AppendQuadsData<crate::runtime::types::SurfaceId>,
            surface_context: &crate::runtime::surface::RenderPassContext<'_, '_>,
        );
        fn draw_transform(&self) -> &layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>;
    }
    pub trait HostDrawLayer
    {
        // Tracked-element lists stay native; caller iterates live borrowed flags.
        type TrackedRectLists<'a>: Iterator<Item = Self::TrackedRectList<'a>>
        where
            Self: 'a;
        type TrackedRectList<'a>: Iterator<Item = bool>
        where
            Self: 'a;
        fn tracked_element_rects_empty(&self) -> Option<bool>;
        fn tracked_element_rects(&self) -> Self::TrackedRectLists<'_>;
        // All selected resident subtypes inherit LayerImpl::WillDraw, whose
        // source provider argument is unused (cc/layers/layer_impl.cc:279-301).
        // Actual resource use is obtained inside the live Picture context.
        fn WillDraw(&mut self, mode: DrawMode, context: &mut crate::runtime::layer_context::PictureContext<'_>) -> bool;
        fn layer_tree_impl_id(&self) -> LayerTreeId;
        fn NotifyKnownResourceIdsBeforeAppendQuads(
            &mut self,
            ids: &BTreeSet<ViewTransitionElementResourceId>,
        );
        fn AppendQuads(
            &mut self,
            c: &AppendQuadsContext,
            target: &mut crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>,
            data: &mut AppendQuadsData<crate::runtime::types::SurfaceId>,
            context: &mut crate::runtime::layer_context::PictureContext<'_>,
        );
        fn HasMissingTiles(&self, context: &mut crate::runtime::layer_context::PictureContext<'_>) -> bool;
        fn screen_space_transform_is_animating(&self) -> bool;
        fn ComputeCheckerboardedNeedsRecord(
            &mut self,
            context: &mut crate::runtime::layer_context::PictureContext<'_>,
        ) -> bool;
    }
    pub trait HostImplBServices {
        fn TraceEmptyDamageRect(&self);
        fn TraceCalculateRenderPassesBegin(&self, size: u64, requires_high_res: bool);
        fn TraceCalculateRenderPassesEnd(
            &self,
            result: crate::cc::scheduler::draw_result::DrawResult,
            missing_tiles: Option<i32>,
        );
        fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool;
        // RAII crash annotations outlive only their enclosing source scope.
        fn CrashKey(&mut self, name: &str, value: HostCrashKeyValue) -> Box<dyn HostCrashKey>;
        fn DumpWillBeCheck(&self, condition: bool, message: &str);
        fn AddVisibleContentArea(&mut self, stats: HostImplRenderingStatsId, area: i64);
        fn AddApproximatedVisibleContentArea(&mut self, stats: HostImplRenderingStatsId, area: i64);
        fn TickWorkletAnimations(&mut self, host: &mut crate::runtime::input::MutatorHost);
        fn TracePrepareToDraw(&self, source_frame_number: i32);
        fn VerboseLogFrame(&self, frame: &FrameData);
        fn BeginMainFrameReasonScroll(&self) -> crate::runtime::input::BeginMainFrameReason;
        // Geometry formatting operations, never cc culling/damage algorithms.
        fn RectOutset(&self, rect: &mut Rect, amount: i32);
        fn RectInsetsString(&self, outer: Rect, inner: Rect) -> String;
    }
    pub trait HostCrashKey {}
    // Exact base crash-key kind/size preserves source annotation truncation/types.
    pub enum HostCrashKeyValue {
        String64(String),
        String32(String),
        String256(String),
        Boolean(bool),
        Number(u64),
    }
    // LTI pure split accessor proposal: fn RenderPassState(&mut self)->RenderPassState<'_>.
    // LTI shared scoped_refptr getters proposal: SharedPageScaleFactor() and
    // SharedTopControlsShownRatio()/SharedBottomControlsShownRatio() return Rc clones
    // of those three source scoped_refptr values only, never trees/siblings.
    // Native pointer identity during the frame pass walk. No pass state is copied.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum HostRenderPassLocation {
        Bounded(usize),
        Unbounded(usize),
    }
    impl HostRenderPassLocation {
        pub fn get<'a>(self, frame: &'a FrameData) -> &'a crate::runtime::frame::CompositorRenderPass::<viz_common::SoftwareFrameValues> {
            match self {
                Self::Bounded(i) => &frame.render_passes[i],
                Self::Unbounded(i) => &frame.unbounded_render_passes[i],
            }
        }
        pub fn get_mut<'a>(
            self,
            frame: &'a mut FrameData,
        ) -> &'a mut crate::runtime::frame::CompositorRenderPass::<viz_common::SoftwareFrameValues> {
            match self {
                Self::Bounded(i) => &mut frame.render_passes[i],
                Self::Unbounded(i) => &mut frame.unbounded_render_passes[i],
            }
        }
    }
    // Exact LTI pure split accessor body proposal:
    // pub fn RenderPassState(&mut self)->RenderPassState<'_> {
    //   debug_assert!(!self.needs_update_draw_properties_);
    //   RenderPassState { tree_id:self.id,layer_list:&mut self.layer_list_,
    //     property_trees:&mut self.property_trees_,render_surface_list:&self.render_surface_list_,
    //     unoccluded_screen_space_region:&self.unoccluded_screen_space_region_ }
    // }
    // SharedPageScaleFactor, SharedTopControlsShownRatio, SharedBottomControlsShownRatio
    // return Rc::clone of corresponding three source scoped_refptr members.

    // Canonical FrameData non-owning surface-list pointer resolution, live only.
    impl compositor_draw::frame_data_boundary::FrameDataSurfaceList
        for crate::cc::trees::layer_tree_impl::LayerTreeImpl
    {
        fn ActiveTreeId(&self) -> LayerTreeId {
            self.id
        }
        fn GetActiveRenderSurfaceList(&self) -> &[i32] {
            self.GetRenderSurfaceList()
        }
    }
}
pub use host_impl_chunk_b::*;
pub mod host_impl_chunk_c {
    use super::*;
    // Typed external owner operations for HostImpl source chunk C. Integrate the
    // types/bounds/services into the shared HostImpl adapter; no native cc state
    // machine, resource policy, callback arithmetic, or tree copy belongs here.
    use compositor_tree::property_types::ViewTransitionElementResourceId;
    use compositor_scheduler::begin_frame::BeginFrameArgs;
    use layerize_commit::geometry::RectF;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::WhichTree;
    use crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage;
    use crate::cc::trees::layer_tree_host_impl::services::HostImplContextProviderId;
    use crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId;
    use crate::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
    use crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerId;
    use crate::cc::trees::layer_tree_host_impl::services::HostImplWeak;
    use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceReleaseClient;
    use compositor_scheduler::TimeDelta;
    use crate::cc::trees::presentation_time_callback_buffer::PendingCallbacks;
    use std::collections::HashMap;
    // Source dependency: cc/tiles/raster_tile_priority_queue.h:23.
    pub use crate::cc::tiles::raster_tile_priority_queue::Type as HostRasterQueueType;
    // Source dependency: cc/paint/paint_op_buffer.h:111.
    pub const kMinNumberOfSlowPathsForMSAA: i32 = 6;
    // Source dependency: cc/paint/target_color_params.h:18-35; ui/gfx/color_space.h.
    pub use layerize_commit::color_space::{
        HostColorSpace, HostColorSpacePrimaryID, HostTargetColorParams,
    };
    pub trait HostDisplayColorSpaces<C> {
        fn GetRasterAndCompositeColorSpace(&self, usage: ContentColorUsage) -> C;
        fn GetHdrHeadroom(&self) -> f32;
    }
    // Source dependency: base/containers/lru_cache.h. Get updates recency, and Put
    // applies the capacity set by CreateColorSpaceCache; no extra compositor cache.
    pub trait HostColorSpaceCache<C> {
        fn Get(&mut self, key: &C) -> Option<&bool>;
        fn Put(&mut self, key: C, value: bool);
    }
    // Source dependency: cc/paint/paint_image.h:179,385,489.
    pub trait HostPaintImage {
        fn ShouldAnimate(&self) -> bool;
        fn stable_id(&self) -> PaintImageId;
    }
    pub use compositor_layers::cc::layers::layer_impl::layer_tree_host_impl::HostDisplayItemList;
    // A resident paint-owned tile, not a copied tiling/tree record.
    // Source dependency: cc/tiles/tile.h:94,126,169; cc/tiles/picture_layer_tiling.h:435.
    pub trait HostTile {
        fn tiling_id(&self) -> Option<compositor_tile::tile_types::PictureLayerTilingId>;
        fn layer_id(&self) -> i32;
        fn required_for_draw(&self) -> bool;
    }
    pub trait HostTileLayer {
        fn NotifyTileStateChanged(
            &mut self,
            tile: &crate::cc::tiles::tile::Tile,
            update_damage: bool,
            context: &mut crate::runtime::layer_context::PictureContext<'_>,
        );
    }
    pub use compositor_layers::cc::layers::layer_impl::layer_tree_host_impl::PictureLayerDisplayRead;
    /// Vtable on the actual resident PictureLayerTilingState. The external Viz
    /// serializer only reads these native geometry getters; no fields are copied.
    pub trait HostDisplayTileTiling {
        fn raster_translation(&self) -> &layerize_commit::geometry::Vector2dF;
        fn raster_scale(&self) -> &layerize_commit::geometry::Vector2dF;
        fn tile_size(&self) -> layerize_commit::geometry::Size;
        fn tiling_rect(&self) -> &layerize_commit::geometry::Rect;
    }
    pub trait HostTilePictureLayer: PictureLayerDisplayRead {
        fn ResidentDisplayTiling(
            &self,
            id: compositor_tile::tile_types::PictureLayerTilingId,
        ) -> Option<&dyn HostDisplayTileTiling>;
        fn should_batch_updated_tiles(&self) -> bool;
        /// Pure live query on this PictureLayerImpl's own resident tiling set.
        fn ResidentTilingTree(
            &self,
            id: compositor_tile::tile_types::PictureLayerTilingId,
        ) -> Option<WhichTree>;
    }
    // Source dependency: components/viz/common/view_transition_element_resource_id.h.
    pub type HostViewTransitionElementResourceRects =
        HashMap<ViewTransitionElementResourceId, RectF>;
    pub struct HostImplPostedCompositorTask<D> {
        pub target: HostImplWeak,
        pub kind: HostImplPostedCompositorTaskKind<D>,
    }
    pub enum HostImplPostedCompositorTaskKind<D> {
        LogAverageLagEvents { frame_token: u32, details: D },
        MaybeFlushPendingWork,
    }
    // Only direct native service calls. Queue arguments are live iterator borrows;
    // any required tile identity retention belongs to the existing tile owner.
    pub trait HostImplCServices: HostImplResourceReturnServices {
        fn TraceHostImplCEvent(&mut self, category: &'static str, name: &'static str);
        fn LayerContextSetTargetLocalSurfaceId(
            &mut self,
            context: &mut crate::runtime::host_owners::LayerContext,
            id: &compositor_values::surface_id::LocalSurfaceId,
        );
        fn DelegateNotifyReadyToActivate(&mut self, delegate: HostImplDelegateId);
        fn DelegateNotifyReadyToDraw(&mut self, delegate: HostImplDelegateId);
        fn UpdateDisplayTile(
            &mut self,
            context: &mut crate::runtime::host_owners::LayerContext,
            layer: &dyn PictureLayerDisplayRead,
            tiling: &dyn HostDisplayTileTiling,
            tile: &crate::cc::tiles::tile::Tile,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            sink: HostImplFrameSinkId,
            update_damage: bool,
        );
        fn DelegateDidReceiveCompositorFrameAckOnImplThread(
            &mut self,
            delegate: HostImplDelegateId,
        );
        fn PresentationFeedbackFailed(&self, details: &crate::runtime::metadata::FrameTimingDetails) -> bool;
        fn DelegateDidPresentCompositorFrameOnImplThread(
            &mut self,
            delegate: HostImplDelegateId,
            frame_token: u32,
            callbacks: PendingCallbacks<crate::runtime::metadata::PresentationFeedback, crate::runtime::metadata::FrameTimingDetails>,
            details: &crate::runtime::metadata::FrameTimingDetails,
        );
        fn PostCompositorTask(
            &mut self,
            runner: HostImplTaskRunnerId,
            location: compositor_values::task_runner::TaskLocation,
            task: HostImplPostedCompositorTask<crate::runtime::metadata::FrameTimingDetails>,
        );

        fn LagTrackingDidPresentCompositorFrame(
            &mut self,
            manager: &mut crate::runtime::host_owners::AverageLagTrackingManager,
            frame_token: u32,
            details: &crate::runtime::metadata::FrameTimingDetails,
        );
        fn DelegateNotifyCompositorMetricsTrackerResults(
            &mut self,
            delegate: HostImplDelegateId,
            results: &crate::runtime::host_metrics::CustomTrackerResults,
        );
        fn FrameTrackersNotifyPauseFrameProduction(
            &mut self,
            trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        );
        // May run stored release callbacks synchronously against the resident UI map.

        fn DelegateOnDrawForLayerTreeFrameSink(
            &mut self,
            delegate: HostImplDelegateId,
            resourceless: bool,
            skip: bool,
        );
        fn DelegateNotifyTransitionRequestFinished(
            &mut self,
            delegate: HostImplDelegateId,
            sequence_id: u32,
            rects: HostViewTransitionElementResourceRects,
        );
        fn LocalSurfaceIdIsNewerThanOrEmbeddingChanged(
            &self,
            current: &compositor_values::surface_id::LocalSurfaceId,
            other: &compositor_values::surface_id::LocalSurfaceId,
        ) -> bool;
        fn ResourceProviderSetEvicted(
            &mut self,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            evicted: bool,
        );
        fn HasCustomMetricRecorder(&self) -> bool;
        fn CustomMetricRecorderReportEventLatency(
            &mut self,
            args: &BeginFrameArgs,
            latencies: Vec<crate::runtime::host_metrics::EventLatencyData>,
        );
        #[cfg(target_os = "android")]
        fn RenderFrameMetadataObserverReportScrollJankStats(
            &mut self,
            observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
            total: u32,
            janky: u32,
        );
    }

    // Move the existing MainThreadTaskRunner/ImplThreadTaskRunner/HasImplThread
    // declarations from HostImplServices into this shared narrow base facet. The
    // full service contract inherits it; do not duplicate same-named methods.
    pub trait HostImplTaskRunnerServices {
        fn MainThreadTaskRunner(
            &self,
            provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
        ) -> HostImplTaskRunnerId;
        fn ImplThreadTaskRunner(
            &self,
            provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
        ) -> HostImplTaskRunnerId;
        fn HasImplThread(
            &self,
            provider: crate::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerProviderId,
        ) -> bool;
    }
    // HostImplCServices extends this narrow facet. Move FrameSinkContextProvider
    // from HostImplServices here as well. Native binding splits this capability
    // from the sink operation; it never manufactures a second full services owner.
    pub trait HostImplResourceReturnServices: HostImplTaskRunnerServices {
        fn FrameSinkContextProvider(
            &self,
            sink: HostImplFrameSinkId,
        ) -> Option<HostImplContextProviderId>;
        fn PostDelayedCompositorTask(
            &mut self,
            runner: HostImplTaskRunnerId,
            location: compositor_values::task_runner::TaskLocation,
            task: HostImplPostedCompositorTask<crate::runtime::metadata::FrameTimingDetails>,
            delay: TimeDelta,
        );
        fn ReceiveReturnsFromParent(
            &mut self,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            resources: Vec<crate::runtime::resources::RasterReturnedResource>,
            pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
            client: &mut dyn HostUIResourceReleaseClient,
        );
        fn ResourcePoolReduceResourceUsage(&mut self, pool: &mut crate::cc::resources::resource_pool::ResourcePool);
        fn ContextHasSupport(&self, provider: HostImplContextProviderId) -> bool;
        fn ContextSupportFlushPendingWork(&mut self, provider: HostImplContextProviderId);
    }
}
pub use host_impl_chunk_c::*;
pub mod host_impl_chunk_g {
    use super::*;
    // Typed external additions for HostImpl G. Native algorithms, queueing
    // conditions, ownership, weak checks and synchronous client forwarding remain
    // in the same translated layer_tree_host_impl.rs; only external owners live here.
    use layerize_commit::geometry::PointF;
    use layerize_commit::geometry::RectF;
    use layerize_commit::geometry::Vector2dF;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId;
    use compositor_input::input_types::ElementId;
    use crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
    use compositor_scheduler::TimeDelta;
    use compositor_scheduler::TimeTicks;
    pub trait HostDrawImage {
        type PaintImage;
        fn paint_image(&self) -> &Self::PaintImage;
    }
    // Bound required: DrawImage:HostDrawImage<PaintImage=Self::PaintImage>.
    pub trait HostDecodePaintImage: HostPaintImage {
        fn GetContentColorUsage(&self) -> ContentColorUsage;
    }
    pub trait HostScrollRenderSurface {
        fn DrawableContentRect(&self, trees: &PropertyTreesFor) -> RectF;
    }
    pub use layerize_commit::color_space::HostImageDecodingMode;
    // Source: cc/trees/layer_tree_host_impl.cc:4459-4461.
    // Native decode tracker owns/consumes this once endpoint and passes its actual
    // boolean result to canonical RunImageDecodeCallback on the compositor sequence.
    pub struct HostImageDecodeCallback {
        pub target: HostImplWeak,
        pub request_id: i32,
        pub speculative: bool,
    }
    // Source: cc/trees/layer_tree_frame_sink_client.h:33-45.
    // Bind/detach get only this lexical client facade; they may not retain it. Native
    // AsyncLayerTreeFrameSink synchronously calls SetBeginFrameSource while binding
    // and detaching (cc/mojo_embedder/async_layer_tree_frame_sink.cc:128-134,162).
    pub trait HostFrameSinkClientFacade {
        fn SetBeginFrameSource(
            &mut self,
            source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
        );
        fn ReclaimResources(
            &mut self,
            resources: Vec<crate::runtime::resources::RasterReturnedResource>,
        );
    }
    // The native owner stores only the typed weak registration identity for future
    // callbacks, never this facade or a HostImpl/Page pointer/reference.
    pub trait HostFrameSinkOperations {
        fn BindToClient(
            &mut self,
            target: HostImplWeak,
            client: &mut dyn HostFrameSinkClientFacade,
        ) -> bool;
        fn DetachFromClient(&mut self, client: &mut dyn HostFrameSinkClientFacade);
    }
    pub trait HostFrameSinkCallbackServices:
        HostImplResourceReturnServices
    {
        fn DelegateSetBeginFrameSource(
            &mut self,
            delegate: HostImplDelegateId,
            source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
        );
    }
    // Split actual native sink operation state from its independent callback
    // services. The callback facet exposes no full HostImplServices interface, no
    // native owner copy, and no duplicate resource policy/state implementation.
    pub struct HostFrameSinkAccess<'a> {
        pub sink: &'a mut dyn HostFrameSinkOperations,
        pub callbacks: &'a mut dyn HostFrameSinkCallbackServices,
    }
    // Add HostImplGServices to full services; it inherits the narrow callback facet.
    pub trait HostImplGServices: HostFrameSinkCallbackServices {
        fn MutatorSetLayerTreeMutator(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            mutator: Option<Box<crate::runtime::host_owners::LayerTreeMutator>>,
        );
        fn TraceHostImplGEvent(&mut self, category: &'static str, name: &'static str);
        // Source: cc:4447-4450. External paint owns frame-key construction/stringification.
        fn TraceQueueImageDecode(&mut self, image: &crate::runtime::paint::CpuPaintImage, frame_index: usize);
        fn CreateDrawImageForDecode(
            &mut self,
            image: &layerize_commit::paint::DrawImage,
            scale_adjustment: f32,
            frame_index: usize,
            color: HostTargetColorParams<crate::runtime::resources::RasterColorSpace>,
        ) -> layerize_commit::paint::DrawImage;
        fn SendExplicitDecodeRequestsImmediately(&self) -> bool;
        fn DelegateNotifyImageDecodeRequestFinished(
            &mut self,
            delegate: HostImplDelegateId,
            request_id: i32,
            speculative: bool,
            succeeded: bool,
        );
        fn MutatorTakeTimeUpdatedEvents(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        );
        fn DelegateClearHistory(&mut self, delegate: HostImplDelegateId);
        fn DelegateCommitDurationSampleCountForTesting(
            &self,
            delegate: HostImplDelegateId,
        ) -> usize;
        fn ResourcePoolInvalidateResources(&mut self, pool: &mut crate::cc::resources::resource_pool::ResourcePool);
        fn RasterContextOrderingBarrier(&mut self, lock: &mut crate::runtime::host_owners::RasterContextLock);
        fn FrameTrackersClearAll(&mut self, trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers);
        fn FrameSinkAccess(&mut self, sink: HostImplFrameSinkId) -> HostFrameSinkAccess<'_>;
        fn ResourceProviderReleaseAllExportedResources(
            &mut self,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
            lose: bool,
            client: &mut dyn HostUIResourceReleaseClient,
        );
        // Source factory reads existing settings and draw mode, then serializes the
        // external Viz transport settings; it must not retain a HostImpl reference.
        fn FrameSinkCreateLayerContext(
            &mut self,
            sink: HostImplFrameSinkId,
            target: HostImplWeak,
            draw_mode: HostDrawMode,
            settings: &crate::cc::trees::layer_tree_settings::LayerTreeSettings,
        ) -> Box<crate::runtime::host_owners::LayerContext>;
        fn FrameSinkIdIsValid(
            &self,
            id: &crate::runtime::types::FrameSinkId,
        ) -> bool;
        // Source: cc/resources/resource_pool.h:65 (expiration is 5 seconds).
        fn CreateResourcePool(
            &mut self,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            context: Option<HostImplContextProviderId>,
            runner: HostImplTaskRunnerId,
            expiration: TimeDelta,
            disallow_non_exact_reuse: bool,
        ) -> Box<crate::cc::resources::resource_pool::ResourcePool>;
        fn DelegateDidObserveFirstScrollDelay(
            &mut self,
            delegate: HostImplDelegateId,
            frame: i32,
            delay: TimeDelta,
            timestamp: TimeTicks,
        );
        fn MutatorImplOnlyAutoScrollAnimationCreate(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            id: ElementId,
            target: &PointF,
            current: PointF,
            velocity: f32,
            start_offset: TimeDelta,
        );
        fn MutatorImplOnlyScrollAnimationCreate(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            id: ElementId,
            target: PointF,
            current: PointF,
            delayed_by: TimeDelta,
            start_offset: TimeDelta,
        );
        fn UpdateCheckerImageDecodingHints(
            &mut self,
            manager: &mut crate::cc::tiles::tile_manager::TileManager,
            map: std::collections::BTreeMap<PaintImageId, HostImageDecodingMode>,
        );
        fn RecordAppliedScrollObservation(
            &mut self,
            manager: &mut crate::runtime::host_owners::EventsMetricsManager,
            id: ElementId,
        );
        fn NewContentForCheckerboardedScrollsPerFrame(&self) -> bool;
        fn MutatorScrollAnimationAbort(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            id: ElementId,
        );
        fn FrameTrackersStartScrollSequence(
            &mut self,
            trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
            sequence: crate::runtime::input::FrameSequenceTrackerType,
            thread: crate::runtime::input::SmoothEffectDrivingThread,
        );
        fn FrameTrackersStopSequence(
            &mut self,
            trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
            sequence: crate::runtime::input::FrameSequenceTrackerType,
        );
        fn MutatorTickScrollAnimations(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            time: TimeTicks,
            trees: &PropertyTreesFor,
        );
        fn MutatorElementHasImplOnlyScrollAnimation(
            &self,
            host: &crate::runtime::input::MutatorHost,
            id: ElementId,
        ) -> bool;
        fn MutatorImplOnlyScrollAnimationUpdateTarget(
            &mut self,
            host: &mut crate::runtime::input::MutatorHost,
            delta: Vector2dF,
            max_offset: PointF,
            time: TimeTicks,
            delayed_by: TimeDelta,
            id: ElementId,
        ) -> Option<PointF>;
        fn ChildLocalSurfaceIdAllocatorUpdateFromParent(
            &mut self,
            allocator: &mut crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
            id: &compositor_values::surface_id::LocalSurfaceId,
        );
        fn DelegateReturnResource(
            &mut self,
            delegate: HostImplDelegateId,
            resource: crate::runtime::resources::RasterReturnedResource,
        );
        fn FrameSinkNotifyNewLocalSurfaceIdExpectedWhilePaused(
            &mut self,
            sink: HostImplFrameSinkId,
        );
    }
}
pub use host_impl_chunk_g::*;

pub trait HostImplScrollbarRegistrationServices {
    fn PostDelayedAnimationTaskOnImplThread(
        &mut self,
        delegate: HostImplDelegateId,
        task: compositor_input::scrollbar_animation::ScrollbarAnimationTask,
        delay: compositor_scheduler::TimeDelta,
    );
    fn TraceScrollbarNeedsAnimate(&self);

    fn PostDelayedAutoscrollTask(
        &mut self,
        owner: HostImplWeak,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
        delay: compositor_scheduler::TimeDelta,
    );
}

mod host_impl_tree_host {
    use super::*;
    // Extra external capabilities required by canonical LayerTreeImpl TreeHost.
    // No source algorithm/state decision is defined here. Merge as a supertrait
    // of HostImplServices after review; all references are live service outputs.
    pub trait HostImplTreeHostServices {
        fn SelectionEdgeVisibilityUsesFullEdge(&self) -> bool;
        fn ViewTransitionCaptureAndDisplay(&self) -> bool;
        fn IsCCSlimmingEnabled(&self) -> bool;
        fn VideoFrameControllerClient(
            &self,
            owner: LayerTreeHostId,
        ) -> &crate::runtime::host_owners::VideoFrameControllerClient;
        fn TaskRunnerProvider(&self, id: HostImplTaskRunnerProviderId) -> &crate::runtime::host_owners::TaskRunnerProvider;
        fn WithLayerTreeFrameSink(
            &self,
            id: HostImplFrameSinkId,
            callback: &mut dyn FnMut(&crate::runtime::frame_sink::FrameSink),
        );
        fn FrameSinkRasterContext(
            &self,
            id: HostImplFrameSinkId,
        ) -> Option<&crate::runtime::host_owners::RasterContextProvider>;
        fn TraceDidActivateLayerTree(&self, owner: LayerTreeHostId, frame: i32);
        fn MissingPropertyNodeForElementId(
            &self,
            mutation: crate::cc::trees::layer_tree_impl::PropertyMutation,
        );
        fn TraceDelegatedInkMetadataPush(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata);
        fn TraceLayersUpdatedCount(&self, count: usize);
        fn TraceImageInvalidationCounts(
            &self,
            no_images: usize,
            no_invalidation: usize,
            invalidated: usize,
        );

        fn PushMutatorPropertiesTo(
            &mut self,
            state: &crate::cc::trees::commit_state::ThreadUnsafeCommitState,
            target: &mut crate::runtime::input::MutatorHost,
            trees: &crate::cc::trees::layer_tree_impl::services::MainPropertyTreesFor,
        );
        fn CreateRenderSurface(
            &mut self,
            tree: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
            id: compositor_input::input_types::ElementId,
        ) -> Box<crate::cc::layers::render_surface_impl::RenderSurfaceImpl>;
        fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32);
    }
}
pub use host_impl_tree_host::*;

/// External environment reads and metric/trace sinks used by canonical
/// cc/input/input_handler.cc. This facet owns no input state, task runner,
/// clock or feature implementation. Each call reads the current environment.
/// Now uses HostImplServices::MonotonicTimeNow; scroll reasons and metric
/// sampling reuse HostImplBServices instead of adding duplicate capabilities.
pub trait HostImplInputEnvironmentServices {
    fn InputFeatureEnabled(&self, feature: compositor_input::input_handler_types::InputFeature) -> bool;
    fn InputScrollEventDispatchMode(&self) -> String;
    fn InputLateScrollDeadlineRatio(&self) -> f64;
    fn InputTrackerType(
        &self,
        kind: compositor_input::input_handler_types::ScrollTrackingType,
    ) -> crate::runtime::input::FrameSequenceTrackerType;
    fn InputDrivingThread(
        &self,
        thread: compositor_input::input_handler_types::ScrollingThread,
    ) -> crate::runtime::input::SmoothEffectDrivingThread;
    fn InputHistogramCounts(&self, name: &str, value: f32);
    fn InputHistogramTimes(&self, name: &str, value: compositor_scheduler::TimeDelta);
    fn InputBeginTrace(
        &self,
        event: &str,
        fields: &[compositor_input::input_handler::InputTraceField],
    ) -> Box<dyn crate::runtime::input::InputTraceSpan>;
    fn InputInstantTrace(&self, event: &str, fields: &[compositor_input::input_handler::InputTraceField]);
}

pub mod host_impl_chunk_d {
    use super::*;
    use layerize_commit::geometry::PointF;
    use layerize_commit::geometry::Rect;
    use layerize_commit::geometry::Size;
    use layerize_commit::geometry::SizeF;
    use layerize_commit::geometry::Vector2dF;
    use crate::cc::trees::layer_tree_impl::services::Color4f;
    use layerize_commit::property_types::ViewTransitionElementResourceId;
    use compositor_scheduler::TimeDelta;
    use compositor_scheduler::TimeTicks;
    use std::collections::BTreeMap;
    pub trait HostMetadataTrackedElementRect:
        crate::cc::trees::layer_tree_host_impl::services::HostImplTrackedElementRect + Clone
    {
        fn should_add_to_compositor_frame_metadata(&self) -> bool;
        fn set_visible_bounds(&mut self, bounds: Rect);
    }
    pub trait HostTrackedElementRects: Default {
        type Features<'a>: Iterator<
            Item = (&'a crate::runtime::metadata::TrackedElementFeature, &'a [crate::runtime::metadata::TrackedElementRect]),
        >
        where
            Self: 'a ;
        fn is_empty(&self) -> bool;
        fn iter(&self) -> Self::Features<'_>;
        fn Append(&mut self, feature: crate::runtime::metadata::TrackedElementFeature, rect: crate::runtime::metadata::TrackedElementRect);
    }
    pub trait HostRegionCaptureBounds: Default {
        type Bounds<'a>: Iterator<Item = (&'a crate::runtime::metadata::RegionCaptureCropId, &'a Rect)>
        where
            Self: 'a ;
        fn bounds(&self) -> Self::Bounds<'_>;
        fn Set(&mut self, id: crate::runtime::metadata::RegionCaptureCropId, bounds: Rect);
    }
    pub trait HostMetadataLayer {
        fn tracked_element_rects_value(
            &self,
        ) -> Option<
            &layerize_commit::viz_metadata::TrackedElementRects,
        >;
        fn capture_bounds(
            &self,
        ) -> Option<&layerize_commit::viz_metadata::RegionCaptureBounds>;
        fn draw_opacity(&self) -> f32;
        fn DidBeginTracing(&mut self);
        // Native selected-subtype chain forwards provider only to the empty
        // LayerImpl base (h152); real cleanup borrows the current PictureContext.
        fn DidDraw(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>);
    }

    // Source dependency: components/viz/common/quads/compositor_frame_metadata.h.
    // Every operation corresponds to one native member access; default values and
    // payload storage belong to the existing Viz metadata implementation.
    pub trait HostCompositorFrameMetadata:
        Default + HostImplFrameMetadata
    {
        fn frame_token(&self) -> u32;
        fn set_frame_token(&mut self, value: u32);
        fn set_device_scale_factor(&mut self, value: f32);
        fn set_page_scale_factor(&mut self, value: f32);
        fn set_scrollable_viewport_size(&mut self, value: SizeF);
        fn set_visible_viewport_size(&mut self, value: Size);
        fn set_root_background_color(&mut self, value: Color4f);
        fn set_may_throttle_if_undrawn_frames(&mut self, value: bool);
        fn set_is_handling_interaction(&mut self, value: bool);
        fn set_is_handling_animation(&mut self, value: bool);
        fn referenced_surfaces_mut(&mut self) -> &mut Vec<compositor_values::surface_id::SurfaceRange>;
        fn set_min_page_scale_factor(&mut self, value: f32);
        fn set_top_controls_visible_height(&mut self, value: f32);
        fn top_controls_visible_height(&self) -> Option<f32>;
        fn AppendOffsetTagValue(
            &mut self,
            tag: compositor_input::offset_tag::OffsetTag,
            value: Vector2dF,
        );
        fn set_root_scroll_offset(&mut self, value: PointF);
        fn set_display_transform_hint(
            &mut self,
            value: crate::cc::trees::layer_tree_impl::services::OverlayTransform,
        );
        fn set_is_mobile_optimized(&mut self, value: bool);
        fn delegated_ink_metadata(&self) -> Option<&viz_common::compositor_frame_metadata::DelegatedInkMetadata>;
        fn set_delegated_ink_metadata(&mut self, value: Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata>);
        fn set_capture_bounds(
            &mut self,
            value: layerize_commit::viz_metadata::RegionCaptureBounds,
        );
        fn set_tracked_element_rects(
            &mut self,
            value: layerize_commit::viz_metadata::TrackedElementRects,
        );
        fn TakeTrackedElementRects(
            &mut self,
        ) -> layerize_commit::viz_metadata::TrackedElementRects;
        fn set_screenshot_destination(
            &mut self,
            value: crate::cc::trees::layer_tree_impl::services::UnguessableToken,
        );
        fn set_is_software(&mut self, value: bool);
        fn set_has_shared_element_resources(&mut self, value: bool);
        fn transition_directives_mut(&mut self) -> &mut Vec<crate::runtime::metadata::TransitionDirective>;
        fn set_deadline(&mut self, value: crate::runtime::metadata::FrameDeadline);
        fn set_interval_frame_time(&mut self, value: TimeTicks);
        fn set_interval_has_input(&mut self, value: bool);
        fn set_interval_has_user_input(&mut self, value: bool);
        fn set_major_scroll_speed(&mut self, value: f32);
        fn AppendContentInterval(
            &mut self,
            kind: HostContentFrameIntervalType,
            interval: TimeDelta,
            duplicate_count: u32,
        );
        fn set_trees_in_viz_timing_details(&mut self, value: crate::runtime::metadata::TreesInVizTiming);
        fn set_has_only_content_frame_interval_updates(&mut self, value: bool);
        fn set_activation_dependencies(&mut self, value: Vec<crate::runtime::types::SurfaceId>);
        fn set_send_frame_token_to_embedder(&mut self, value: bool);
        fn send_frame_token_to_embedder(&self) -> bool;
        fn latency_info(&self) -> &[crate::runtime::input::LatencyInfo];
        fn latency_info_mut(&mut self) -> &mut Vec<crate::runtime::input::LatencyInfo>;
        fn TakeLatencyInfo(&mut self) -> Vec<crate::runtime::input::LatencyInfo>;
        fn set_begin_frame_ack(&mut self, value: crate::runtime::frame::BeginFrameAck);
        fn begin_frame_ack(&self) -> &crate::runtime::frame::BeginFrameAck;
        fn set_submit_compositor_frame_time(&mut self, value: TimeTicks);
    }
    pub trait HostImplDServices {
        fn MakeEventMetricsSet(
            &self,
            main: Vec<compositor_values::event_metrics::EventMetrics>,
            saved: Vec<crate::runtime::input::EventMetrics>,
            raster: Vec<compositor_values::event_metrics::EventMetrics>,
        ) -> crate::runtime::input::EventMetricsSet;
        fn CollectScrollEventsFromFrame(
            &mut self,
            manager: &mut crate::runtime::host_owners::AverageLagTrackingManager,
            token: u32,
            events: &crate::runtime::input::EventMetricsSet,
        );
        fn FrameSinkSetSourceFrameNumber(&mut self, sink: HostImplFrameSinkId, number: i32);
        fn PostCompositorFrameDump(
            &mut self,
            frame: &crate::runtime::host_types::CpuFrame,
            client: bool,
            viz: bool,
            token: u32,
        );
        fn VerboseLogCompositorFrame(&self, frame: &crate::runtime::host_types::CpuFrame);
        fn FrameSinkExportFrameTiming(&mut self, sink: HostImplFrameSinkId);
        fn TraceSubmitCompositorFrame(&self, trace_id: i64, latency: &[crate::runtime::input::LatencyInfo]);
        fn FrameSinkSubmitCompositorFrame(
            &mut self,
            sink: HostImplFrameSinkId,
            frame: crate::runtime::host_types::CpuFrame,
            hit_test_data_changed: bool,
        );
        fn MutatorNextFrameHasPendingRAF(&self, host: &crate::runtime::input::MutatorHost) -> bool;
        fn MutatorHasCanvasInvalidation(&self, host: &crate::runtime::input::MutatorHost) -> bool;
        fn MutatorHasJSAnimation(&self, host: &crate::runtime::input::MutatorHost) -> bool;
        fn MutatorMainThreadAnimationsCount(
            &self,
            host: &crate::runtime::input::MutatorHost,
        ) -> usize;
        fn MutatorHasSmilAnimation(&self, host: &crate::runtime::input::MutatorHost) -> bool;
        fn StopDrawSequence(
            &mut self,
            trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
            kind: HostDrawSequence,
        );
        fn DidDrawDevtoolsFrame(&self, id: i32, sequence: u64);
        fn IssueImplThreadRenderingStatsEvent(&mut self, stats: HostImplRenderingStatsId);
        fn FrameSinksToThrottleUpdated(
            &mut self,
            delegate: HostImplDelegateId,
            ids: &std::collections::BTreeSet<
                crate::runtime::types::FrameSinkId,
            >,
        );
        fn NewContentForCheckerboardedScrollsMode(&self) -> HostCheckerboardMode;
        fn TileManagerMemoryStats<'a>(
            &self,
            manager: &'a crate::cc::tiles::tile_manager::TileManager,
        ) -> &'a crate::cc::resources::memory_history::Entry;
        fn TraceScrollDeltaThisFrame(&self, delta: Vector2dF);
        fn IsNewTrace(&self) -> bool;
        fn TraceFrameViewerSnapshot(&self, id: i32, value: &crate::runtime::host::TraceValue);
        fn UpdateHudTexture(
            &mut self,
            layer: &mut crate::runtime::layer::CompositorLayer,
            mode: crate::cc::layers::draw_mode::DrawMode,
            sink: HostImplFrameSinkId,
            provider: Option<&mut crate::runtime::host_owners::ClientResourceProvider>,
            caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
            passes: &mut Vec<Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>>,
        );
        fn ConstructTransitionDirective(
            &self,
            request: &layerize_commit::view_transition_request::ViewTransitionRequest,
            elements: &BTreeMap<ViewTransitionElementResourceId, crate::runtime::frame::RenderPassId>,
            colors: &compositor_values::display_color_spaces::RasterDisplayColorSpaces,
            delay: bool,
        ) -> crate::runtime::metadata::TransitionDirective;
        fn MakeFrameDeadline(
            &self,
            time: TimeTicks,
            frames: u32,
            interval: TimeDelta,
            lower_bound: bool,
        ) -> crate::runtime::metadata::FrameDeadline;
        fn DelegatedInkIsHovering(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata) -> bool;
        fn ObserveRenderFrameSubmission(
            &mut self,
            observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
            render_metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata<crate::CompositorHostTypes>,
            metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
            force: bool,
        );
        fn AddRendererSwapLatencyTimestamp(&self, latency: &mut crate::runtime::input::LatencyInfo, time: TimeTicks);
        fn PrepareSendResourcesToParent(
            &mut self,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            resources: &[crate::cc::trees::layer_tree_impl::services::ResourceId],
            output: &mut Vec<crate::runtime::resources::RasterTransferableResource>,
            interface: HostSharedImageInterfaceId,
        );
        fn RecordCompositorFrameQuadCount(&self, client: &str, count: usize);
        fn TraceNoDamageEarlyOut(&self);
        fn FrameSinkSetCurrentLocalSurfaceId(
            &mut self,
            sink: HostImplFrameSinkId,
            id: &compositor_values::surface_id::LocalSurfaceId,
        );
        fn IncrementFrameToken(&self, token: &mut crate::runtime::metadata::FrameTokenGenerator) -> u32;
        fn HasMainThreadAnimation(&self, types: &compositor_tree::commit_types::ActiveFrameSequenceTrackers) -> bool;
        fn HasCompositorThreadAnimation(&self, types: &compositor_tree::commit_types::ActiveFrameSequenceTrackers) -> bool;
        // Source copies this native external metadata value before setting time.
        fn CloneDelegatedInkMetadata(
            &self,
            metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata,
        ) -> Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata>;
        fn SetDelegatedInkFrameTime(&self, metadata: &mut viz_common::compositor_frame_metadata::DelegatedInkMetadata, time: TimeTicks);
        fn TraceDelegatedInkOnCompositorFrame(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata);
        fn VideoFrameControllerDidDrawFrame(&mut self, controller: HostImplVideoFrameControllerId);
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
        ) -> TimeTicks;
    }

    pub trait HostMetadataPass {
        fn has_transparent_background(&self) -> bool;
        fn quad_resource_id(&self, index: usize) -> crate::cc::trees::layer_tree_impl::services::ResourceId;
    }

    // External Viz enum identity: components/viz/common/quads/frame_interval_inputs.h:31-36.
    pub use viz_common::compositor_frame_metadata::ContentFrameIntervalType as HostContentFrameIntervalType;
    pub trait HostMetadataBeginFrameAck {
        fn frame_id(&self) -> compositor_scheduler::begin_frame::BeginFrameId;
        fn IsSequenceValid(&self) -> bool;
    }
    pub trait HostCompositorFrame: Default {
        fn metadata(&self) -> &viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>;
        fn metadata_mut(&mut self) -> &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>;
        fn set_metadata(&mut self, value: viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>);
        fn render_passes(&self) -> &[Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>];
        fn set_render_passes(&mut self, value: Vec<Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>>);
        fn resource_list_mut(&mut self) -> &mut Vec<crate::runtime::resources::RasterTransferableResource>;
    }
    // Live layer-table borrow only. PropertyTrees is passed separately to the
    // canonical history algorithm; there is no owner/backpointer or capture state.
    pub struct HostDebugDrawState<'a> {
        pub layers: &'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>,
        pub have_scroll_event_handlers: bool,
    }

    #[derive(Clone, Copy)]
    #[repr(i32)]
    pub enum HostDrawSequence {
        kRAF = 3,
        kCanvasAnimation = 10,
        kJSAnimation = 11,
        kMainThreadAnimation = 1,
        kSETMainThreadAnimation = 12,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum HostCheckerboardMode {
        kOther,
        kPerScroll,
        kPerFrame,
    }

    pub trait HostMetadataTransitionRequest {
        fn delay_layer_tree_view_deletion(&self) -> bool;
        fn IsAnimateRenderer(&self) -> bool;
    }
}
pub use host_impl_chunk_d::*;

/// The native frame-sink context-provider query, split from mutable transport.
/// No compositor state is implemented or retained by this capability.
pub trait HostColorContextServices {
    fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId>;
}
impl HostColorContextServices for dyn HostImplServices + '_ {
    fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        HostImplResourceReturnServices::FrameSinkContextProvider(self, sink)
    }
}
