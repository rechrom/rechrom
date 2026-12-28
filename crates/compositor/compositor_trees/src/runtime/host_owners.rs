//! External native allocations supplied to HostImpl. The wrappers expose only
//! the precise native capability; none owns a compositor tree, Page or policy.
use super::resources::{RasterReturnedResource, RasterSyncToken, RasterTransferableResource};
use crate::cc::trees::layer_tree_host_impl::services::HostImplImageDecodeCache;
use crate::cc::trees::layer_tree_host_impl::services::HostSharedImageInterfaceId;
use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceProvider;
use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceReleaseTask;
use crate::cc::trees::layer_tree_impl::services::ResourceId;
use crate::cc::trees::layer_tree_impl::services::UIResourceId;

/// viz::RasterContextProvider (components/viz/common/gpu). The CPU compositor
/// has no GPU context, so the type has no value: every provider slot holds the
/// source's null provider.
#[derive(Clone)]
pub enum RasterContextProvider {}
impl RasterContextProvider {
    pub fn Lock(&self) -> RasterContextLock {
        match *self {}
    }
}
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
/// A pool callback runs on the live ResourcePool lent for this call;
/// providers store only the source weak identity, never the borrowed pool.
// Kept: engine service injected by the compositor facade (the Viz client
// resource provider over the injected raster provider's shared images).
pub trait ClientResourceProviderBackend: HostUIResourceProvider
{
    fn CreateScopedBatchResourcesRelease(
        &mut self,
        enabled: bool,
    ) -> Box<dyn crate::cc::trees::client_layer_tree_host_impl::services::ClientBatchResourceRelease>;

    fn SetVisible(&mut self, visible: bool);
    fn SetEvicted(&mut self, evicted: bool);
    fn ShutdownAndReleaseAllResources(&mut self, client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>);
    fn ReceiveReturnsFromParent(
        &mut self,
        resources: Vec<RasterReturnedResource>,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
    );
    fn ReleaseAllExportedResources(
        &mut self,
        pool: Option<&mut crate::cc::resources::resource_pool::ResourcePool>,
        lose: bool,
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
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
        client: &mut crate::cc::trees::layer_tree_host_impl::UIResourceReleaseClient<'_>,
    ) {
        self.0.RemoveImportedResource(id, client)
    }
}
/// The metrics FrameSorter remains a real instance. Canonical host calls
/// Reset in its source position rather than maintaining duplicate state.
pub struct FrameSorter(pub Box<super::metrics::CpuFrameSorter>);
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

// Source: cc/resources/ui_resource_request.h:17-56, a shared cc value;
pub use layerize_commit::ui_resource::UIResourceRequest;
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
/// frame-metadata reads are its inherent methods.
pub use layerize_commit::view_transition_request::{
    ViewTransitionCaptureCallback, ViewTransitionRequest,
};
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

/// viz::ChildLocalSurfaceIdAllocator
/// (components/viz/common/surfaces/child_local_surface_id_allocator.cc:14-45).
pub struct ChildLocalSurfaceIdAllocator {
    current: super::types::LocalSurfaceId,
}
impl ChildLocalSurfaceIdAllocator {
    pub fn new() -> Self {
        Self {
            current: super::types::LocalSurfaceId {
                parent_sequence_number: 0,
                child_sequence_number: 1,
                embed_token: [0, 0],
            },
        }
    }
    pub fn CurrentLocalSurfaceId(&self) -> &super::types::LocalSurfaceId {
        &self.current
    }
    pub fn GetCurrentLocalSurfaceId(&self) -> super::types::LocalSurfaceId {
        self.current
    }
    // Source: child_local_surface_id_allocator.cc:33-45.
    pub fn UpdateFromParent(&mut self, id: &super::types::LocalSurfaceId) {
        if self.current.parent_sequence_number >= id.parent_sequence_number
            && self.current.embed_token == id.embed_token
        {
            return;
        }
        if self.current.embed_token != id.embed_token {
            self.current.child_sequence_number = id.child_sequence_number;
        }
        self.current.parent_sequence_number = id.parent_sequence_number;
        self.current.embed_token = id.embed_token;
    }
    // Source: child_local_surface_id_allocator.cc:47-55; the embed token is a
    // fresh base::UnguessableToken.
    pub fn GenerateId(&mut self) {
        let token = layerize_commit::values::CreateUnguessableToken().0;
        assert_ne!(token, [0, 0], "surface token source returned invalid token");
        self.current.child_sequence_number = self
            .current
            .child_sequence_number
            .checked_add(1)
            .expect("child LocalSurfaceId sequence overflow");
        self.current.embed_token = token;
    }
}
pub struct AverageLagTrackingManager(pub Box<super::metrics::CpuAverageLagTrackingManager>);
impl AverageLagTrackingManager {
    pub fn CollectScrollEventsFromFrame(
        &mut self,
        token: u32,
        events: &super::input::EventMetricsSet,
    ) {
        self.0.CollectScrollEventsFromFrame(token, events)
    }
}
pub struct EventsMetricsManager(pub Box<super::metrics::CpuEventsMetricsManager>);

