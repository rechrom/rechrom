//! External native allocations supplied to HostImpl. The wrappers expose only
//! the precise native capability; none owns a compositor tree, Page or policy.
use super::resources::{RasterReturnedResource, RasterSyncToken, RasterTransferableResource};
use crate::cc::trees::layer_tree_host_impl::services::HostImplImageDecodeCache;
use crate::cc::trees::layer_tree_host_impl::services::HostRasterContextLock;
use crate::cc::trees::layer_tree_host_impl::services::HostSharedImageInterfaceId;
use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceProvider;
use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceReleaseClient;
use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceReleaseTask;
use crate::cc::trees::layer_tree_impl::services::ResourceId;
use crate::cc::trees::layer_tree_impl::services::UIResourceId;

pub trait RasterContextProviderBackend: Send + Sync {
    fn Lock(&self) -> Box<dyn HostRasterContextLock>;
}
pub type RasterContextProvider = std::sync::Arc<dyn RasterContextProviderBackend>;
pub struct ImageDecodeCache(pub Box<dyn HostImplImageDecodeCache>);
impl HostImplImageDecodeCache for ImageDecodeCache {
    fn ImageDecodeCacheIdentity(&self) -> compositor_tile::tile_manager_services::ImageDecodeCacheId {
        self.0.ImageDecodeCacheIdentity()
    }
    fn ClearCache(&mut self) {
        self.0.ClearCache()
    }
    fn SetShouldAggressivelyFreeResources(&mut self, value: bool) {
        self.0.SetShouldAggressivelyFreeResources(value)
    }
}
/// Native Viz client resource provider; the actual provider retains its import
/// and export bookkeeping. Release callbacks are always passed the current
/// call's live release client and never capture the host.
/// A call-scoped callback target for a resource returned to its actual pool.
/// Providers store only the source weak identity, never this borrowed client.
pub trait PoolReleaseClient {
    fn OnPoolResourceReleased(
        &mut self,
        callback: compositor_resource::resource_pool_boundary::ResourcePoolReleaseCallback,
        token: &RasterSyncToken,
        lost: bool,
    );
}
pub trait ClientResourceProviderBackend: HostUIResourceProvider
{
    fn CreateScopedBatchResourcesRelease(
        &mut self,
        enabled: bool,
    ) -> Box<dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientBatchResourceRelease>;

    fn SetVisible(&mut self, visible: bool);
    fn SetEvicted(&mut self, evicted: bool);
    fn ShutdownAndReleaseAllResources(&mut self, client: &mut dyn HostUIResourceReleaseClient);
    fn ReceiveReturnsFromParent(
        &mut self,
        resources: Vec<RasterReturnedResource>,
        pool: Option<&mut dyn PoolReleaseClient>,
        client: &mut dyn HostUIResourceReleaseClient,
    );
    fn ReleaseAllExportedResources(
        &mut self,
        pool: Option<&mut dyn PoolReleaseClient>,
        lose: bool,
        client: &mut dyn HostUIResourceReleaseClient,
    );
    fn PrepareSendToParent(
        &mut self,
        resources: &[ResourceId],
        output: &mut Vec<RasterTransferableResource>,
        interface: HostSharedImageInterfaceId,
    );
}
pub struct ClientResourceProvider(pub Box<dyn ClientResourceProviderBackend>);
impl HostUIResourceProvider for ClientResourceProvider
{
    fn ImportResource(
        &mut self,
        resource: RasterTransferableResource,
        release: HostUIResourceReleaseTask,
    ) -> ResourceId {
        self.0.ImportResource(resource, release)
    }
    fn RemoveImportedResource(
        &mut self,
        id: ResourceId,
        client: &mut dyn HostUIResourceReleaseClient,
    ) {
        self.0.RemoveImportedResource(id, client)
    }
}
/// The external metrics FrameSorter remains a real instance. Canonical host
/// calls Reset in its source position rather than maintaining duplicate state.
pub trait FrameSorterBackend {
    fn Reset(&mut self, reset_first_contentful_paint: bool);
    fn FirstContentfulPaintReceived(&self) -> bool;
    fn OnFirstContentfulPaintReceived(&mut self);
}
pub struct FrameSorter(pub Box<dyn FrameSorterBackend>);
impl FrameSorter {
    pub fn FirstContentfulPaintReceived(&self) -> bool {
        self.0.FirstContentfulPaintReceived()
    }
    pub fn OnFirstContentfulPaintReceived(&mut self) {
        self.0.OnFirstContentfulPaintReceived()
    }
    pub fn Reset(&mut self, reset_first_contentful_paint: bool) {
        self.0.Reset(reset_first_contentful_paint)
    }
}

