//! External live services consumed by LayerTreeHostImpl. Native owner state and
//! all cc decisions stay in translated sources; geometry/raster/Viz/platform
//! operations are supplied through typed borrowed objects and host services.
use super::{
    geometry::{Rect, Size, SizeF},
    property_tree::PropertyTreeTransform,
};
use compositor_resource::resource_types::SharedImageFormat;
use compositor_tree::region_backend::SkRegionBackend;
use crate::cc::base::region::Region;
// Source dependency: ui/gfx/display_color_spaces.h:36-45.
pub use compositor_frame::surface_id::ContentColorUsage;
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
    fn ImageDecodeCacheIdentity(&self) -> crate::adapter::tile_manager::ImageDecodeCacheId;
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

pub trait HostLatencyInfoSwapPromiseMonitor {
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
    + crate::adapter::layer_tree_impl::draw_host::LayerTreeDrawServices
    + HostImplDServices
    + super::render_surface_impl::RenderSurfaceServices
{
    /// Source AnimationHost callbacks synchronously mutate the current Host.
    /// Lend the one resident external H facet separately from the remaining
    /// services, so a live mutation target never aliases that facet's owner.
    fn WithClientFacet(
        &mut self,
        callback: &mut dyn FnMut(
            &mut dyn super::client_layer_tree_host_impl::ClientHostCapabilities,
            &mut dyn HostImplServices,
        ),
    );
    fn WithAnimationFacet(
        &mut self,
        callback: &mut dyn FnMut(&mut dyn HostImplHServices, &mut dyn HostImplServices),
    );
    fn TileExecution(&self) -> std::sync::Arc<std::sync::Mutex<crate::runtime::tile_execution::TileExecution>>;
    fn PictureReadEnvironment(&self) -> &dyn super::host_picture::HostPictureReadEnvironment;

    /// Pure split of independent external capability fields during this call.
    /// Source host/tree/manager state is not lent to or retained by any facet.
    fn WithPictureExternalParts(
        &mut self,
        callback: &mut dyn FnMut(
            &dyn super::host_picture::HostPictureReadEnvironment,
            &mut dyn super::picture_layer_impl::PictureLayerImplServices,
            &mut dyn super::host_picture::HostPictureTileServices,
            &mut dyn super::host_picture::HostPictureMutationServices,
            &mut dyn super::host_picture::HostPictureRegistrationServices,
            &mut dyn super::host_picture::HostPictureReleaseServices,
        ),
    ) ;

    // Exact external native constructors at source HostImpl initializer points.
    fn CreateChildLocalSurfaceIdAllocator(&mut self) -> crate::runtime::host_owners::ChildLocalSurfaceIdAllocator;
    fn CreateAverageLagTrackingManager(&mut self) -> crate::runtime::host_owners::AverageLagTrackingManager;
    fn CreateEventsMetricsManager(&mut self) -> crate::runtime::host_owners::EventsMetricsManager;
    fn CreateTileManager(
        &mut self,
        owner: super::layer_tree_impl::LayerTreeHostId,
        runner: HostImplTaskRunnerId,
        image_worker: std::sync::Arc<dyn crate::adapter::task_runner::SequencedTaskRunner>,
        task_limit: usize,
        running_on_renderer: bool,
        settings: crate::cc::tiles::tile_manager_settings::TileManagerSettings,
    ) -> crate::runtime::owner_types::TileManager;
    fn DefaultGlobalTileState(&self) -> crate::runtime::owner_types::GlobalTileState;
    fn CreateFrameSorter(&mut self) -> crate::runtime::owner_types::FrameSorter;
    fn CreateFrameTrackers(&mut self, single_threaded: bool) -> crate::runtime::host_metrics::FrameSequenceTrackers;
    fn ResolveSequencedTaskRunner(
        &self,
        runner: HostImplTaskRunnerId,
    ) -> std::sync::Arc<dyn super::task_runner::SequencedTaskRunner>;
    fn RouteHostRepeatingClosure(&self, task: HostImplTask)
        -> super::task_runner::RepeatingClosure;
    fn CreateColorSpaceCache(&mut self, capacity: usize) -> crate::runtime::host_owners::ColorSpaceCache;
    fn NewSequenceChecker(&self) -> crate::runtime::host_owners::SequenceChecker;
    fn InvalidFrameSinkId(
        &self,
    ) -> <crate::runtime::host_owners::ThrottleTypes as super::throttle::ThrottleTypes>::FrameSinkId;
    fn CreateImageAnimationTaskRunner(
        &mut self,
        runner: HostImplTaskRunnerId,
    ) -> Box<dyn super::image_animation::ImageAnimationTaskRunner>;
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
    ) -> Box<crate::runtime::owner_types::ClientResourceProvider>;
    fn MutatorSetDelegate(
        &mut self,
        mutator: &mut crate::runtime::owner_types::MutatorHost,
        owner: Option<super::layer_tree_impl::LayerTreeHostId>,
    );
    fn MutatorCreateEvents(
        &mut self,
        mutator: &mut crate::runtime::owner_types::MutatorHost,
    ) -> Box<crate::runtime::host_owners::MutatorEvents>;
    fn AllocateLayerTreeIdentity(
        &mut self,
    ) -> (
        super::layer_tree_impl::LayerTreeId,
        super::property_tree::PropertyTreesOwnerId,
    );
    fn TraceHostCreated(&self, id: i32);
    fn TraceHostDeleted(&self, id: i32);
    fn ReportingSetFrameSorter(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        sorter: &mut crate::runtime::owner_types::FrameSorter,
    );
    fn ReportingSetFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    );
    fn ReportingSetEventLatencyTracker(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
        owner: Option<super::layer_tree_impl::LayerTreeHostId>,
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
        provider: &mut crate::runtime::owner_types::ClientResourceProvider,
        client: &mut dyn HostUIResourceReleaseClient,
    );
    fn MutatorClearMutators(
        &mut self,
        mutator: &mut crate::runtime::owner_types::MutatorHost,
    );
    fn ReportingClearFrameSequenceTrackerCollection(
        &mut self,
        controller: &mut crate::runtime::host_metrics::ReportingController,
    );
    fn MonotonicTimeNow(&self) -> super::time::TimeTicks;
    fn BrowserControlsFeatureEnabled(
        &self,
        feature: super::browser_controls::BrowserControlsFeature,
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
        reason: crate::runtime::owner_types::BeginMainFrameReason,
    );
    fn DelegateRenewTreePriority(&mut self, delegate: HostImplDelegateId);
    fn TraceCanDrawReason(&self, reason: &'static str);
    fn ChildLocalSurfaceIdAllocatorCurrent<'a>(
        &self,
        allocator: &'a crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
    ) -> &'a crate::runtime::owner_types::LocalSurfaceId;
    fn FrameSequenceTrackerActiveTypes(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    ) -> crate::adapter::commit_types::ActiveFrameSequenceTrackers;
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
        mutator: &crate::runtime::owner_types::MutatorHost,
        scroller: super::input_types::ElementId,
    ) -> bool;
    fn SetDidScrollForMetrics(&mut self, manager: &mut crate::runtime::host_owners::EventsMetricsManager, did_scroll: bool);
    fn DelegateSetNeedsOneBeginImplFrameOnImplThread(&mut self, delegate: HostImplDelegateId);
    fn DelegateIsInsideDraw(&self, delegate: HostImplDelegateId) -> bool;
    fn DelegateSetNeedsRedrawOnImplThread(&mut self, delegate: HostImplDelegateId);
    fn ImageAnimationTraceEnabled(&self, event: &'static str) -> bool;
    fn ImageAnimationTrace(
        &mut self,
        event: &'static str,
        value: super::image_animation::ImageAnimationTraceValue<'_>,
    );
    fn IsImplThread(&self, provider: HostImplTaskRunnerProviderId) -> bool;
    fn SettingsFeatures(&self) -> &dyn super::settings::LayerTreeSettingsFeatures;
}

