//! LayerTreeHostImpl::PrepareToDraw (cc/trees/layer_tree_host_impl.cc:1809-1960).
use crate::cc::trees::draw_property_utils::engines::TreeDrawEngines;
use std::rc::Rc;
use super::{DrawContext, IRenderPassEngine, RenderPassContext};
use crate::cc::scheduler::draw_result::DrawResult;

/// The scheduler has admitted this draw. ProxyImpl retains the forced-draw
/// decision and always runs DidDrawAllLayers, including after an abort.
// Kept: cc::LayerTreeHostImpl::PrepareToDraw, selected per impl compositor.
pub trait IDrawEngine {
    /// Bound once at compositor construction, including trees updated outside PrepareToDraw.
    fn tree_engines(&self) -> Rc<TreeDrawEngines>;
    fn PrepareToDraw(&self, context: DrawContext<'_, '_>, expects_to_draw: bool) -> DrawResult;
}

pub struct DrawEngine {
    trees: Rc<TreeDrawEngines>,
    passes: Box<dyn IRenderPassEngine>,
}

impl DrawEngine {
    pub fn new(trees: Rc<TreeDrawEngines>, passes: Box<dyn IRenderPassEngine>) -> Self {
        Self { trees, passes }
    }
}

impl IDrawEngine for DrawEngine {
    fn tree_engines(&self) -> Rc<TreeDrawEngines> {
        self.trees.clone()
    }

    fn PrepareToDraw(&self, mut context: DrawContext<'_, '_>, expects_to_draw: bool) -> DrawResult {
        let mut trace = browser_tracing::span("compositor.draw", "Compositor.Draw.PrepareToDraw");
        context.UpdateDrawProperties();
        let resident = context.PrepareTiles();
        let checkerboarded = resident && context.frame.checkerboarded_needs_raster;
        let viewport_damage = context.ResetFrame();
        let result = context.CalculateRenderPasses(&*self.passes, expects_to_draw);
        context.verbose_log_frame();
        let failed = result != DrawResult::kSuccess;
        if failed {
            context.assert_not_resourceless_draw();
        }
        let coerced = failed && expects_to_draw;
        trace.set("resident_tile_preparation", resident as u8 as f64);
        trace.set("checkerboarded_needs_raster", checkerboarded as u8 as f64);
        trace.set("added_viewport_damage", viewport_damage as u8 as f64);
        trace.set("coerced_expected_failure_to_success", coerced as u8 as f64);
        if coerced {
            context.report_expected_draw_failure();
            DrawResult::kSuccess
        } else {
            result
        }
    }
}

impl DrawContext<'_, '_> {
    pub fn UpdateDrawProperties(&mut self) {
        self.trace_source_prepare();
        self.input_will_draw();
        self.tick_worklet_animations();
        let updated = self.update_draw_properties();
        debug_assert!(updated, "UpdateDrawProperties failed during draw");
    }

    /// Returns whether this host prepares resident tiles.
    pub fn PrepareTiles(&mut self) -> bool {
        if self.uses_external_tree_raster() {
            return false;
        }
        let missing = !self.prepare_resident_tiles_to_draw();
        self.set_checkerboarded_needs_raster(missing);
        true
    }

    /// Reset the frame lists and carry viewport damage into the root surface.
    pub fn ResetFrame(&mut self) -> bool {
        self.reset_frame_for_draw();
        let root = self.root_render_surface_exists();
        if root {
            self.add_viewport_damage();
        }
        root
    }

    /// Source: cc/trees/layer_tree_host_impl.cc:1108-1585.
    pub fn CalculateRenderPasses(
        &mut self,
        engine: &dyn IRenderPassEngine,
        expects_to_draw: bool,
    ) -> DrawResult {
        debug_assert!(self.frame.render_passes.is_empty());
        debug_assert!(self.host.CanDraw(self.context));
        debug_assert!(!expects_to_draw || self.host.settings_.trees_in_viz_in_viz_process);
        engine.CalculateRenderPasses(
            &mut RenderPassContext::new(self.host, self.frame, self.context),
            expects_to_draw,
        )
    }
}