// Source: cc/resources/ui_resource_request.h:17-56, a shared cc value; the
// LayerTreeImpl request facet below is impl-side.
pub use layerize_commit::ui_resource::UIResourceRequest;
// Kept: extension facet on the commit vocabulary's UIResourceRequest (foreign type).
impl crate::cc::trees::layer_tree_impl::services::LayerTreeUIResourceRequest for UIResourceRequest
{
    fn GetType(&self) -> crate::cc::trees::layer_tree_impl::services::UIResourceRequestType {
        self.kind
    }
    fn GetId(&self) -> UIResourceId {
        self.id
    }
    fn GetBitmap(&self) -> &super::host_resources::UIBitmap {
        &self.bitmap
    }
}
/// No-op scopes are not provided: a native sequence checker must be supplied
/// by the Page's executor and validates the actual calling sequence.
pub struct SequenceChecker(pub Box<dyn crate::cc::trees::presentation_time_callback_buffer::callback::SequenceChecker>);
impl crate::cc::trees::presentation_time_callback_buffer::callback::SequenceChecker for SequenceChecker {
    fn Check(&self) {
        self.0.Check()
    }
}

/// Source non-owning task-runner provider reads the injected executors. They
/// are independent resources; this constructor creates no thread or clock.
pub struct TaskRunnerProvider {
    pub main_thread: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
    pub impl_thread: Option<std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>>,
}
impl TaskRunnerProvider {
    pub fn new(
        main_thread: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
        impl_thread: Option<std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>>,
    ) -> Self {
        Self {
            main_thread,
            impl_thread,
        }
    }
}
/// The std::unique_ptr<cc::SwapPromise> the commit carries is a shared cc
/// owner (cc/trees/swap_promise.h).
pub use layerize_commit::swap_promise::SwapPromise;
/// cc::ViewTransitionRequest is a shared cc owner
/// (cc/view_transition/view_transition_request.h); its LayerTreeImpl and
/// frame-metadata facets are the impl traits below.
pub use layerize_commit::view_transition_request::{
    ViewTransitionCaptureCallback, ViewTransitionRequest,
};
impl crate::cc::trees::layer_tree_impl::services::LayerTreeViewTransitionRequest for ViewTransitionRequest {
    fn IsSave(&self) -> bool {
        ViewTransitionRequest::IsSave(self)
    }
    fn token(&self) -> compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken {
        ViewTransitionRequest::token(self)
    }
    fn sequence_id(&self) -> u32 {
        ViewTransitionRequest::sequence_id(self)
    }
}
impl crate::cc::trees::layer_tree_host_impl::services::HostMetadataTransitionRequest for ViewTransitionRequest {
    fn delay_layer_tree_view_deletion(&self) -> bool {
        ViewTransitionRequest::delay_layer_tree_view_deletion(self)
    }
    fn IsAnimateRenderer(&self) -> bool {
        ViewTransitionRequest::IsAnimateRenderer(self)
    }
}
pub struct ColorSpaceCache(
    pub  Box<
        dyn crate::cc::trees::layer_tree_host_impl::services::HostColorSpaceCache<
            super::resources::RasterColorSpace,
        >,
    >,
);
impl crate::cc::trees::layer_tree_host_impl::services::HostColorSpaceCache<super::resources::RasterColorSpace>
    for ColorSpaceCache
{
    fn Get(&mut self, key: &super::resources::RasterColorSpace) -> Option<&bool> {
        self.0.Get(key)
    }
    fn Put(&mut self, key: super::resources::RasterColorSpace, value: bool) {
        self.0.Put(key, value)
    }
}

/// Source VideoFrameControllerClient is the resident HostImpl interface. This
/// non-owning result is its checked owner identity, not a callable object that
/// could retain HostImpl. Add/remove are issued with the live HostImpl context
/// by the external video integration; the current CPU layer family has no video
/// subtype or fabricated controller instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoFrameControllerClient {
    pub owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
}

