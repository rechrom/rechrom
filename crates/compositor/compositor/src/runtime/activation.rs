//! External activation capabilities for the canonical Host. Tree switching,
//! raster-capability selection and cache lifetime remain in the translated stem.
use super::{engine_factory::FactoryCapabilities, host_owners::*, resource_events::ResourceEffect};
use compositor_trees::cc::trees::layer_tree_host_impl::services::*;
use compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeId;
use crate::cc::trees::layer_tree_impl::LayerTreeImpl;
use super::paint::{CpuPaintValueServices, EngineRasterFailure};
use crate::frame::{IImageDecodeCacheEngine, ImageDecodeCacheInit};
use super::raster_resources::{
    IRasterBufferProviderEngine, ISharedImageEngine, RasterBufferMode, RasterBufferProviderInit,
    SharedImageInit,
};
use compositor_resource::resource_pool_boundary::PoolSharedImageInterface;
use std::{cell::OnceCell, rc::Rc, sync::Arc};

pub(crate) struct ActivationServices {
    capabilities: Arc<FactoryCapabilities>,
    image_decode: Rc<dyn IImageDecodeCacheEngine>,
    shared_images: Rc<dyn ISharedImageEngine>,
    buffers: Rc<dyn IRasterBufferProviderEngine>,
    raster: Arc<dyn crate::CompositorRasterProvider>,
    discardable_memory: Option<discardable_memory::DiscardableMemoryAllocator>,
    images: OnceCell<Arc<dyn PoolSharedImageInterface>>,
    failure: Arc<EngineRasterFailure>,
    values: Arc<dyn CpuPaintValueServices>,
}
impl ActivationServices {
    pub(crate) fn new(
        capabilities: Arc<FactoryCapabilities>,
        image_decode: Rc<dyn IImageDecodeCacheEngine>,
        shared_images: Rc<dyn ISharedImageEngine>,
        buffers: Rc<dyn IRasterBufferProviderEngine>,
        raster: Arc<dyn crate::CompositorRasterProvider>,
        discardable_memory: Option<discardable_memory::DiscardableMemoryAllocator>,
        failure: Arc<EngineRasterFailure>,
        values: Arc<dyn CpuPaintValueServices>,
    ) -> Self {
        Self {
            capabilities,
            image_decode,
            shared_images,
            buffers,
            raster,
            discardable_memory,
            images: OnceCell::new(),
            failure,
            values,
        }
    }
    // A replacement sink can overlap the previous sink's exported images.
    // They must keep a single allocation namespace for this host.
    fn SharedImages(&self) -> &Arc<dyn PoolSharedImageInterface> {
        self.images.get_or_init(|| {
            self.shared_images.CreateSharedImages(SharedImageInit {
                raster: &self.raster,
                failure: &self.failure,
            })
        })
    }

