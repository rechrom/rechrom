//! LayerTreeHostImpl::GenerateCompositorFrame (cc/trees/layer_tree_host_impl.cc:2396-3491).
use super::{FrameContext, FrameSubmissionContext, SubmitInfo};
use viz_common::{CompositorFrame, CompositorFrameMetadata};

/// The host lends a prepared frame for one draw and forwards the returned
/// submit info to the scheduler. Acknowledgements and resource return stay on the host.
// Kept: cc::LayerTreeHostImpl::DrawLayers and GenerateCompositorFrame.
pub trait IFrameEngine {
    /// Submit even when undamaged so swap promises and change tracking are settled.
    fn DrawLayers(&self, context: FrameSubmissionContext<'_, '_>) -> Option<SubmitInfo> {
        context.Submit()
    }

    /// Called only for damage. Finish moves the prepared passes into the frame.
    fn GenerateCompositorFrame(&self, context: FrameContext<'_, '_>) -> CompositorFrame;
}

pub struct FrameEngine;

impl IFrameEngine for FrameEngine {
    fn GenerateCompositorFrame(&self, mut context: FrameContext<'_, '_>) -> CompositorFrame {
        let mut trace = browser_tracing::span("compositor.frame", "Compositor.Frame.Generate");
        context.UpdateDiagnostics();
        let mut metadata = context.BuildMetadata();
        let forced = context.ApplyContentAndDeadline(&mut metadata);
        let observed = context.FinalizeMetadata(&mut metadata);
        let latency = context.AnnotateLatency(&mut metadata);
        let unbounded = context.SubmitUnboundedFrameIfNeeded();
        let frame = context.Finish(metadata);
        trace.set("forced_view_transition_deadline", forced as u8 as f64);
        trace.set("render_frame_metadata", observed as u8 as f64);
        trace.set("annotated_latency", latency as u8 as f64);
        trace.set("unbounded_frame", unbounded as u8 as f64);
        frame
    }
}

impl FrameContext<'_, '_> {
    pub fn UpdateDiagnostics(&mut self) {
        if !self.trees_in_viz_process() {
            self.record_memory_history();
        }
        if self.debug_rects_enabled() {
            self.save_debug_rects();
        }
        self.trace_scroll_delta_and_reset();
        if self.is_new_trace() {
            self.begin_layer_tracing();
        }
        if self.frame_viewer_trace_enabled() {
            self.trace_frame_viewer_snapshot();
        }
        self.update_hud();
    }

    pub fn BuildMetadata(&mut self) -> CompositorFrameMetadata {
        self.make_metadata()
    }

    pub fn ApplyContentAndDeadline(&mut self, metadata: &mut CompositorFrameMetadata) -> bool {
        let transition = self.process_view_transition_requests(metadata);
        self.populate_content_color_usage(metadata);
        self.set_shared_element_resources(metadata);
        let forced = transition.delay_layer_tree_view_deletion && transition.has_animate_renderer;
        self.set_frame_deadline(metadata, forced);
        forced
    }

    pub fn FinalizeMetadata(&mut self, metadata: &mut CompositorFrameMetadata) -> bool {
        self.populate_interval_metadata(metadata);
        self.finalize_pre_observer_metadata(metadata);
        if self.has_render_frame_metadata_observer() || self.trees_in_viz_process() {
            self.process_render_frame_metadata(metadata);
            return true;
        }
        false
    }

    pub fn AnnotateLatency(&mut self, metadata: &mut CompositorFrameMetadata) -> bool {
        if !self.commits_to_active_tree() && self.metadata_has_latency(metadata) {
            self.annotate_latency(metadata);
            return true;
        }
        false
    }

    pub fn SubmitUnboundedFrameIfNeeded(&mut self) -> bool {
        if self.has_unbounded_render_passes() && self.has_unbounded_frame_sink_handler() {
            self.submit_unbounded_frame();
            return true;
        }
        false
    }

    /// Export resource leases and move this frame's passes exactly once.
    pub fn Finish(mut self, metadata: CompositorFrameMetadata) -> CompositorFrame {
        self.finalize_frame(metadata)
    }
}
