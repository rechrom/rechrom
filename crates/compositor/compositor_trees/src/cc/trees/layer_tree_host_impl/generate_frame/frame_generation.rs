//! Compositor-frame generation pipeline.
//!
//! The facade supplies concrete tree, metadata, resource, and frame operations.
//! This module owns the phase order and every branch that decides which frame
//! generation work runs, so generation cost is attributable to Frame.

use super::FrameGenerationAdapter;
use super::view_transition_requests::ViewTransitionRequestResult;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameGenerationStats {
    pub recorded_memory_history: bool,
    pub saved_debug_rects: bool,
    pub began_layer_tracing: bool,
    pub traced_frame_viewer_snapshot: bool,
    pub processed_render_frame_metadata: bool,
    pub annotated_latency: bool,
    pub submitted_unbounded_frame: bool,
    pub forced_view_transition_deadline: bool,
}

pub fn GenerateCompositorFrame(
    context: &mut FrameGenerationAdapter<'_, '_>,
) -> (crate::runtime::host_types::CpuFrame, FrameGenerationStats) {
    let mut trace = browser_tracing::span("compositor.frame", "Compositor.Frame.Generate");
    let mut stats = FrameGenerationStats::default();

    if !context.trees_in_viz_process() {
        context.record_memory_history();
        stats.recorded_memory_history = true;
    }
    if context.debug_rects_enabled() {
        context.save_debug_rects();
        stats.saved_debug_rects = true;
    }
    context.trace_scroll_delta_and_reset();
    if context.is_new_trace() {
        context.begin_layer_tracing();
        stats.began_layer_tracing = true;
    }
    if context.frame_viewer_trace_enabled() {
        context.trace_frame_viewer_snapshot();
        stats.traced_frame_viewer_snapshot = true;
    }
    context.update_hud();

    let mut metadata = context.make_metadata();
    let transition = context.process_view_transition_requests(&mut metadata);
    context.populate_content_color_usage(&mut metadata);
    context.set_shared_element_resources(&mut metadata);
    stats.forced_view_transition_deadline =
        transition.delay_layer_tree_view_deletion && transition.has_animate_renderer;
    context.set_frame_deadline(&mut metadata, stats.forced_view_transition_deadline);
    context.populate_interval_metadata(&mut metadata);
    context.finalize_pre_observer_metadata(&mut metadata);

    if context.has_render_frame_metadata_observer() || context.trees_in_viz_process() {
        context.process_render_frame_metadata(&mut metadata);
        stats.processed_render_frame_metadata = true;
    }
    if !context.commits_to_active_tree() && context.metadata_has_latency(&metadata) {
        context.annotate_latency(&mut metadata);
        stats.annotated_latency = true;
    }
    if context.has_unbounded_render_passes() && context.has_unbounded_frame_sink_handler() {
        context.submit_unbounded_frame();
        stats.submitted_unbounded_frame = true;
    }

    let frame = context.finalize_frame(metadata);
    trace.set(
        "forced_view_transition_deadline",
        stats.forced_view_transition_deadline as u8 as f64,
    );
    trace.set(
        "render_frame_metadata",
        stats.processed_render_frame_metadata as u8 as f64,
    );
    trace.set("annotated_latency", stats.annotated_latency as u8 as f64);
    trace.set(
        "unbounded_frame",
        stats.submitted_unbounded_frame as u8 as f64,
    );
    (frame, stats)
}