    fn Trace(&self, event: &str) {
        if self.capabilities.frame_trace_categories.contains("cc") {
            self.capabilities.events.Emit("cc", event.into());
        }
    }
}
impl HostImplFServices for ActivationServices {
    // Source: cc/trees/proxy_impl.cc:495-501. The original main-thread signal
    // and scheduler mutation are consumed after this source-call borrow ends.
    fn DelegateDidLoseLayerTreeFrameSink(&mut self, delegate: HostImplDelegateId) {
        self.capabilities
            .resource_effects
            .Push(ResourceEffect::DidLoseLayerTreeFrameSink { delegate });
    }
    fn LagTrackingClear(&mut self, lag: &mut AverageLagTrackingManager) {
        lag.0.Clear();
    }
    fn FrameSorterReset(&mut self, sorter: &mut FrameSorter, reset_fcp: bool) {
        sorter.Reset(reset_fcp);
    }
    fn TraceActivateSyncTree(
        &self,
        trace: &mut dyn FnMut() -> compositor_tree::commit_types::BeginMainFrameTraceId,
    ) {
        if self.capabilities.frame_trace_categories.contains("cc") {
            let id = trace();
            self.capabilities
                .events
                .Emit("cc", format!("ActivateSyncTree {id:?}"));
        }
    }
    fn TracePendingTreeActivated(&self, tree: LayerTreeId, local: &super::types::LocalSurfaceId) {
        if self.capabilities.frame_trace_categories.contains("cc") {
            self.capabilities
                .events
                .Emit("cc", format!("PendingTreeActivated {tree:?} {local:?}"));
        }
    }
    fn TraceTreeSynchronization(&self, name: &str, count: Option<usize>) {
        if self.capabilities.frame_trace_categories.contains("cc") {
            self.capabilities
                .events
                .Emit("cc", format!("{name} {count:?}"));
        }
    }
    fn PromoteScrollTimelinesPendingToActive(&mut self, mutator: &mut super::input::MutatorHost) {
        assert!(mutator.SameInstance(&self.capabilities.animations));
        self.capabilities
            .animations
            .PromoteScrollTimelinesPendingToActive();
    }
    fn InvalidPreviousSurfaceScreenshot(&self) {
        self.capabilities.events.Emit(
            "cc",
            "Invalid previous surface screenshot destination".into(),
        );
    }
    // Source: cc/trees/proxy_impl.cc:660-668. The activation-completion pointer
    // only exists in blocking threaded commits; this single-sequence assembly
    // has no such event. The source trace is still emitted when requested.
    fn DelegateDidActivateSyncTree(&mut self, _delegate: HostImplDelegateId) {
        self.Trace("ProxyImpl::DidActivateSyncTreeOnImplThread");
    }
    fn RunTreeActivationCallback(
        &mut self,
        callback: &compositor_values::task_runner::RepeatingClosure,
    ) {
        callback();
    }
    fn VerboseLogActivatedTree(&self, tree: &LayerTreeImpl) {
        if self
            .capabilities
            .diagnostics
            .maximum_vlog_level
            .is_some_and(|v| v >= 3)
        {
            self.capabilities
                .events
                .Emit("cc", format!("Activated tree {:?}", tree.id));
        }
    }
    fn ReportingSetVisible(
        &mut self,
        reporting: &mut super::host_metrics::ReportingController,
        visible: bool,
    ) {
        reporting.0.ReportingSetVisible(visible);
    }
    fn LayerContextSetVisible(&mut self, context: &mut LayerContext, visible: bool) {
        context.SetVisible(visible);
    }
    fn ResourceProviderSetVisible(
        &mut self,
        provider: &mut ClientResourceProvider,
        visible: bool,
    ) {
        provider.0.SetVisible(visible);
    }
    fn CreateImageDecodeCache(
        &self,
        caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
        worker: Option<HostImplContextProviderId>,
        budget_bytes: usize,
        filter: Option<HostImplDarkModeFilterId>,
    ) -> compositor_tile::image_decode_cache::ImageDecodeCache {
        // The CPU frame sink supplies neither a GPU context nor a dark-mode filter.
        assert!(worker.is_none(), "CPU activation has no GPU worker context");
        assert!(filter.is_none(), "no dark-mode filter injected into this native assembly");
        self.image_decode.CreateCache(ImageDecodeCacheInit {
            caps,
            scaler: self.raster.ImageScaler(),
            discardable_memory: self.discardable_memory.clone(),
            budget_bytes,
            failure: Arc::clone(&self.failure),
            values: Arc::clone(&self.values),
        })
    }
    fn CreateRasterQueryQueue(
        &mut self,
        _worker: HostImplContextProviderId,
    ) -> Box<RasterQueryQueue> {
        // cc: std::make_unique<RasterQueryQueue>(worker_context_provider).
        // The worker context stays with the GPU embedding that supplies it.
        Box::new(RasterQueryQueue(Arc::new(
            crate::cc::tiles::tile_manager::TileManagerRasterQueryQueue::new(),
        )))
    }
    fn CreateSynchronousTaskGraphRunner(
        &mut self,
    ) -> Box<std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>> {
        Box::new(Arc::new(
            crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner::new(),
        ))
    }
    fn FrameSinkSharedImageInterface(
        &self,
        sink: HostImplFrameSinkId,
    ) -> HostSharedImageInterfaceId {
        assert_eq!(
            sink,
            self.capabilities
                .frame_sink
                .lock()
                .expect("frame sink")
                .id()
        );
        HostSharedImageInterfaceId(sink.0)
    }
    fn ContextProviderSharedImageInterface(
        &self,
        _provider: HostImplContextProviderId,
    ) -> HostSharedImageInterfaceId {
        panic!("CPU source branch has no context provider")
    }
    fn RasterSharedImages(&self) -> &dyn PoolSharedImageInterface {
        self.SharedImages().as_ref()
    }
    fn CreateRasterBufferProvider(
        &self,
        interface: HostSharedImageInterfaceId,
        mode: RasterBufferMode<'_>,
    ) -> Box<dyn compositor_tile::tile_manager_services::RasterBufferProvider> {
        self.buffers.CreateProvider(RasterBufferProviderInit {
            mode,
            interface,
            images: self.SharedImages(),
            raster: &self.raster,
            failure: &self.failure,
        })
    }
    fn MissingWorkerContextForcingZeroCopy(&self) {
        self.capabilities.events.Emit(
            "cc",
            "Missing worker context; forcing zero-copy raster".into(),
        );
    }
}