pub trait ChildLocalSurfaceIdAllocatorBackend:
    crate::cc::trees::layer_tree_host_impl::services::HostChildLocalSurfaceIdAllocator
{
    fn CurrentLocalSurfaceId(&self) -> &super::types::LocalSurfaceId;
    fn GetCurrentLocalSurfaceId(&self) -> super::types::LocalSurfaceId;
    fn UpdateFromParent(&mut self, id: &super::types::LocalSurfaceId);
}
pub struct ChildLocalSurfaceIdAllocator(pub Box<dyn ChildLocalSurfaceIdAllocatorBackend>);
impl crate::cc::trees::layer_tree_host_impl::services::HostChildLocalSurfaceIdAllocator
    for ChildLocalSurfaceIdAllocator
{
    fn GenerateId(&mut self) {
        self.0.GenerateId()
    }
}
pub trait AverageLagTrackingManagerBackend {
    fn Clear(&mut self);
    fn DidPresentCompositorFrame(
        &mut self,
        token: u32,
        details: &super::metadata::FrameTimingDetails,
    );
    fn CollectScrollEventsFromFrame(&mut self, token: u32, events: &super::input::EventMetricsSet);
}
pub struct AverageLagTrackingManager(pub Box<dyn AverageLagTrackingManagerBackend>);
impl AverageLagTrackingManager {
    pub fn CollectScrollEventsFromFrame(
        &mut self,
        token: u32,
        events: &super::input::EventMetricsSet,
    ) {
        self.0.CollectScrollEventsFromFrame(token, events)
    }
}
pub trait EventsMetricsManagerBackend {
    fn TakeSavedEventsMetrics(&mut self) -> Vec<super::input::EventMetrics>;
    fn SaveActiveEventMetrics(&mut self);
    fn SetDidScroll(&mut self, scrolled: bool);
    fn DropSavedEventMetricsForNoFrameUpdate(&mut self);
    fn DidApplyScroll(&mut self, id: compositor_input::input_types::ElementId);
    fn GetScopedMonitor(
        &mut self,
        callback: super::input::EventMetricsDoneCallback,
    ) -> Box<dyn super::input::EventMetricsScopedMonitor>;
}
pub struct EventsMetricsManager(pub Box<dyn EventsMetricsManagerBackend>);

/// Native SkColorType enum value returned by the external format conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkColorType(pub u32);
pub trait DarkModeFilterBackend: Send + Sync {
    fn ApplyToColor(
        &self,
        color: crate::cc::trees::layer_tree_impl::services::Color4f,
    ) -> crate::cc::trees::layer_tree_impl::services::Color4f;
}
pub trait ImageDecodeFactoryBackend {
    fn ToClosestSkColorType(
        &self,
        format: compositor_resource::resource_types::SharedImageFormat,
    ) -> SkColorType;
    fn CreateGpuImageDecodeCache(
        &self,
        provider: Option<RasterContextProvider>,
        color: SkColorType,
        budget: usize,
        max_texture_size: i32,
        filter: Option<&dyn DarkModeFilterBackend>,
    ) -> Box<ImageDecodeCache>;
    fn CreateSoftwareImageDecodeCache(
        &self,
        color: SkColorType,
        budget: usize,
    ) -> Box<ImageDecodeCache>;
}
pub struct ImageDecodeFactory(pub Box<dyn ImageDecodeFactoryBackend>);
impl crate::cc::trees::layer_tree_host_impl::services::HostImplImageDecodeFactory for ImageDecodeFactory {
    type ImageDecodeCache = ImageDecodeCache;
    // Source: cc/trees/layer_tree_host_impl.cc:426-440. The worker
    // provider is nullable and remains unused in the software cache branch.
    type RasterContextProvider = Option<RasterContextProvider>;
    type DarkModeFilter = dyn DarkModeFilterBackend;
    type ColorType = SkColorType;
    fn ToClosestSkColorType(
        &self,
        format: compositor_resource::resource_types::SharedImageFormat,
    ) -> SkColorType {
        self.0.ToClosestSkColorType(format)
    }
    fn CreateGpuImageDecodeCache(
        &self,
        provider: Option<RasterContextProvider>,
        color: SkColorType,
        budget: usize,
        max_texture_size: i32,
        filter: Option<&dyn DarkModeFilterBackend>,
    ) -> Box<ImageDecodeCache> {
        self.0
            .CreateGpuImageDecodeCache(provider, color, budget, max_texture_size, filter)
    }
    fn CreateSoftwareImageDecodeCache(
        &self,
        color: SkColorType,
        budget: usize,
    ) -> Box<ImageDecodeCache> {
        self.0.CreateSoftwareImageDecodeCache(color, budget)
    }
}
pub struct RasterContextLock(pub Box<dyn HostRasterContextLock>);
impl HostRasterContextLock for RasterContextLock {
    fn max_texture_size(&self) -> i32 {
        self.0.max_texture_size()
    }
    fn BestSupportedTextureFormat(&self) -> compositor_resource::resource_types::SharedImageFormat {
        self.0.BestSupportedTextureFormat()
    }
    fn supports_scanout_shared_images(&self) -> bool {
        self.0.supports_scanout_shared_images()
    }
    fn FeatureStatus(
        &self,
        feature: crate::cc::trees::layer_tree_host_impl::services::HostGpuFeatureType,
    ) -> crate::cc::trees::layer_tree_host_impl::services::HostGpuFeatureStatus {
        self.0.FeatureStatus(feature)
    }
    fn msaa_is_slow(&self) -> bool {
        self.0.msaa_is_slow()
    }
    fn avoid_stencil_buffers(&self) -> bool {
        self.0.avoid_stencil_buffers()
    }
    fn BestSupportedRenderbufferFormat(&self) -> compositor_resource::resource_types::SharedImageFormat {
        self.0.BestSupportedRenderbufferFormat()
    }
}
pub trait RenderFrameMetadataObserverBackend {
    fn BindToCurrentSequence(&mut self);
    fn DidEndScroll(&mut self);
    fn ReportScrollJankStats(&mut self, total: u32, janky: u32);
    fn ObserveRenderFrameSubmission(
        &mut self,
        metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata<crate::CompositorHostTypes>,
        frame: &mut super::metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        force: bool,
    );
}
pub struct RenderFrameMetadataObserver(
    pub Box<dyn RenderFrameMetadataObserverBackend>,
);
impl RenderFrameMetadataObserver {
    pub fn ObserveRenderFrameSubmission(
        &mut self,
        metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata<crate::CompositorHostTypes>,
        frame: &mut super::metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        force: bool,
    ) {
        self.0.ObserveRenderFrameSubmission(metadata, frame, force)
    }
}

