//! LayerTreeHostImpl::CalculateRenderPasses (cc/trees/layer_tree_host_impl.cc:1124-1500).
pub use super::{
    render_pass_build::{
        ISurfacePassEngine, SurfacePassEngine, SurfacePassInfo, SurfacePassResult,
    },
    render_pass_pruning::{
        IRenderPassPruningEngine, QuadMaterial, RenderPassPruningEngine, RenderPassPruningStats,
    },
    render_pass_quad_walk::{
        IQuadEngine, QuadEngine, QuadEntry, QuadOptions, QuadResult, TrackedElementClass,
    },
    QuadContext, RenderPassContext, RenderPassPruningContext, SurfacePassContext,
};
pub use crate::cc::layers::append_quads_data::AppendQuadsData;
use crate::cc::scheduler::draw_result::DrawResult;
pub use crate::runtime::{frame::RenderPassId, types::SurfaceId};
pub use layerize_commit::property_types::ViewTransitionElementResourceId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderPassContentResult {
    pub num_missing_tiles: i32,
    pub have_missing_animated_tiles: bool,
}

/// Writes passes into the current frame. Empty trees and frames without
/// damage complete here, before traversal of any quads.
// Kept: cc::LayerTreeHostImpl::CalculateRenderPasses, supplied to DrawEngine.
pub trait IRenderPassEngine {
    fn CalculateRenderPasses(
        &self,
        context: &mut RenderPassContext<'_, '_>,
        expects_to_draw: bool,
    ) -> DrawResult;
}

pub struct RenderPassEngine {
    surfaces: Box<dyn ISurfacePassEngine>,
    quads: Box<dyn IQuadEngine>,
    pruning: Box<dyn IRenderPassPruningEngine>,
}

impl RenderPassEngine {
    pub fn new(
        surfaces: Box<dyn ISurfacePassEngine>,
        quads: Box<dyn IQuadEngine>,
        pruning: Box<dyn IRenderPassPruningEngine>,
    ) -> Self {
        Self {
            surfaces,
            quads,
            pruning,
        }
    }
}

impl Default for RenderPassEngine {
    fn default() -> Self {
        Self::new(
            Box::new(SurfacePassEngine),
            Box::new(QuadEngine),
            Box::new(RenderPassPruningEngine),
        )
    }
}

impl IRenderPassEngine for RenderPassEngine {
    fn CalculateRenderPasses(
        &self,
        context: &mut RenderPassContext<'_, '_>,
        expects_to_draw: bool,
    ) -> DrawResult {
        let mut trace =
            browser_tracing::span("compositor.draw", "Compositor.Draw.CalculateRenderPasses");
        if context.CreateEmptyRootPassIfNeeded() {
            trace.set("empty_tree", 1.0);
            return DrawResult::kSuccess;
        }
        if !context.UpdateDamage(expects_to_draw) {
            trace.set("no_damage_early_out", 1.0);
            return DrawResult::kSuccess;
        }
        let content = context.BuildRenderPasses(&*self.surfaces, &*self.quads);
        let mut result = DrawResult::kSuccess;
        let animated = content.have_missing_animated_tiles && !context.commits_to_active_tree();
        if animated {
            if expects_to_draw {
                context.report_expected_checkerboard_animation();
            } else {
                result = DrawResult::kAbortedCheckerboardAnimations;
            }
        }
        let missing = context.frame_checkerboarded_needs_raster()
            && context.requires_high_resolution_to_draw();
        if missing {
            if expects_to_draw {
                context.report_expected_missing_high_resolution_content();
            } else {
                result = DrawResult::kAbortedMissingHighResContent;
            }
        }
        let forced = context.resourceless_software_draw()
            || context.frame_has_view_transition_save_directive();
        if forced {
            result = DrawResult::kSuccess;
        }
        context.FinishRenderPasses(&*self.pruning, result, content.num_missing_tiles);
        trace.set("missing_tiles", content.num_missing_tiles as f64);
        trace.set(
            "aborted_checkerboard_animation",
            (animated && !expects_to_draw) as u8 as f64,
        );
        trace.set(
            "aborted_missing_high_resolution_content",
            (missing && !expects_to_draw) as u8 as f64,
        );
        trace.set("forced_success", forced as u8 as f64);
        result
    }
}

impl RenderPassContext<'_, '_> {
    pub fn CreateEmptyRootPassIfNeeded(&mut self) -> bool {
        if !self.layer_list_empty() {
            return false;
        }
        self.create_empty_root_pass();
        true
    }

    /// A false result leaves the no-damage marker for DrawLayers.
    pub fn UpdateDamage(&mut self, expects_to_draw: bool) -> bool {
        self.update_damage_tracking();
        let has_damage = self.has_damage();
        if expects_to_draw {
            self.validate_expected_draw_damage(has_damage);
        }
        if has_damage || expects_to_draw {
            self.increment_consecutive_damage_frames();
            true
        } else {
            self.trace_empty_damage();
            self.mark_frame_has_no_damage();
            self.reset_consecutive_damage_frames();
            false
        }
    }

    pub fn BuildRenderPasses(
        &mut self,
        surfaces: &dyn ISurfacePassEngine,
        quads: &dyn IQuadEngine,
    ) -> RenderPassContentResult {
        self.begin_render_pass_trace();
        self.reset_handle_visibility_changed();
        let tokens = self.update_view_transition_save_state();
        let passes = self.build_render_surface_passes(surfaces, &tokens);
        self.damage_root_pass_for_hud();
        self.prepare_compositing_throttling();
        self.append_render_pass_quads(quads, &passes.known_resource_ids, &tokens)
    }

    pub fn FinishRenderPasses(
        &mut self,
        pruning: &dyn IRenderPassPruningEngine,
        result: DrawResult,
        num_missing_tiles: i32,
    ) {
        self.validate_render_passes();
        self.fill_root_background(num_missing_tiles);
        if self.outputs_frame_data() {
            self.prune_render_passes(pruning);
        }
        self.finish_render_pass_trace(result, num_missing_tiles);
        self.validate_final_result(result);
    }
}
