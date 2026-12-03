//! Drawn-frame submission lifecycle.
//!
//! The facade supplies resident frame/tree/service operations, while Frame
//! owns early-out behavior, submit-route selection, post-submit cleanup order,
//! and the metrics that identify where submission time was spent.

use super::FrameDrawSubmissionAdapter;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawSubmissionStats {
    pub no_damage_early_out: bool,
    pub used_external_display_tree: bool,
    pub drawn_with_new_layer_tree: bool,
    pub top_controls_moved: bool,
    pub cleared_copy_requests: bool,
    pub notified_throttling_change: bool,
}

pub fn SubmitDrawnFrame(
    context: &mut FrameDrawSubmissionAdapter<'_, '_>,
) -> (Option<crate::cc::metrics::submit_info::SubmitInfo<crate::runtime::input::EventMetricsSet>>, DrawSubmissionStats) {
    let mut trace = browser_tracing::span("compositor.frame", "Compositor.Frame.DrawLayers");
    context.reset_requires_high_resolution_draw();
    if context.frame_has_no_damage() {
        context.trace_no_damage_early_out();
        context.break_swap_promises_for_no_damage();
        let used_external_display_tree = context.uses_external_display_tree();
        if used_external_display_tree {
            context.update_external_display_tree_without_damage();
        }
        context.reset_change_tracking();
        if context.is_ui_tree() {
            context.discard_ui_event_metrics();
        }
        trace.set("no_damage_early_out", 1.0);
        trace.set(
            "external_display_tree",
            used_external_display_tree as u8 as f64,
        );
        return (
            None,
            DrawSubmissionStats {
                no_damage_early_out: true,
                used_external_display_tree,
                ..Default::default()
            },
        );
    }

    context.set_frame_sink_source_frame_number();
    let drawn_with_new_layer_tree = context.update_drawn_with_new_layer_tree();
    context.generate_compositor_frame();
    context.maybe_dump_compositor_frame();
    let top_controls_moved = context.update_top_controls_visible_height();
    context.capture_debug_begin_frame_ack();
    context.collect_event_metrics();
    context.collect_normalized_invalidated_area();
    context.verbose_log_compositor_frame();
    let used_external_display_tree = context.uses_external_display_tree();
    if used_external_display_tree {
        context.submit_external_display_tree();
    } else {
        context.submit_to_frame_sink();
    }
    context.validate_debug_begin_frame_ack();

    context.stop_completed_draw_sequences();
    context.clear_swap_promises();
    let cleared_copy_requests = context.frame_has_copy_requests();
    if cleared_copy_requests {
        context.clear_copy_requests();
        context.mark_draw_properties_dirty();
        context.request_commit();
    }
    context.mark_surface_damage_drawn();
    if context.root_surface_exists() {
        context.reset_viewport_and_root_damage();
    }
    context.reset_change_tracking();
    if !context.is_ui_tree() {
        context.notify_devtools_frame_drawn();
    }
    if !used_external_display_tree {
        context.issue_rendering_stats();
    }
    let notified_throttling_change = context.throttling_enabled() && context.throttling_changed();
    if notified_throttling_change {
        context.notify_throttling_changed();
    }
    context.update_checkerboard_priority();
    let submit_info = context.make_submit_info(drawn_with_new_layer_tree, top_controls_moved);

    trace.set("no_damage_early_out", 0.0);
    trace.set(
        "external_display_tree",
        used_external_display_tree as u8 as f64,
    );
    trace.set(
        "drawn_with_new_layer_tree",
        drawn_with_new_layer_tree as u8 as f64,
    );
    trace.set("top_controls_moved", top_controls_moved as u8 as f64);
    trace.set("cleared_copy_requests", cleared_copy_requests as u8 as f64);
    trace.set(
        "notified_throttling_change",
        notified_throttling_change as u8 as f64,
    );
    (
        Some(submit_info),
        DrawSubmissionStats {
            no_damage_early_out: false,
            used_external_display_tree,
            drawn_with_new_layer_tree,
            top_controls_moved,
            cleared_copy_requests,
            notified_throttling_change,
        },
    )
}