/// External scoped GPU visibility owner. Its native destructor restores the
/// visibility state; the compositor neither caches that state nor emulates it.
pub trait ContextVisibilityBackend {}
pub struct ContextVisibility(pub Box<dyn ContextVisibilityBackend>);
/// cc::MutatorEvents (cc/trees/mutator_host.h), shared with the main half.
pub use layerize_commit::mutator_host::MutatorEvents;
/// cc::LayerTreeMutator (cc/trees/layer_tree_mutator.h) is a shared cc owner:
/// the main thread creates it and ProxyMain::SetMutator moves it to the impl
/// AnimationHost.
pub use compositor_values::layer_tree_mutator::{LayerTreeMutator, LayerTreeMutatorBackend};
/// HostImpl itself only owns/transfers the painter. Dispatch is performed by
/// the external PaintWorklet subsystem, on this same native allocation.
pub trait PaintWorkletLayerPainterBackend {
    fn DispatchWorklets(
        &mut self,
        jobs: crate::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap,
        owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
    ) -> Option<
        crate::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap,
    >;
    fn HasOngoingDispatch(&self) -> bool;
}
pub struct PaintWorkletLayerPainter(
    pub Box<dyn PaintWorkletLayerPainterBackend>,
);
/// Native Viz transport, separate from the source-owned unbounded handler.
/// Every operation is forwarded on the injected transport owner.
pub trait LayerContextBackend {
    fn SetUnboundedFrameSinkId(
        &mut self,
        sink: &super::types::FrameSinkId,
        local: &super::types::LocalSurfaceId,
    );
    fn DismissUnboundedFrameSink(&mut self);
    fn SetUnboundedLocalSurfaceId(&mut self, local: &super::types::LocalSurfaceId);
    fn SetVisible(&mut self, visible: bool);
    fn Flush(&mut self);
    fn SetTargetLocalSurfaceId(&mut self, local: &super::types::LocalSurfaceId);
}
pub struct LayerContext(pub Box<dyn LayerContextBackend>);
impl crate::cc::trees::layer_tree_host_impl::services::HostUnboundedLayerContext for LayerContext {
    fn SetUnboundedFrameSinkId(
        &mut self,
        sink: &super::types::FrameSinkId,
        local: &super::types::LocalSurfaceId,
    ) {
        self.0.SetUnboundedFrameSinkId(sink, local)
    }
    fn DismissUnboundedFrameSink(&mut self) {
        self.0.DismissUnboundedFrameSink()
    }
    fn SetUnboundedLocalSurfaceId(&mut self, local: &super::types::LocalSurfaceId) {
        self.0.SetUnboundedLocalSurfaceId(local)
    }
}
/// The native raster provider is owned here, while all acquisition/selection
/// decisions remain in canonical TileManager. Its private capability is only
/// lent by actual embedding services during the current call.
pub struct RasterBufferProvider(
    pub Box<dyn compositor_tile::tile_manager_services::RasterBufferProvider>,
);
use crate::cc::tiles::tile_manager::TileManagerRasterQueryQueue;
pub struct RasterQueryQueue(pub std::sync::Arc<dyn TileManagerRasterQueryQueue>);
