//! UI-resource external raster primitives. No UI resource selection, sizing,
//! lifetime or source host policy is implemented here; those remain in HostImpl.
use super::{
    engine_factory::FactoryCapabilities,
    host_resources::SharedMapping,
    resources::{
        RasterResourceSource, RasterSyncToken, RasterSynchronizationType,
        RasterTransferableResource,
    },
};
use super::{
    host_resources::{SourceBitmap, UIImageInfo, UISurface},
    resources::{RasterColorSpace, RasterSharedImage},
};
use compositor_resource::resource_types::SharedImageFormat;
use compositor_trees::cc::trees::layer_tree_host_impl::services::*;
use compositor_trees::cc::trees::layer_tree_impl::services::ResourceId;
use layerize_commit::geometry::Size;
use raster_contracts::{RasterOutput, RasterRequest};
use std::sync::Arc;
pub(crate) struct UiResourceServices {
    capabilities: Arc<FactoryCapabilities>,
}
impl UiResourceServices {
    pub(crate) fn new(capabilities: Arc<FactoryCapabilities>) -> Self {
        Self { capabilities }
    }
    fn CheckSink(&self, sink: HostImplFrameSinkId) {
        assert_eq!(
            self.capabilities
                .frame_sink
                .lock()
                .expect("raster frame sink")
                .id(),
            sink
        )
    }
}
impl HostUIResourceServices for UiResourceServices {
    fn TraceUIResourceEvent(&mut self, name: &'static str) {
        self.capabilities.events.Emit("cc", name.into())
    }
    // This endpoint is specifically the software FrameSink; its context-provider and
    // GPU context-provider/scanout capabilities are absent in this implementation.
    fn UIResourceContextProviderExists(&self, sink: HostImplFrameSinkId) -> bool {
        self.CheckSink(sink);
        false
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5680-5690. This requires the matching SharedImageInterface too. The
    // injected raster capability is that actual allocator, even without GPU.
    fn UIResourceSharedImageInterfaceExists(&self, sink: HostImplFrameSinkId) -> bool {
        self.CheckSink(sink);
        true
    }
    fn UIResourceSupportsScanoutSharedImages(&self, sink: HostImplFrameSinkId) -> bool {
        self.CheckSink(sink);
        false
    }
    fn CanCreateNativeBufferForFormat(&self, _format: SharedImageFormat) -> bool {
        false
    }
    // Source dependency: ui/gfx/geometry/size.cc:83-86; size_conversions.cc:15-17.
    fn ScaleToCeiledSize(&self, size: Size, scale: f32) -> Size {
        {
            if scale == 1.0 {
                return size;
            }
            Size::new(
                ((size.width() as f32) * scale).ceil() as i32,
                ((size.height() as f32) * scale).ceil() as i32,
            )
        }
    }
    fn SRGBColorSpace(&self) -> RasterColorSpace {
        RasterColorSpace::CreateSRGB()
    }
    fn CreateUIResourceSharedImageForSoftwareCompositor(
        &mut self,
        sink: HostImplFrameSinkId,
        format: SharedImageFormat,
        size: Size,
        color: &RasterColorSpace,
        usage: HostUISharedImageUsage,
        label: &'static str,
    ) -> Option<RasterSharedImage> {
        self.CheckSink(sink);
        self.capabilities
            .raster_engine
            .Raster(RasterRequest::UiSharedImage {
                format,
                size,
                color,
                usage,
                label,
                pixels: None,
            })
            .and_then(RasterOutput::IntoSharedImage)
            .ok()
    }
    fn MapUIResourceSharedImage(&mut self, image: &RasterSharedImage) -> SharedMapping {
        SharedMapping::FromRasterWriteMapping(
            image
                .MapRasterWrite()
                .expect("UI shared-image map must succeed"),
        )
    }
    fn CreateUIResourceSharedImage(
        &mut self,
        sink: HostImplFrameSinkId,
        format: SharedImageFormat,
        size: Size,
        color: &RasterColorSpace,
        usage: HostUISharedImageUsage,
        label: &'static str,
        pixels: &[u8],
    ) -> Option<RasterSharedImage> {
        self.CheckSink(sink);
        self.capabilities
            .raster_engine
            .Raster(RasterRequest::UiSharedImage {
                format,
                size,
                color,
                usage,
                label,
                pixels: Some(pixels),
            })
            .and_then(RasterOutput::IntoSharedImage)
            .ok()
    }
    fn MakeN32Premul(&self, size: Size) -> UIImageInfo {
        match self
            .capabilities
            .raster_engine
            .Raster(RasterRequest::UiInfo(size))
        {
            Ok(RasterOutput::UiInfo(info)) => info,
            _ => panic!("cc requires a valid UI image descriptor"),
        }
    }
    fn NewUIResourceSourceBitmap<'a>(&mut self) -> SourceBitmap<'a> {
        match self
            .capabilities
            .raster_engine
            .Raster(RasterRequest::UiBitmap)
        {
            Ok(RasterOutput::UiBitmap(bitmap)) => bitmap,
            _ => panic!("cc requires a UI source bitmap"),
        }
    }
    fn WrapUIResourcePixels<'a>(
        &mut self,
        info: UIImageInfo,
        pixels: &'a mut [u8],
        row_bytes: usize,
    ) -> Option<UISurface<'a>> {
        self.capabilities
            .raster_engine
            .Raster(RasterRequest::UiSurface {
                info,
                pixels: Some((pixels, row_bytes)),
            })
            .ok()?
            .IntoSurface()
            .ok()?
    }
    fn RasterUIResourceSurface<'a>(&mut self, info: UIImageInfo) -> Option<UISurface<'a>> {
        self.capabilities
            .raster_engine
            .Raster(RasterRequest::UiSurface { info, pixels: None })
            .ok()?
            .IntoSurface()
            .ok()?
    }
    // Source: components/viz/common/resources/transferable_resource.cc:28-41.
    fn MakeUITransferableResource(
        &mut self,
        image: RasterSharedImage,
        sync_token: RasterSyncToken,
    ) -> RasterTransferableResource {
        RasterTransferableResource {
            id: ResourceId::default(),
            shared_image: image,
            source: RasterResourceSource::Ui,
            sync_token,
            synchronization_type: RasterSynchronizationType::SyncToken,
        }
    }
    // ProxyImpl::OnCanDrawStateChanged (proxy_impl.cc) passes the value to
    // Scheduler::SetCanDraw. The mailbox delivers later, so the consumer
    // re-reads CanDraw from the resident Host instead of carrying this value.
    fn OnCanDrawStateChanged(&mut self, delegate: HostImplDelegateId, _can_draw: bool) {
        self.capabilities
            .resource_effects
            .Push(super::resource_events::ResourceEffect::CanDrawStateChanged { delegate })
    }
    fn NotifyLatencyInfoSwapPromiseMonitor(
        &mut self,
        monitor: HostImplLatencyMonitorId,
    ) -> Option<Box<super::host_owners::SwapPromise>> {
        self.capabilities.latency_monitors.Notify(monitor)
    }
    // Source: cc/trees/task_runner_provider.cc:14-19. A single-threaded
    // renderer has no independent impl runner; do not fabricate Some(main).
    fn OptionalImplThreadTaskRunner(
        &self,
        provider: HostImplTaskRunnerProviderId,
    ) -> Option<HostImplTaskRunnerId> {
        use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplTaskRunnerServices;
        self.capabilities
            .runners
            .HasImplThread(provider)
            .then(|| self.capabilities.runners.ImplThreadTaskRunner(provider))
    }
    fn RunsTasksInCurrentSequence(&self, runner: HostImplTaskRunnerId) -> bool {
        self.capabilities
            .runners
            .Resolve(runner)
            .expect("known native runner")
            .RunsTasksInCurrentSequence()
    }
}