/// Typed weak routing token; callbacks cannot own or recover a retained host.
#[derive(Clone, Debug)]
pub struct HostImplWeak {
    pub owner: super::layer_tree_impl::LayerTreeHostId,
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


use super::layer_tree_impl::LayerTreeHostId;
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
    uid: super::layer_tree_impl::UIResourceId,
    alive: Weak<()>,
}
impl HostUIResourceReleaseTask {
    pub fn new(
        owner: LayerTreeHostId,
        uid: super::layer_tree_impl::UIResourceId,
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
        uid: super::layer_tree_impl::UIResourceId,
        sync_token: &crate::runtime::resources::RasterSyncToken,
        lost: bool,
    );
}
pub trait HostUIResourceProvider {
    fn ImportResource(
        &mut self,
        resource: crate::runtime::resources::RasterTransferableResource,
        release: HostUIResourceReleaseTask,
    ) -> crate::runtime::owner_types::ResourceId;
    /// May synchronously invoke stored once callbacks with this live client.
    /// The caller has already moved the UI data into the deleted map.
    fn RemoveImportedResource(
        &mut self,
        id: crate::runtime::owner_types::ResourceId,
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
    ) -> Option<Box<crate::runtime::owner_types::SwapPromise>>;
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
    pub tree: Option<super::layer_tree_impl::LayerTreeId>,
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
pub trait HostTraceValue: crate::adapter::property_types::PropertyTrace {
    fn ToFormattedJSON(&self) -> String;
}

// Merge these method declarations into HostImplServices.
pub trait HostImplHServices {
    fn MutatorHasImplOnlyScrollAnimatingElement(
        &self,
        host: &crate::runtime::owner_types::MutatorHost,
    ) -> bool;
    fn MutatorHasImplOnlyAutoScrollAnimatingElement(
        &self,
        host: &crate::runtime::owner_types::MutatorHost,
    ) -> bool;
    // Source: cc/trees/layer_tree_host_impl.cc:5315-5325.
    // The actual animation owner is already held by this facet. Pass only the
    // invoking Host identity; callbacks borrow that same Host synchronously.
    fn MutatorTickAnimations(
        &mut self,
        owner: crate::adapter::layer_tree_impl::LayerTreeHostId,
        time: crate::adapter::time::TimeTicks,
        is_active: bool,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn crate::adapter::animation_host::AnimationMutationTarget,
    ) -> HostAnimationTickResult;
    fn MutatorHasInvalidationAnimation(
        &self,
        host: &crate::runtime::owner_types::MutatorHost,
    ) -> bool;
    fn MutatorHasPropertyAnimation(
        &self,
        host: &crate::runtime::owner_types::MutatorHost,
    ) -> bool;
    fn MutatorHasViewTransition(
        &self,
        host: &crate::runtime::owner_types::MutatorHost,
    ) -> bool;
    fn MutatorUpdateAnimationState(
        &mut self,
        owner: crate::adapter::layer_tree_impl::LayerTreeHostId,
        start_ready: bool,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn crate::adapter::animation_host::AnimationMutationTarget,
    ) -> bool;
    fn MutatorActivateAnimations(
        &mut self,
        owner: crate::adapter::layer_tree_impl::LayerTreeHostId,
        events: Option<&mut crate::runtime::host_owners::MutatorEvents>,
        target: &mut dyn crate::adapter::animation_host::AnimationMutationTarget,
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
        args: &crate::adapter::begin_frame::BeginFrameArgs,
    );
    fn SetVideoNeedsBeginFrames(&mut self, delegate: HostImplDelegateId, needs: bool);
    fn GlobalTileStateTreePriority(
        &self,
        global: &crate::runtime::owner_types::GlobalTileState,
    ) -> crate::adapter::scheduler::TreePriority;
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
        value: &mut dyn crate::adapter::property_types::PropertyTrace,
        name: &str,
        id: compositor_tile::tile_types::TileTraceId,
    );
    fn TraceRasterSourceIdRef(
        &self,
        id: compositor_tile::prioritized_tile_types::RasterSourceTraceId,
        value: &mut dyn crate::adapter::property_types::PropertyTrace,
        name: &str,
    );
    fn TileManagerBasicStateAsValueInto(
        &self,
        manager: &crate::runtime::owner_types::TileManager,
        value: &mut crate::runtime::host::TraceValue,
    );
    // viz::TracedValue::SetIDRef/Id external trace-format operation only.
    fn TraceSetHostIdRef(
        &self,
        id: crate::adapter::layer_tree_impl::LayerTreeHostId,
        value: &mut crate::runtime::host::TraceValue,
        name: &str,
    );
}

