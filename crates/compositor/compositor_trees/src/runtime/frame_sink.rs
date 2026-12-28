//! Injected native frame transport. The wrapper is the actual external sink
//! allocation; it contains no Host/Page reference and creates no window or Viz.
use crate::cc::trees::layer_tree_frame_sink::LayerTreeFrameSink as FrameSinkTransport;

/// Native Bind registers only the source client identity. Future callbacks are
/// delivered by the Page with a fresh live owner context; this object never
/// stores a callable child-to-owner pointer.
pub struct FrameSink {
    backend: Box<dyn FrameSinkTransport>,
}
impl FrameSink {
    pub fn new(backend: Box<dyn FrameSinkTransport>) -> Self {
        Self { backend }
    }
}
impl FrameSinkTransport for FrameSink {
    fn BindToClient(&mut self, client: crate::runtime::host_types::UnboundedClientIdentity) -> bool {
        self.backend.BindToClient(client)
    }
    fn SetLocalSurfaceId(&mut self, id: &compositor_values::surface_id::LocalSurfaceId) {
        self.backend.SetLocalSurfaceId(id)
    }
    fn DetachFromClient(&mut self) {
        self.backend.DetachFromClient()
    }
    fn SubmitCompositorFrame(&mut self, frame: crate::runtime::host_types::CpuFrame, hit_test_data_changed: bool) {
        self.backend
            .SubmitCompositorFrame(frame, hit_test_data_changed)
    }
}

/// Independent transport for complete, move-only native frames. The queue owns
/// only submitted output, including its actual resource leases; it never owns
/// a compositor, tree, scheduler or a callback into any producer.
pub struct FrameOutput<F>(std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<F>>>);
impl<F> Clone for FrameOutput<F> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<F> Default for FrameOutput<F> {
    fn default() -> Self {
        Self(Default::default())
    }
}
impl<F> FrameOutput<F> {
    pub fn Submit(&self, frame: F) {
        self.0
            .lock()
            .expect("native frame transport")
            .push_back(frame);
    }
    pub fn Take(&self) -> Option<F> {
        self.0.lock().expect("native frame transport").pop_front()
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.lock().expect("native frame transport").is_empty()
    }
}

/// CPU frame transport endpoint. Binding retains only the native identity, and
/// Submit transfers the original frame allocation into the output transport.
/// There is no alternate frame representation or separate pixel bundle.
pub struct OutputFrameSink {
    observer: super::host_owners::RenderFrameMetadataObserver,
    client: Option<super::host_types::UnboundedClientIdentity>,
    local_surface_id: super::types::LocalSurfaceId,
    output: FrameOutput<crate::CompositorFrameSubmission>,
}
impl OutputFrameSink {
    pub fn new(output: FrameOutput<crate::CompositorFrameSubmission>, observer: super::host_owners::RenderFrameMetadataObserver) -> Self {
        Self {
            observer,
            client: None,
            local_surface_id: Default::default(),
            output,
        }
    }
}
impl FrameSinkTransport for OutputFrameSink {
    fn BindToClient(&mut self, client: super::host_types::UnboundedClientIdentity) -> bool {
        assert!(self.client.is_none(), "native frame sink already bound");
        assert_ne!(client.0, 0, "native client identity is non-null");
        self.client = Some(client);
        true
    }
    fn SetLocalSurfaceId(&mut self, id: &super::types::LocalSurfaceId) {
        self.local_surface_id = *id;
    }
    fn DetachFromClient(&mut self) {
        self.client = None;
    }
    fn SubmitCompositorFrame(
        &mut self,
        frame: crate::CompositorFrame,
        _hit_test_data_changed: bool,
    ) {
        assert!(
            self.client.is_some(),
            "native frame submission requires a bound client"
        );
        let mut trace = crate::performance::Span(
            crate::performance::CompositorPackage::Frame,
            "Compositor.Frame.Submit",
        );
        trace.set("render_passes", frame.render_pass_list.len() as f64);
        trace.set(
            "quads",
            frame
                .render_pass_list
                .iter()
                .map(|pass| pass.quad_list.len())
                .sum::<usize>() as f64,
        );
        trace.set(
            "shared_quad_states",
            frame
                .render_pass_list
                .iter()
                .map(|pass| pass.shared_quad_state_list.len())
                .sum::<usize>() as f64,
        );
        trace.set("resources", frame.resource_list.len() as f64);
        if browser_tracing::enabled() {
            let mut property_signature = 0.0;
            let mut opacity_sum = 0.0;
            for (index, state) in frame
                .render_pass_list
                .iter()
                .flat_map(|pass| pass.shared_quad_state_list.iter())
                .enumerate()
            {
                let transform = state.quad_to_target_transform.as_source();
                let weight = index as f64 + 1.0;
                property_signature += weight
                    * (transform.rc(0, 0)
                        + transform.rc(0, 1) * 3.0
                        + transform.rc(0, 3) * 5.0
                        + transform.rc(1, 0) * 7.0
                        + transform.rc(1, 1) * 11.0
                        + transform.rc(1, 3) * 13.0
                        + state.opacity as f64 * 17.0);
                opacity_sum += state.opacity as f64;
            }
            trace.set("property_signature", property_signature);
            trace.set("opacity_sum", opacity_sum);
        }
        self.output.Submit(crate::CompositorFrameSubmission {
            render_metadata: self.observer.for_frame(frame.metadata.frame_token),
            local_surface_id: self.local_surface_id,
            frame,
        });
    }
}
