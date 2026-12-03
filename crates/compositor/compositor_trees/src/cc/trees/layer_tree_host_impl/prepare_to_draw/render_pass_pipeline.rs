//! Frame render-pass calculation and abort policy of
//! LayerTreeHostImpl::CalculateRenderPasses
//! (cc/trees/layer_tree_host_impl.cc:1124-1500).

use super::RenderPassPipelineAdapter;
use crate::cc::scheduler::draw_result::DrawResult;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderPassContentResult {
    pub num_missing_tiles: i32,
    pub have_missing_animated_tiles: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderPassPipelineStats {
    pub empty_tree: bool,
    pub no_damage_early_out: bool,
    pub num_missing_tiles: i32,
    pub aborted_checkerboard_animation: bool,
    pub aborted_missing_high_resolution_content: bool,
    pub forced_success: bool,
}

pub fn CalculateRenderPasses(
    context: &mut RenderPassPipelineAdapter<'_, '_>,
    expects_to_draw: bool,
) -> (DrawResult, RenderPassPipelineStats) {
    let mut trace =
        browser_tracing::span("compositor.draw", "Compositor.Draw.CalculateRenderPasses");
    if context.layer_list_empty() {
        context.create_empty_root_pass();
        trace.set("empty_tree", 1.0);
        return (
            DrawResult::kSuccess,
            RenderPassPipelineStats {
                empty_tree: true,
                ..Default::default()
            },
        );
    }

    context.update_damage_tracking();
    let mut has_damage = context.has_damage();
    if expects_to_draw {
        context.validate_expected_draw_damage(has_damage);
        has_damage = true;
    }
    if has_damage {
        context.increment_consecutive_damage_frames();
    } else {
        context.trace_empty_damage();
        context.mark_frame_has_no_damage();
        context.reset_consecutive_damage_frames();
        trace.set("no_damage_early_out", 1.0);
        return (
            DrawResult::kSuccess,
            RenderPassPipelineStats {
                no_damage_early_out: true,
                ..Default::default()
            },
        );
    }

    context.begin_render_pass_trace();
    context.reset_handle_visibility_changed();
    context.update_view_transition_save_state();
    context.build_render_surface_passes();
    context.damage_root_pass_for_hud();
    context.prepare_compositing_throttling();
    let content = context.append_render_pass_quads();

    let mut result = DrawResult::kSuccess;
    let mut stats = RenderPassPipelineStats {
        num_missing_tiles: content.num_missing_tiles,
        ..Default::default()
    };
    if content.have_missing_animated_tiles && !context.commits_to_active_tree() {
        if expects_to_draw {
            context.report_expected_checkerboard_animation();
        } else {
            result = DrawResult::kAbortedCheckerboardAnimations;
            stats.aborted_checkerboard_animation = true;
        }
    }
    if context.frame_checkerboarded_needs_raster() && context.requires_high_resolution_to_draw() {
        if expects_to_draw {
            context.report_expected_missing_high_resolution_content();
        } else {
            result = DrawResult::kAbortedMissingHighResContent;
            stats.aborted_missing_high_resolution_content = true;
        }
    }
    if context.resourceless_software_draw() || context.frame_has_view_transition_save_directive() {
        result = DrawResult::kSuccess;
        stats.forced_success = true;
    }
    context.validate_render_passes();
    context.fill_root_background(content.num_missing_tiles);
    if context.outputs_frame_data() {
        context.prune_render_passes();
    }
    context.finish_render_pass_trace(result, content.num_missing_tiles);
    context.validate_final_result(result);

    trace.set("missing_tiles", content.num_missing_tiles as f64);
    trace.set(
        "aborted_checkerboard_animation",
        stats.aborted_checkerboard_animation as u8 as f64,
    );
    trace.set(
        "aborted_missing_high_resolution_content",
        stats.aborted_missing_high_resolution_content as u8 as f64,
    );
    trace.set("forced_success", stats.forced_success as u8 as f64);
    (result, stats)
}

