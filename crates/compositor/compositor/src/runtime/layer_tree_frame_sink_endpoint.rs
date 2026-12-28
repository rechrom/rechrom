//! Page-local native frame-sink endpoint for the CPU compositor.
//!
//! Chromium correspondence:
//! - cc/trees/layer_tree_frame_sink.cc:24-50
//! - cc/mojo_embedder/async_layer_tree_frame_sink.cc:128-134,162
//! - components/viz/client/client_resource_provider.cc:275-407
//!
//! A submitted frame is moved once into `FrameOutput`. The Host's
//! ClientResourceProvider is created by CoreServices over the one
//! `RasterClientResources` table; the endpoint keeps no second handle to it.

use super::{
    frame_sink::{FrameOutput, FrameSink, OutputFrameSink},
    host_types::UnboundedClientIdentity,
    types::LocalSurfaceId,
};
use compositor_trees::cc::trees::layer_tree_host_impl::HostImplLiveFrameSinkClient;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostFrameSinkOperations;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplWeak;
use compositor_trees::cc::trees::layer_tree_frame_sink::LayerTreeFrameSink as FrameSinkTransport;
use crate::CompositorFrame;
use crate::CompositorFrameSubmission;
use std::sync::Arc;
use std::sync::Mutex;

pub(crate) struct FrameSinkEndpoint {
    pub(crate) observer: super::host_owners::RenderFrameMetadataObserver,
    id: HostImplFrameSinkId,
    sink: FrameSink,
    output: FrameOutput<CompositorFrameSubmission>,
    source_frame_number: i32,
}

impl FrameSinkEndpoint {
    pub(crate) fn new(id: HostImplFrameSinkId) -> Self {
        assert_ne!(id.0, 0, "native frame-sink identity is non-null");
        let output = FrameOutput::default();
        let observer = super::host_owners::RenderFrameMetadataObserver::default();
        let sink = FrameSink::new(Box::new(OutputFrameSink::new(output.clone(), observer.clone())));
        Self {
            observer,
            id,
            sink,
            output,
            source_frame_number: 0,
        }
    }

    pub(crate) fn id(&self) -> HostImplFrameSinkId {
        self.id
    }

    pub(crate) fn LayerTreeFrameSink(&self) -> &FrameSink {
        &self.sink
    }

    pub(crate) fn SetSourceFrameNumber(&mut self, number: i32) {
        self.source_frame_number = number;
    }

    pub(crate) fn source_frame_number(&self) -> i32 {
        self.source_frame_number
    }

    pub(crate) fn SetCurrentLocalSurfaceId(&mut self, id: &LocalSurfaceId) {
        self.sink.SetLocalSurfaceId(id);
    }

    pub(crate) fn SubmitCompositorFrame(
        &mut self,
        frame: CompositorFrame,
        hit_test_data_changed: bool,
    ) {
        self.sink
            .SubmitCompositorFrame(frame, hit_test_data_changed);
    }

    pub(crate) fn TakeFrame(&self) -> Option<CompositorFrameSubmission> {
        self.output.Take()
    }
}

impl HostFrameSinkOperations for FrameSinkEndpoint {
    fn BindToClient(
        &mut self,
        target: HostImplWeak,
        _client: &mut HostImplLiveFrameSinkClient<'_>,
    ) -> bool {
        if !target.IsValid() {
            return false;
        }
        if !self
            .sink
            .BindToClient(UnboundedClientIdentity(target.owner.0))
        {
            return false;
        }
        // AsyncLayerTreeFrameSink::BindToClient hands the client its external
        // or synthetic BeginFrameSource (async_layer_tree_frame_sink.cc). The
        // embedding drives BeginFrames into the Engine directly
        // (CompositorEngine::BeginFrame, the ExternalBeginFrameSource role), so
        // this sink owns no source and makes no SetBeginFrameSource call.
        true
    }

    fn DetachFromClient(&mut self, _client: &mut HostImplLiveFrameSinkClient<'_>) {
        self.sink.DetachFromClient();
    }
}

/// Borrowable operation facet for `HostFrameSinkAccess`. Metadata submission
/// and bind/detach lock the same endpoint allocation; no second sink exists.
pub(crate) struct FrameSinkOperationsHandle(pub(crate) Arc<Mutex<FrameSinkEndpoint>>);
impl FrameSinkOperationsHandle {
    pub(crate) fn new(endpoint: Arc<Mutex<FrameSinkEndpoint>>) -> Self {
        Self(endpoint)
    }
}
impl HostFrameSinkOperations for FrameSinkOperationsHandle {
    fn BindToClient(
        &mut self,
        target: HostImplWeak,
        client: &mut HostImplLiveFrameSinkClient<'_>,
    ) -> bool {
        self.0
            .lock()
            .expect("native frame-sink endpoint")
            .BindToClient(target, client)
    }

    fn DetachFromClient(&mut self, client: &mut HostImplLiveFrameSinkClient<'_>) {
        self.0
            .lock()
            .expect("native frame-sink endpoint")
            .DetachFromClient(client)
    }
}