// Trace interface name projections only: no tree copy, geometry/state decisions.
pub struct HostFrameTraceValue<'a, V: HostTraceValue>(pub &'a mut V);
impl<V: HostTraceValue> crate::adapter::frame_data::FrameDataTraceValue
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
impl<V: HostTraceValue> crate::adapter::frame_data::FrameDataTraceValue for HostFrameTraceJson<V> {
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
impl<V: HostTraceValue> crate::adapter::frame_data::FrameDataTraceJson for HostFrameTraceJson<V> {
    fn ToFormattedJSON(&self) -> String {
        self.0.ToFormattedJSON()
    }
}
pub struct HostFrameTraceServices<'a>(pub &'a dyn HostImplServices);
impl crate::adapter::frame_data::FrameDataTraceServices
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

use super::{geometry::PointF, input_handler::InputLayerId, input_types::ElementId};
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
    ) -> crate::runtime::owner_types::Transform;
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
    ) -> super::geometry::Size;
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

use super::layer_tree_impl::ElementListType;
use super::time::TimeTicks;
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
        frame_sink: &<crate::runtime::host_owners::ThrottleTypes as crate::adapter::throttle::ThrottleTypes>::FrameSinkId,
        local: &crate::runtime::owner_types::LocalSurfaceId,
    );
    fn DismissUnboundedFrameSink(&mut self);
    fn SetUnboundedLocalSurfaceId(&mut self, local: &crate::runtime::owner_types::LocalSurfaceId);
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
    ) -> crate::adapter::presentation::SuccessfulCallback;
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
// The approved pub(crate) LayerTreeImpl::OnScrollOffsetAnimated(id,index,offset,
//     &mut LayerTreeContext) bridge uses only its resident sibling field split,
// validates owner identity, and calls canonical ScrollTree::OnScrollOffsetAnimated.
// Source: cc/trees/layer_tree_host_impl.cc:5996-6012; cc/trees/property_tree.cc:1867-1885.

