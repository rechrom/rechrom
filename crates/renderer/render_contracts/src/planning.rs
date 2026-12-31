use crate::{RenderPassRequirements, RendererSettings};
use gfx::geometry::Rect;
use viz::adapter::{AggregatedRenderPass, VizOutput};

/// Damage after the direct renderer has checked for a skipped pass.
/// A child can reuse undamaged pixels only within a valid backing.
#[derive(Clone, Copy, Debug)]
pub enum PassDamage {
    Root {
        damage: Rect,
        framebuffer_damage: Rect,
    },
    Child {
        drawn_rect: Rect,
    },
}

/// Compute backing properties and damage for already aggregated passes.
/// The caller owns allocation, clipping to the output and pass traversal.
// Kept: DirectRenderer pass requirements and scissor calculation, impl in render_pass_planning.
pub trait IRenderPassPlanningEngine {
    fn CalculateRenderPassRequirements(
        &mut self,
        pass: &AggregatedRenderPass,
        root: bool,
        settings: &RendererSettings,
    ) -> RenderPassRequirements;

    fn ComputeScissorRectForRenderPass(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        damage: PassDamage,
    ) -> Rect;
}
