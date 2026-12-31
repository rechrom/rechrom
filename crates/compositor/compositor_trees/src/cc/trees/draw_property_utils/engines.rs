//! Draw decisions shared by active, pending and recycled trees on the impl sequence.
use super::{DrawContext, DrawPropertyTrees, RectF};
pub use crate::runtime::draw::DamageContext as DamageTrackingContext;
use compositor_draw::render_surface_pruning;
pub use compositor_draw::render_surface_pruning::{
    LayerContributorCandidate, LayerContributorPrunePlan, RenderSurfacePruneCandidate,
    RenderSurfacePrunePlan, RenderSurfacePruneStats,
};

pub struct TreeDrawEngines {
    pub(crate) properties: Box<dyn IDrawPropertiesEngine>,
    pub(crate) damage: Box<dyn IDamageTrackingEngine>,
}

impl TreeDrawEngines {
    pub fn new(
        properties: Box<dyn IDrawPropertiesEngine>,
        damage: Box<dyn IDamageTrackingEngine>,
    ) -> Self {
        Self { properties, damage }
    }
}

impl Default for TreeDrawEngines {
    fn default() -> Self {
        Self::new(
            Box::new(DrawPropertiesEngine::default()),
            Box::new(DamageTrackingEngine),
        )
    }
}

/// Return layer IDs for the update walk. The tree retains the resulting surface list.
// Kept: cc::draw_property_utils::CalculateDrawProperties (cc/trees/draw_property_utils.cc).
pub trait IDrawPropertiesEngine {
    fn CalculateDrawProperties(&self, input: DrawPropertiesContext<'_, '_>) -> Vec<i32>;
}

pub struct DrawPropertiesEngine {
    surfaces: Box<dyn IRenderSurfaceEngine>,
}

impl DrawPropertiesEngine {
    pub fn new(surfaces: Box<dyn IRenderSurfaceEngine>) -> Self {
        Self { surfaces }
    }
}

impl Default for DrawPropertiesEngine {
    fn default() -> Self {
        Self::new(Box::new(RenderSurfaceEngine))
    }
}

impl IDrawPropertiesEngine for DrawPropertiesEngine {
    fn CalculateDrawProperties(&self, mut input: DrawPropertiesContext<'_, '_>) -> Vec<i32> {
        input.UpdatePropertyTreesAndRenderSurfaces();
        let visible = input.FindLayersThatNeedUpdates();
        input.ComputeDrawPropertiesOfVisibleLayers(&visible);
        input.CalculateRenderSurfaceLayerList(&*self.surfaces);
        visible
    }
}

/// Borrowed for one update. Layer IDs belong to this tree only.
pub struct DrawPropertiesContext<'a, 'tree> {
    pub(super) context: &'a mut DrawContext<'tree>,
    pub(super) p: &'a mut DrawPropertyTrees,
    pub(super) list: &'a mut Vec<i32>,
}

impl DrawPropertiesContext<'_, '_> {
    pub fn layer_count(&self) -> usize {
        self.context.layer_count()
    }

    pub fn layer_id_at(&self, index: usize) -> i32 {
        self.context.layer_id_at(index)
    }

    pub fn UpdatePropertyTreesAndRenderSurfaces(&mut self) {
        let context = &mut *self.context;
        let p = &mut *self.p;
        super::UpdatePageScaleFactor(
            p,
            context.PageScaleTransformNodeId(),
            context.current_page_scale_factor(),
        );
        p.clip_tree_mutable()
            .SetViewportClip(RectF::from(context.GetDeviceViewport()));
        {
            let (tree, mut view) = p.transform_tree_with_context();
            tree.SetRootScaleAndTransform(
                context.device_scale_factor(),
                &context.DrawTransform(),
                &mut view,
            );
            tree.set_external_page_scale_factor(context.external_page_scale_factor());
        }
        super::UpdatePropertyTreesAndRenderSurfaces(context, p);
    }

    pub fn FindLayersThatNeedUpdates(&self) -> Vec<i32> {
        self.context
            .TraceScope("draw_property_utils::FindLayersThatNeedUpdates", None);
        let mut visible = Vec::new();
        super::FindLayersThatNeedUpdates(self.context, self.p, &mut visible);
        visible
    }

    pub fn ComputeDrawPropertiesOfVisibleLayers(&mut self, visible: &[i32]) {
        self.context.TraceScope(
            "draw_property_utils::ComputeDrawPropertiesOfVisibleLayers",
            Some(visible.len()),
        );
        super::ComputeDrawPropertiesOfVisibleLayers(self.context, visible, self.p);
    }

    pub fn CalculateRenderSurfaceLayerList(&mut self, engine: &dyn IRenderSurfaceEngine) {
        self.context
            .TraceScope("CalculateRenderSurfaceLayerList", None);
        let max_texture_size = self.context.max_texture_size();
        super::CalculateRenderSurfaceLayerList(
            engine,
            self.context,
            self.p,
            self.list,
            max_texture_size,
        );
    }
}

/// Decide membership in target order. Keep the root, and provide matching
/// contributor decrements for each removal. Only the tree applies the plan.
// Kept: cc::draw_property_utils::ComputeListOfNonEmptySurfaces (cc/trees/draw_property_utils.cc).
pub trait IRenderSurfaceEngine {
    fn PlanRenderSurfacePruning(
        &self,
        candidates: &[RenderSurfacePruneCandidate],
    ) -> RenderSurfacePrunePlan;

    fn PlanLayerContributorPruning(
        &self,
        nonmember_surfaces: &[i32],
        candidates: &[LayerContributorCandidate],
    ) -> LayerContributorPrunePlan;
}

pub struct RenderSurfaceEngine;

impl IRenderSurfaceEngine for RenderSurfaceEngine {
    fn PlanRenderSurfacePruning(
        &self,
        candidates: &[RenderSurfacePruneCandidate],
    ) -> RenderSurfacePrunePlan {
        render_surface_pruning::PlanRenderSurfacePruning(candidates)
    }

    fn PlanLayerContributorPruning(
        &self,
        nonmember_surfaces: &[i32],
        candidates: &[LayerContributorCandidate],
    ) -> LayerContributorPrunePlan {
        render_surface_pruning::PlanLayerContributorPruning(nonmember_surfaces, candidates)
    }
}

/// Both early damage checks and render pass preparation use the same histories.
// Kept: cc::DamageTracker::UpdateDamageTracking (cc/trees/damage_tracker.cc).
pub trait IDamageTrackingEngine {
    fn UpdateDamageTracking(&self, input: &DamageTrackingContext<'_>);
}

pub struct DamageTrackingEngine;

impl IDamageTrackingEngine for DamageTrackingEngine {
    fn UpdateDamageTracking(&self, input: &DamageTrackingContext<'_>) {
        crate::cc::trees::damage_tracker::DamageTracker::UpdateDamageTracking(input);
    }
}