use super::geometry::RRectF;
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
    pub transform: crate::runtime::owner_types::Transform,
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
    pub transform: crate::runtime::owner_types::Transform,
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
    fn BeginFrameTrace(&mut self) -> &mut dyn crate::adapter::trace_sink::TraceSink;
    fn TrackersNotifyBeginImplFrame(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        args: &crate::adapter::begin_frame::BeginFrameArgs,
    );
    fn ReportingSetNeedsRasterPropertiesAnimated(
        &mut self,
        reporter: &mut crate::runtime::host_metrics::ReportingController,
        animated: bool,
    );
    fn DevtoolsDidBeginFrame(
        &mut self,
        id: i32,
        time: crate::adapter::time::TimeTicks,
        sequence: u64,
    );
    fn LocalSurfaceIdIsNewerThan(
        &self,
        target: &crate::runtime::owner_types::LocalSurfaceId,
        upcoming: &crate::runtime::owner_types::LocalSurfaceId,
    ) -> bool;
    fn TrackersNotifyFrameEnd(
        &mut self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
        current: &crate::adapter::begin_frame::BeginFrameArgs,
        args: &crate::adapter::begin_frame::BeginFrameArgs,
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
    fn FrameSorterReset(&mut self, sorter: &mut crate::runtime::owner_types::FrameSorter, reset_fcp: bool);
    // Source lambda is evaluated at most once, and only when trace event is enabled.
    fn TraceActivateSyncTree(
        &self,
        trace: &mut dyn FnMut() -> crate::adapter::commit_types::BeginMainFrameTraceId,
    );
    fn TracePendingTreeActivated(
        &self,
        tree: LayerTreeId,
        local: &crate::runtime::owner_types::LocalSurfaceId,
    );
    fn TraceTreeSynchronization(&self, name: &str, count: Option<usize>);
    fn PromoteScrollTimelinesPendingToActive(
        &mut self,
        mutator: &mut crate::runtime::owner_types::MutatorHost,
    );
    fn InvalidPreviousSurfaceScreenshot(&self);
    fn DelegateDidActivateSyncTree(&mut self, delegate: HostImplDelegateId);
    fn RunTreeActivationCallback(&mut self, callback: &crate::adapter::task_runner::RepeatingClosure);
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
        provider: &mut crate::runtime::owner_types::ClientResourceProvider,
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

use super::layer_tree_impl::LayerTreeId;
use crate::cc::trees::layer_tree_impl::LayerTreeImpl;

pub trait HostImplAServices {
    fn TraceHostImplAEvent(&self, name: &'static str);
    fn DelegateDidPrepareTiles(&mut self, delegate: HostImplDelegateId);
    fn CreateLatencyInfoSwapPromiseMonitor(
        &mut self,
        latency: Option<&mut crate::runtime::input::LatencyInfo>,
        owner: HostImplWeak,
    ) -> Box<dyn crate::runtime::input::LatencyInfoSwapPromiseMonitor>;
    fn GetScopedEventMetricsMonitor(
        &mut self,
        manager: &mut crate::runtime::host_owners::EventsMetricsManager,
        callback: crate::runtime::input::EventMetricsDoneCallback,
    ) -> Box<dyn crate::runtime::input::EventMetricsScopedMonitor>;
}

pub trait HostImplBrowserControlsServices {
    fn EmitBrowserControlsDiagnostic(
        &mut self,
        event: super::browser_controls::BrowserControlsDiagnostic,
    );
}

// Integrated HostImpl source chunks B/C/G typed boundaries.
pub mod host_impl_chunk_b {
    use super::*;
    use crate::adapter::{
        draw_property::ViewTransitionToken,
        geometry::Rect,
        layer_tree_impl::{Color4f, LayerTreeId, PropertyTreesFor},
        property_types::ViewTransitionElementResourceId,
    };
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
        pub layer_list: &'a mut crate::runtime::owner_types::LayerList,
        pub property_trees: &'a mut PropertyTreesFor,
        pub render_surface_list: &'a [i32],
        pub unoccluded_screen_space_region: &'a Region<crate::runtime::owner_types::RegionBackend>,
    }
    impl IteratorContext for RenderPassState<'_> {
        fn id(&self) -> LayerTreeId {
            self.tree_id
        }
        fn num_layers(&self) -> usize {
            use crate::adapter::layer_tree_impl::LayerTreeLayerList;
            self.layer_list.len()
        }
        fn LayerAtReverseIndex(&self, index: usize) -> Option<&crate::runtime::owner_types::Layer> {
            use crate::adapter::layer_tree_impl::LayerTreeLayerList;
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
    impl crate::adapter::frame_data::FrameDataSurfaceList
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
    pub trait HostDrawPass:
        crate::adapter::throttle::ThrottlePass<
        crate::runtime::owner_types::Transform,
        crate::runtime::owner_types::RenderPassId,
        <crate::runtime::host_owners::ThrottleTypes as crate::adapter::throttle::ThrottleTypes>::FrameSinkId,
    >
    {
        fn Create() -> Box<Self>;
        fn SetNew(
            &mut self,
            id: crate::runtime::owner_types::RenderPassId,
            output: Rect,
            damage: Rect,
            transform: crate::runtime::owner_types::Transform,
        );
        fn set_damage_rect(&mut self, rect: Rect);
        fn set_has_transparent_background(&mut self, value: bool);
        fn copy_requests(&self) -> &Vec<Box<crate::runtime::owner_types::CopyOutputRequest>>;
        fn copy_requests_mut(&mut self) -> &mut Vec<Box<crate::runtime::owner_types::CopyOutputRequest>>;
        fn quad_count(&self) -> usize;
        fn quad_material(&self, index: usize) -> HostQuadMaterial;
        fn quad_shared_element_resource_id(&self, index: usize) -> ViewTransitionElementResourceId;
        fn quad_render_pass_id(&self, index: usize) -> Option<crate::runtime::owner_types::RenderPassId>;
        fn EraseQuadAndInvalidateAllPointers(&mut self, index: usize);
        fn quad_has_shared_quad_state(&self, index: usize) -> bool;
        fn subtree_capture_id_is_valid(&self) -> bool;
        fn filters_is_empty(&self) -> bool;
        fn backdrop_filters_is_empty(&self) -> bool;
        fn view_transition_element_resource_id(&self) -> ViewTransitionElementResourceId;
        fn CreateAndAppendSharedQuadState(&mut self) -> crate::runtime::owner_types::SharedQuadStateHandle;
        fn SetSharedQuadStateAll(
            &mut self,
            state: crate::runtime::owner_types::SharedQuadStateHandle,
            transform: crate::runtime::owner_types::Transform,
            quad_layer_rect: Rect,
            visible_quad_layer_rect: Rect,
            mask_filter_info: crate::adapter::property_types::MaskFilterInfo,
            clip_rect: Option<Rect>,
            are_contents_opaque: bool,
            opacity: f32,
            blend_mode: crate::adapter::occlusion::SkBlendMode,
            sorting_context: i32,
            layer_id: u32,
            fast_rounded_corner: bool,
        );
        fn CreateAndAppendSolidColorDrawQuad(&mut self) -> crate::runtime::owner_types::DrawQuadHandle;
        fn SolidColorDrawQuadSetNew(
            &mut self,
            quad: crate::runtime::owner_types::DrawQuadHandle,
            state: crate::runtime::owner_types::SharedQuadStateHandle,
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
        ) -> Box<crate::runtime::owner_types::RenderPass>;
        fn CreateRenderPass(
            &self,
            tokens: &BTreeSet<ViewTransitionToken>,
            c: &mut crate::runtime::surface::RenderPassContext<'_, '_>,
        ) -> Box<crate::runtime::owner_types::RenderPass>;
        fn render_pass_id(&self) -> crate::runtime::owner_types::RenderPassId;
        fn view_transition_capture_render_pass_id(&self) -> crate::runtime::owner_types::RenderPassId;
        fn HasCopyRequest(&self, trees: &PropertyTreesFor) -> bool;
        fn AppendQuads(
            &self,
            c: &AppendQuadsContext,
            target: &mut crate::runtime::owner_types::RenderPass,
            data: &mut AppendQuadsData<crate::runtime::owner_types::SurfaceId>,
            surface_context: &crate::runtime::surface::RenderPassContext<'_, '_>,
        );
        fn draw_transform(&self) -> &crate::runtime::owner_types::Transform;
    }
    pub trait HostDrawLayer:
        crate::adapter::throttle::ThrottleLayer<
        <crate::runtime::host_owners::ThrottleTypes as crate::adapter::throttle::ThrottleTypes>::FrameSinkId,
    >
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
        fn WillDraw(&mut self, mode: DrawMode, context: &mut crate::runtime::owner_types::PictureLayerContext<'_>) -> bool;
        fn layer_tree_impl_id(&self) -> LayerTreeId;
        fn NotifyKnownResourceIdsBeforeAppendQuads(
            &mut self,
            ids: &BTreeSet<ViewTransitionElementResourceId>,
        );
        fn AppendQuads(
            &mut self,
            c: &AppendQuadsContext,
            target: &mut crate::runtime::owner_types::RenderPass,
            data: &mut AppendQuadsData<crate::runtime::owner_types::SurfaceId>,
            context: &mut crate::runtime::owner_types::PictureLayerContext<'_>,
        );
        fn HasMissingTiles(&self, context: &mut crate::runtime::owner_types::PictureLayerContext<'_>) -> bool;
        fn screen_space_transform_is_animating(&self) -> bool;
        fn ComputeCheckerboardedNeedsRecord(
            &mut self,
            context: &mut crate::runtime::owner_types::PictureLayerContext<'_>,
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
        fn TickWorkletAnimations(&mut self, host: &mut crate::runtime::owner_types::MutatorHost);
        fn TracePrepareToDraw(&self, source_frame_number: i32);
        fn VerboseLogFrame(&self, frame: &FrameData);
        fn BeginMainFrameReasonScroll(&self) -> crate::runtime::owner_types::BeginMainFrameReason;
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
        pub fn get<'a>(self, frame: &'a FrameData) -> &'a crate::runtime::owner_types::RenderPass {
            match self {
                Self::Bounded(i) => &frame.render_passes[i],
                Self::Unbounded(i) => &frame.unbounded_render_passes[i],
            }
        }
        pub fn get_mut<'a>(
            self,
            frame: &'a mut FrameData,
        ) -> &'a mut crate::runtime::owner_types::RenderPass {
            match self {
                Self::Bounded(i) => &mut frame.render_passes[i],
                Self::Unbounded(i) => &mut frame.unbounded_render_passes[i],
            }
        }
    }
    pub struct BorrowedFrameThrottle<'a> {
        frame: &'a FrameData,
    }
    impl<'a> BorrowedFrameThrottle<'a> {
        pub fn new(frame: &'a FrameData) -> Self {
            Self { frame }
        }
    }
    impl crate::adapter::throttle::ThrottleTypes for BorrowedFrameThrottle<'_> {
        type Transform = crate::runtime::owner_types::Transform;
        type PassId = crate::runtime::owner_types::RenderPassId;
        type FrameSinkId =
            <crate::runtime::host_owners::ThrottleTypes as crate::adapter::throttle::ThrottleTypes>::FrameSinkId;
        type PassHandle = HostRenderPassLocation;
        type Pass = crate::runtime::owner_types::RenderPass;
    }
    impl crate::adapter::throttle::ThrottleContext for BorrowedFrameThrottle<'_> {
        fn pass(&self, id: Self::PassHandle) -> &Self::Pass {
            id.get(self.frame)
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
    impl crate::adapter::frame_data::FrameDataSurfaceList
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
    use crate::adapter::{
        begin_frame::BeginFrameArgs,
        geometry::RectF,
        image_animation::{PaintImageId, WhichTree},
        layer_tree_host_impl::{
            ContentColorUsage, HostImplContextProviderId, HostImplDelegateId, HostImplFrameSinkId,
            HostImplTaskRunnerId, HostImplWeak, HostUIResourceReleaseClient,
        },
        time::TimeDelta,
    };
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
    pub trait HostDisplayItemList {
        fn num_slow_paths_up_to_min_for_MSAA(&self) -> i32;
        fn has_non_aa_paint(&self) -> bool;
    }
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
            tile: &crate::runtime::owner_types::Tile,
            update_damage: bool,
            context: &mut crate::runtime::owner_types::PictureLayerContext<'_>,
        );
    }
    pub trait PictureLayerDisplayRead {
        fn id(&self) -> i32;
    }
    /// Vtable on the actual resident PictureLayerTilingState. The external Viz
    /// serializer only reads these native geometry getters; no fields are copied.
    pub trait HostDisplayTileTiling {
        fn raster_translation(&self) -> &crate::adapter::geometry::Vector2dF;
        fn raster_scale(&self) -> &crate::adapter::geometry::Vector2dF;
        fn tile_size(&self) -> crate::adapter::geometry::Size;
        fn tiling_rect(&self) -> &crate::adapter::geometry::Rect;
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
            id: &crate::runtime::owner_types::LocalSurfaceId,
        );
        fn DelegateNotifyReadyToActivate(&mut self, delegate: HostImplDelegateId);
        fn DelegateNotifyReadyToDraw(&mut self, delegate: HostImplDelegateId);
        fn UpdateDisplayTile(
            &mut self,
            context: &mut crate::runtime::host_owners::LayerContext,
            layer: &dyn PictureLayerDisplayRead,
            tiling: &dyn HostDisplayTileTiling,
            tile: &crate::runtime::owner_types::Tile,
            provider: &mut crate::runtime::owner_types::ClientResourceProvider,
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
            location: crate::adapter::task_runner::TaskLocation,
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
            current: &crate::runtime::owner_types::LocalSurfaceId,
            other: &crate::runtime::owner_types::LocalSurfaceId,
        ) -> bool;
        fn ResourceProviderSetEvicted(
            &mut self,
            provider: &mut crate::runtime::owner_types::ClientResourceProvider,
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
            provider: crate::adapter::layer_tree_host_impl::HostImplTaskRunnerProviderId,
        ) -> HostImplTaskRunnerId;
        fn ImplThreadTaskRunner(
            &self,
            provider: crate::adapter::layer_tree_host_impl::HostImplTaskRunnerProviderId,
        ) -> HostImplTaskRunnerId;
        fn HasImplThread(
            &self,
            provider: crate::adapter::layer_tree_host_impl::HostImplTaskRunnerProviderId,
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
            location: crate::adapter::task_runner::TaskLocation,
            task: HostImplPostedCompositorTask<crate::runtime::metadata::FrameTimingDetails>,
            delay: TimeDelta,
        );
        fn ReceiveReturnsFromParent(
            &mut self,
            provider: &mut crate::runtime::owner_types::ClientResourceProvider,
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
    use crate::adapter::{
        geometry::{PointF, RectF, Vector2dF},
        image_animation::PaintImageId,
        input_types::ElementId,
        layer_tree_impl::{PropertyTreesFor},
        time::{TimeDelta, TimeTicks},
    };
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
            source: Option<&std::sync::Arc<dyn crate::adapter::scheduler_host::BeginFrameSource>>,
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
            source: Option<&std::sync::Arc<dyn crate::adapter::scheduler_host::BeginFrameSource>>,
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
            host: &mut crate::runtime::owner_types::MutatorHost,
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
            host: &mut crate::runtime::owner_types::MutatorHost,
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
            provider: &mut crate::runtime::owner_types::ClientResourceProvider,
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
            id: &<crate::runtime::host_owners::ThrottleTypes as crate::adapter::throttle::ThrottleTypes>::FrameSinkId,
        ) -> bool;
        // Source: cc/resources/resource_pool.h:65 (expiration is 5 seconds).
        fn CreateResourcePool(
            &mut self,
            provider: &mut crate::runtime::owner_types::ClientResourceProvider,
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
            host: &mut crate::runtime::owner_types::MutatorHost,
            id: ElementId,
            target: &PointF,
            current: PointF,
            velocity: f32,
            start_offset: TimeDelta,
        );
        fn MutatorImplOnlyScrollAnimationCreate(
            &mut self,
            host: &mut crate::runtime::owner_types::MutatorHost,
            id: ElementId,
            target: PointF,
            current: PointF,
            delayed_by: TimeDelta,
            start_offset: TimeDelta,
        );
        fn UpdateCheckerImageDecodingHints(
            &mut self,
            manager: &mut crate::runtime::owner_types::TileManager,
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
            host: &mut crate::runtime::owner_types::MutatorHost,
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
            host: &mut crate::runtime::owner_types::MutatorHost,
            time: TimeTicks,
            trees: &PropertyTreesFor,
        );
        fn MutatorElementHasImplOnlyScrollAnimation(
            &self,
            host: &crate::runtime::owner_types::MutatorHost,
            id: ElementId,
        ) -> bool;
        fn MutatorImplOnlyScrollAnimationUpdateTarget(
            &mut self,
            host: &mut crate::runtime::owner_types::MutatorHost,
            delta: Vector2dF,
            max_offset: PointF,
            time: TimeTicks,
            delayed_by: TimeDelta,
            id: ElementId,
        ) -> Option<PointF>;
        fn ChildLocalSurfaceIdAllocatorUpdateFromParent(
            &mut self,
            allocator: &mut crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
            id: &crate::runtime::owner_types::LocalSurfaceId,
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
        task: crate::adapter::scrollbar_animation::ScrollbarAnimationTask,
        delay: crate::adapter::time::TimeDelta,
    );
    fn TraceScrollbarNeedsAnimate(&self);

    fn PostDelayedAutoscrollTask(
        &mut self,
        owner: HostImplWeak,
        task: super::scrollbar::AutoscrollTask,
        delay: super::time::TimeDelta,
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
        ) -> &crate::runtime::owner_types::VideoFrameControllerClient;
        fn TaskRunnerProvider(&self, id: HostImplTaskRunnerProviderId) -> &crate::runtime::owner_types::TaskRunnerProvider;
        fn WithLayerTreeFrameSink(
            &self,
            id: HostImplFrameSinkId,
            callback: &mut dyn FnMut(&crate::runtime::owner_types::LayerTreeFrameSink),
        );
        fn FrameSinkRasterContext(
            &self,
            id: HostImplFrameSinkId,
        ) -> Option<&crate::runtime::owner_types::RasterContextProvider>;
        fn TraceDidActivateLayerTree(&self, owner: LayerTreeHostId, frame: i32);
        fn MissingPropertyNodeForElementId(
            &self,
            mutation: crate::cc::trees::layer_tree_impl::PropertyMutation,
        );
        fn TraceDelegatedInkMetadataPush(&self, metadata: &crate::runtime::owner_types::DelegatedInkMetadata);
        fn TraceLayersUpdatedCount(&self, count: usize);
        fn TraceImageInvalidationCounts(
            &self,
            no_images: usize,
            no_invalidation: usize,
            invalidated: usize,
        );

        fn PushMutatorPropertiesTo(
            &mut self,
            state: &crate::runtime::owner_types::UnsafeCommitState,
            target: &mut crate::runtime::owner_types::MutatorHost,
            trees: &crate::adapter::layer_tree_impl::MainPropertyTreesFor,
        );
        fn CreateRenderSurface(
            &mut self,
            tree: crate::adapter::layer_tree_impl::LayerTreeId,
            id: crate::adapter::input_types::ElementId,
        ) -> Box<crate::runtime::owner_types::RenderSurface>;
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
    fn InputFeatureEnabled(&self, feature: super::input_handler::InputFeature) -> bool;
    fn InputScrollEventDispatchMode(&self) -> String;
    fn InputLateScrollDeadlineRatio(&self) -> f64;
    fn InputTrackerType(
        &self,
        kind: super::input_handler::ScrollTrackingType,
    ) -> crate::runtime::input::FrameSequenceTrackerType;
    fn InputDrivingThread(
        &self,
        thread: super::input_handler::ScrollingThread,
    ) -> crate::runtime::input::SmoothEffectDrivingThread;
    fn InputHistogramCounts(&self, name: &str, value: f32);
    fn InputHistogramTimes(&self, name: &str, value: super::time::TimeDelta);
    fn InputBeginTrace(
        &self,
        event: &str,
        fields: &[super::input_handler::InputTraceField],
    ) -> Box<dyn crate::runtime::input::InputTraceSpan>;
    fn InputInstantTrace(&self, event: &str, fields: &[super::input_handler::InputTraceField]);
}