/// Native SkColorType enum value returned by the external format conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkColorType(pub u32);
/// The dark-mode filter (cc/tiles/image_decode_cache.h DarkModeFilter). None
/// is injected into this compositor, so the type has no value.
pub enum DarkModeFilter {}
impl DarkModeFilter {
    pub fn ApplyToColor(
        &self,
        _color: crate::cc::trees::layer_tree_impl::services::Color4f,
    ) -> crate::cc::trees::layer_tree_impl::services::Color4f {
        match *self {}
    }
}
// Kept: engine service injected by the compositor facade (the image decode
// caches over the injected raster decode service).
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
        filter: Option<&DarkModeFilter>,
    ) -> Box<ImageDecodeCache>;
    fn CreateSoftwareImageDecodeCache(
        &self,
        color: SkColorType,
        budget: usize,
    ) -> Box<ImageDecodeCache>;
}
pub struct ImageDecodeFactory(pub Box<dyn ImageDecodeFactoryBackend>);
impl ImageDecodeFactory {
    pub fn ToClosestSkColorType(
        &self,
        format: compositor_resource::resource_types::SharedImageFormat,
    ) -> SkColorType {
        self.0.ToClosestSkColorType(format)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:426-440. The worker
    // provider is nullable and remains unused in the software cache branch.
    pub fn CreateGpuImageDecodeCache(
        &self,
        provider: Option<RasterContextProvider>,
        color: SkColorType,
        budget: usize,
        max_texture_size: i32,
        filter: Option<&DarkModeFilter>,
    ) -> Box<ImageDecodeCache> {
        self.0
            .CreateGpuImageDecodeCache(provider, color, budget, max_texture_size, filter)
    }
    pub fn CreateSoftwareImageDecodeCache(
        &self,
        color: SkColorType,
        budget: usize,
    ) -> Box<ImageDecodeCache> {
        self.0.CreateSoftwareImageDecodeCache(color, budget)
    }
}
/// The scoped viz::RasterContextProvider lock
/// (cc/trees/layer_tree_host_impl.cc:3537-3579 reads it). It exists only
/// for a RasterContextProvider, which this compositor never has.
pub enum RasterContextLock {}
impl RasterContextLock {
    pub fn max_texture_size(&self) -> i32 {
        match *self {}
    }
    pub fn BestSupportedTextureFormat(&self) -> compositor_resource::resource_types::SharedImageFormat {
        match *self {}
    }
    pub fn supports_scanout_shared_images(&self) -> bool {
        match *self {}
    }
    pub fn FeatureStatus(
        &self,
        _feature: crate::cc::trees::layer_tree_host_impl::services::HostGpuFeatureType,
    ) -> crate::cc::trees::layer_tree_host_impl::services::HostGpuFeatureStatus {
        match *self {}
    }
    pub fn msaa_is_slow(&self) -> bool {
        match *self {}
    }
    pub fn avoid_stencil_buffers(&self) -> bool {
        match *self {}
    }
    pub fn BestSupportedRenderbufferFormat(&self) -> compositor_resource::resource_types::SharedImageFormat {
        match *self {}
    }
}
type ObservedMetadata = std::sync::Arc<crate::cc::trees::render_frame_metadata::RenderFrameMetadata>;

/// cc/trees/render_frame_metadata_observer.h and Blink
/// platform/widget/compositing/render_frame_metadata_observer_impl.cc:49-103,179-211.
/// The software transport runs observer and sink on the same impl sequence.
/// Tag the latest immutable value with the exact submission token. This also
/// keeps a dropped frame from swallowing a selection change or clear.
#[derive(Default, Clone)]
pub struct RenderFrameMetadataObserver {
    current: std::sync::Arc<std::sync::Mutex<Option<(u32, ObservedMetadata)>>>,
}
impl RenderFrameMetadataObserver {
    pub fn BindToCurrentSequence(&mut self) {
        self.current.lock().unwrap().take();
    }
    pub fn DidEndScroll(&mut self) {
        // This embedder does not subscribe to a separate scroll-end IPC.
    }
    pub fn ReportScrollJankStats(&mut self, total: u32, janky: u32) {
        browser_tracing::instant("frame", "RenderFrameMetadata.ScrollJank",
            &[("total", total as f64), ("janky", janky as f64)]);
    }
    pub fn ObserveRenderFrameSubmission(
        &mut self,
        metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata,
        frame: &mut super::metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        force: bool,
    ) {
        let mut last = self.current.lock().unwrap();
        if let Some((token, previous)) = last.as_mut() {
            if !force && previous.as_ref() == metadata {
                *token = frame.frame_token;
                return;
            }
        }
        frame.send_frame_token_to_embedder = true;
        *last = Some((frame.frame_token, std::sync::Arc::new(metadata.clone())));
    }
    pub fn for_frame(&self, token: u32) -> Option<ObservedMetadata> {
        let guard = self.current.lock().unwrap();
        let (observed, metadata) = guard.as_ref()?;
        (*observed == token).then(|| metadata.clone())
    }
}
/// External scoped GPU visibility owner. Its native destructor restores the
/// visibility state; the compositor neither caches that state nor emulates it.
/// The scoped GPU context visibility (viz::ContextProvider::ScopedVisibility).
/// It exists only for a GPU context, which this compositor never has.
pub enum ContextVisibility {}
/// cc::MutatorEvents (cc/trees/mutator_host.h), shared with the main half.
pub use layerize_commit::mutator_host::MutatorEvents;
/// cc::LayerTreeMutator (cc/trees/layer_tree_mutator.h) is a shared cc owner:
/// the main thread creates it and ProxyMain::SetMutator moves it to the impl
/// AnimationHost.
pub use compositor_values::layer_tree_mutator::{LayerTreeMutator, LayerTreeMutatorBackend};
/// HostImpl itself only owns/transfers the painter. Dispatch is performed by
/// the external PaintWorklet subsystem, on this same native allocation.
/// cc::PaintWorkletLayerPainter (cc/trees/layer_tree_host_impl.h). No painter
/// is injected into this compositor, so the type has no value.
pub enum PaintWorkletLayerPainter {}
impl PaintWorkletLayerPainter {
    pub fn DispatchWorklets(
        &mut self,
        _jobs: crate::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap,
        _owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
    ) -> Option<crate::cc::trees::client_layer_tree_host_impl::services::PaintWorkletJobMap> {
        match *self {}
    }
    pub fn HasOngoingDispatch(&self) -> bool {
        match *self {}
    }
}
/// viz::LayerContext (cc/trees/layer_context.h), the TreesInViz transport.
/// The CPU compositor configures none, so the type has no value.
pub enum LayerContext {}
impl LayerContext {
    pub fn SetUnboundedFrameSinkId(
        &mut self,
        _sink: &super::types::FrameSinkId,
        _local: &super::types::LocalSurfaceId,
    ) {
        match *self {}
    }
    pub fn DismissUnboundedFrameSink(&mut self) {
        match *self {}
    }
    pub fn SetUnboundedLocalSurfaceId(&mut self, _local: &super::types::LocalSurfaceId) {
        match *self {}
    }
    pub fn SetVisible(&mut self, _visible: bool) {
        match *self {}
    }
    pub fn Flush(&mut self) {
        match *self {}
    }
    pub fn SetTargetLocalSurfaceId(&mut self, _local: &super::types::LocalSurfaceId) {
        match *self {}
    }
}
/// The native raster provider is owned here, while all acquisition/selection
/// decisions remain in canonical TileManager. Its private capability is only
/// lent by actual embedding services during the current call.
pub struct RasterBufferProvider(
    pub Box<dyn compositor_tile::tile_manager_services::RasterBufferProvider>,
);
use crate::cc::tiles::tile_manager::TileManagerRasterQueryQueue;
// cc::RasterQueryQueue, held by LayerTreeHostImpl and shared with the
// DidFinishRunningAllTilesTask that checks it on the worker.
pub struct RasterQueryQueue(pub std::sync::Arc<TileManagerRasterQueryQueue>);