pub mod host_impl_chunk_d {
    use super::*;
    use crate::adapter::{
        geometry::{PointF, Rect, Size, SizeF, Vector2dF},
        layer_tree_impl::{Color4f},
        property_types::ViewTransitionElementResourceId,
        time::{TimeDelta, TimeTicks},
    };
    use std::collections::BTreeMap;
    pub trait HostMetadataTrackedElementRect:
        crate::adapter::layer_tree_host_impl::HostImplTrackedElementRect + Clone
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
            &crate::runtime::owner_types::TrackedElementRects,
        >;
        fn capture_bounds(
            &self,
        ) -> Option<&crate::runtime::owner_types::RegionCaptureBounds>;
        fn draw_opacity(&self) -> f32;
        fn DidBeginTracing(&mut self);
        // Native selected-subtype chain forwards provider only to the empty
        // LayerImpl base (h152); real cleanup borrows the current PictureContext.
        fn DidDraw(&mut self, context: &mut crate::runtime::owner_types::PictureLayerContext<'_>);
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
        fn referenced_surfaces_mut(&mut self) -> &mut Vec<crate::runtime::owner_types::SurfaceRange>;
        fn set_min_page_scale_factor(&mut self, value: f32);
        fn set_top_controls_visible_height(&mut self, value: f32);
        fn top_controls_visible_height(&self) -> Option<f32>;
        fn AppendOffsetTagValue(
            &mut self,
            tag: crate::adapter::input_services::OffsetTag,
            value: Vector2dF,
        );
        fn set_root_scroll_offset(&mut self, value: PointF);
        fn set_display_transform_hint(
            &mut self,
            value: crate::adapter::layer_tree_impl::OverlayTransform,
        );
        fn set_is_mobile_optimized(&mut self, value: bool);
        fn delegated_ink_metadata(&self) -> Option<&crate::runtime::owner_types::DelegatedInkMetadata>;
        fn set_delegated_ink_metadata(&mut self, value: Box<crate::runtime::owner_types::DelegatedInkMetadata>);
        fn set_capture_bounds(
            &mut self,
            value: crate::runtime::owner_types::RegionCaptureBounds,
        );
        fn set_tracked_element_rects(
            &mut self,
            value: crate::runtime::owner_types::TrackedElementRects,
        );
        fn TakeTrackedElementRects(
            &mut self,
        ) -> crate::runtime::owner_types::TrackedElementRects;
        fn set_screenshot_destination(
            &mut self,
            value: crate::adapter::layer_tree_impl::UnguessableToken,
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
        fn set_activation_dependencies(&mut self, value: Vec<crate::runtime::owner_types::SurfaceId>);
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
            main: Vec<crate::runtime::owner_types::EventMetrics>,
            saved: Vec<crate::runtime::input::EventMetrics>,
            raster: Vec<crate::runtime::owner_types::EventMetrics>,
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
        fn MutatorNextFrameHasPendingRAF(&self, host: &crate::runtime::owner_types::MutatorHost) -> bool;
        fn MutatorHasCanvasInvalidation(&self, host: &crate::runtime::owner_types::MutatorHost) -> bool;
        fn MutatorHasJSAnimation(&self, host: &crate::runtime::owner_types::MutatorHost) -> bool;
        fn MutatorMainThreadAnimationsCount(
            &self,
            host: &crate::runtime::owner_types::MutatorHost,
        ) -> usize;
        fn MutatorHasSmilAnimation(&self, host: &crate::runtime::owner_types::MutatorHost) -> bool;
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
                <crate::runtime::host_owners::ThrottleTypes as crate::adapter::throttle::ThrottleTypes>::FrameSinkId,
            >,
        );
        fn NewContentForCheckerboardedScrollsMode(&self) -> HostCheckerboardMode;
        fn TileManagerMemoryStats<'a>(
            &self,
            manager: &'a crate::runtime::owner_types::TileManager,
        ) -> &'a crate::cc::resources::memory_history::Entry;
        fn TraceScrollDeltaThisFrame(&self, delta: Vector2dF);
        fn IsNewTrace(&self) -> bool;
        fn TraceFrameViewerSnapshot(&self, id: i32, value: &crate::runtime::host::TraceValue);
        fn UpdateHudTexture(
            &mut self,
            layer: &mut crate::runtime::owner_types::Layer,
            mode: crate::cc::layers::draw_mode::DrawMode,
            sink: HostImplFrameSinkId,
            provider: Option<&mut crate::runtime::owner_types::ClientResourceProvider>,
            caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
            passes: &mut Vec<Box<crate::runtime::owner_types::RenderPass>>,
        );
        fn ConstructTransitionDirective(
            &self,
            request: &crate::runtime::owner_types::ViewTransitionRequest,
            elements: &BTreeMap<ViewTransitionElementResourceId, crate::runtime::owner_types::RenderPassId>,
            colors: &crate::runtime::owner_types::DisplayColorSpaces,
            delay: bool,
        ) -> crate::runtime::metadata::TransitionDirective;
        fn MakeFrameDeadline(
            &self,
            time: TimeTicks,
            frames: u32,
            interval: TimeDelta,
            lower_bound: bool,
        ) -> crate::runtime::metadata::FrameDeadline;
        fn DelegatedInkIsHovering(&self, metadata: &crate::runtime::owner_types::DelegatedInkMetadata) -> bool;
        fn ObserveRenderFrameSubmission(
            &mut self,
            observer: &mut crate::runtime::host_owners::RenderFrameMetadataObserver,
            render_metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata<crate::CompositorTypes>,
            metadata: &mut crate::runtime::owner_types::CompositorFrameMetadata,
            force: bool,
        );
        fn AddRendererSwapLatencyTimestamp(&self, latency: &mut crate::runtime::input::LatencyInfo, time: TimeTicks);
        fn PrepareSendResourcesToParent(
            &mut self,
            provider: &mut crate::runtime::owner_types::ClientResourceProvider,
            resources: &[crate::adapter::layer_tree_impl::ResourceId],
            output: &mut Vec<crate::runtime::resources::RasterTransferableResource>,
            interface: HostSharedImageInterfaceId,
        );
        fn RecordCompositorFrameQuadCount(&self, client: &str, count: usize);
        fn TraceNoDamageEarlyOut(&self);
        fn FrameSinkSetCurrentLocalSurfaceId(
            &mut self,
            sink: HostImplFrameSinkId,
            id: &crate::runtime::owner_types::LocalSurfaceId,
        );
        fn IncrementFrameToken(&self, token: &mut crate::runtime::metadata::FrameTokenGenerator) -> u32;
        fn HasMainThreadAnimation(&self, types: &crate::adapter::commit_types::ActiveFrameSequenceTrackers) -> bool;
        fn HasCompositorThreadAnimation(&self, types: &crate::adapter::commit_types::ActiveFrameSequenceTrackers) -> bool;
        // Source copies this native external metadata value before setting time.
        fn CloneDelegatedInkMetadata(
            &self,
            metadata: &crate::runtime::owner_types::DelegatedInkMetadata,
        ) -> Box<crate::runtime::owner_types::DelegatedInkMetadata>;
        fn SetDelegatedInkFrameTime(&self, metadata: &mut crate::runtime::owner_types::DelegatedInkMetadata, time: TimeTicks);
        fn TraceDelegatedInkOnCompositorFrame(&self, metadata: &crate::runtime::owner_types::DelegatedInkMetadata);
        fn VideoFrameControllerDidDrawFrame(&mut self, controller: HostImplVideoFrameControllerId);
        fn LayerContextUpdateDisplayTreeFrom(
            &mut self,
            layer_context: &mut crate::runtime::host_owners::LayerContext,
            tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
            resource_provider: &mut crate::runtime::owner_types::ClientResourceProvider,
            shared_image_interface: HostSharedImageInterfaceId,
            damage: Rect,
            has_damage: bool,
            is_flush: bool,
            latency_info: Vec<crate::runtime::input::LatencyInfo>,
            tracked: crate::runtime::owner_types::TrackedElementRects,
        ) -> TimeTicks;
    }

    pub trait HostMetadataPass {
        fn has_transparent_background(&self) -> bool;
        fn quad_resource_id(&self, index: usize) -> crate::adapter::layer_tree_impl::ResourceId;
    }

    // External Viz enum identity: components/viz/common/quads/frame_interval_inputs.h:31-36.
    pub use viz_common::compositor_frame_metadata::ContentFrameIntervalType as HostContentFrameIntervalType;
    pub trait HostMetadataBeginFrameAck {
        fn frame_id(&self) -> crate::adapter::begin_frame::BeginFrameId;
        fn IsSequenceValid(&self) -> bool;
    }
    pub trait HostCompositorFrame: Default {
        fn metadata(&self) -> &crate::runtime::owner_types::CompositorFrameMetadata;
        fn metadata_mut(&mut self) -> &mut crate::runtime::owner_types::CompositorFrameMetadata;
        fn set_metadata(&mut self, value: crate::runtime::owner_types::CompositorFrameMetadata);
        fn render_passes(&self) -> &[Box<crate::runtime::owner_types::RenderPass>];
        fn set_render_passes(&mut self, value: Vec<Box<crate::runtime::owner_types::RenderPass>>);
        fn resource_list_mut(&mut self) -> &mut Vec<crate::runtime::resources::RasterTransferableResource>;
    }
    // Live layer-table borrow only. PropertyTrees is passed separately to the
    // canonical history algorithm; there is no owner/backpointer or capture state.
    pub struct HostDebugDrawState<'a> {
        pub layers: &'a mut crate::runtime::owner_types::LayerList,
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
