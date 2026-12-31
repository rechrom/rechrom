//! One effect-tree walk per dirty tree. Only the walk boundary uses dynamic dispatch.
use crate::cc::layers::effect_tree_layer_list_iterator::EffectTreeLayerListIterator;
pub use crate::cc::layers::effect_tree_layer_list_iterator::{
    Position as OcclusionPosition, State as OcclusionState,
};
use crate::cc::trees::{
    layer_tree_host_impl::services::RenderPassState, layer_tree_impl::LayerTreeImpl,
    occlusion_tracker::OcclusionTracker,
};
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner as _;
pub use compositor_tile::{occlusion::Occlusion, simple_enclosed_region::SimpleEnclosedRegion};
pub use compositor_tree::region::Region as ScreenRegion;
use layerize_commit::{
    geometry::{Rect, Size},
    transform::Transform,
};

/// Write content-space occlusion for every drawn layer and contributing surface.
/// Return the remaining visible region in screen space to the owning tree.
// Kept: cc::LayerTreeImpl::UpdateDrawProperties (cc/trees/layer_tree_impl.cc).
pub trait IOcclusionEngine {
    fn ComputeOcclusion(&self, input: OcclusionContext<'_>) -> ScreenRegion;
}

pub struct OcclusionContext<'a> {
    pub(crate) state: RenderPassState<'a>,
    pub(crate) minimum_tracking_size: Size,
}

impl OcclusionContext<'_> {
    pub fn minimum_tracking_size(&self) -> Size {
        self.minimum_tracking_size
    }

    pub fn screen_space_clip_rect(&self) -> Rect {
        LayerTreeImpl::RootRenderSurfaceForPropertyTrees(self.state.property_trees)
            .expect("draw properties require a root surface")
            .content_rect()
    }

    /// Reborrow the live fields for each position. The cursor only stores indices.
    pub fn Walk(&mut self, mut visit: impl FnMut(&mut Self, OcclusionPosition)) {
        let mut it = EffectTreeLayerListIterator::new(&self.state);
        while it.state() != OcclusionState::kEnd {
            let position = it.position(&self.state);
            visit(self, position);
            it.Increment(&self.state);
        }
    }

    fn read(&self) -> crate::runtime::draw::OcclusionContext<'_> {
        crate::runtime::layer_factory::MakeOcclusionContext(
            self.state.layer_list,
            self.state.property_trees,
            self.state.render_surface_list,
        )
    }

    pub fn visible_drawable_content_rect(&self, id: i32) -> Rect {
        self.read()
            .layer(id)
            .impl_base()
            .visible_drawable_content_rect()
    }

    pub fn surface_content_rect(&self, id: i32) -> Rect {
        self.read().surface(id).content_rect()
    }

    pub fn LayerDrawTransform(&self, layer_id: i32) -> Transform {
        self.state
            .layer_list
            .LayerById(layer_id)
            .unwrap()
            .DrawTransform(self.state.property_trees)
    }

    pub fn SurfaceDrawTransform(
        &self,
        surface_id: i32,
        occlusion_surface: Option<i32>,
    ) -> Transform {
        let surface = self
            .state
            .property_trees
            .effect_tree()
            .GetRenderSurface(surface_id)
            .unwrap();
        let mut transform = Transform::default();
        if let Some(occlusion_id) = occlusion_surface {
            let target = self
                .state
                .property_trees
                .effect_tree()
                .GetRenderSurface(occlusion_id)
                .unwrap();
            self.state.property_trees.GetToTarget(
                surface.TransformTreeIndexForPropertyTrees(self.state.property_trees),
                target.EffectTreeIndex(),
                &mut transform,
            );
            let node = self
                .state
                .property_trees
                .effect_tree()
                .Node(surface.EffectTreeIndex());
            super::ConcatInverseSurfaceContentsScale(node, &mut transform);
            layerize_commit::property_tree_services::PropertyTreeTransform::PostTranslate(
                &mut transform,
                *target.pixel_alignment_offset(),
            );
        }
        transform
    }

    pub fn SetLayerOcclusion(&mut self, id: i32, occlusion: Occlusion) {
        self.state
            .layer_list
            .LayerByIdMut(id)
            .unwrap()
            .SetOcclusionInContentSpace(occlusion);
    }

    pub fn SetSurfaceOcclusion(&mut self, id: i32, occlusion: &Occlusion) {
        self.state
            .property_trees
            .effect_tree_mutable()
            .GetRenderSurfaceMutable(id)
            .unwrap()
            .set_occlusion_in_content_space(occlusion);
    }
}

pub struct OcclusionEngine;

// Source: cc/trees/layer_tree_impl.cc:1882-1932.
impl IOcclusionEngine for OcclusionEngine {
    fn ComputeOcclusion(&self, mut input: OcclusionContext<'_>) -> ScreenRegion {
        let mut trace = browser_tracing::span("compositor.draw", "Compositor.Draw.OcclusionWalk");
        let mut positions = 0usize;
        let mut layers = 0usize;
        let mut target_surfaces = 0usize;
        let mut contributing_surfaces = 0usize;
        let mut tracker = OcclusionTracker::new(input.screen_space_clip_rect());
        tracker.set_minimum_tracking_size(input.minimum_tracking_size());
        input.Walk(|tree, position| {
            positions += 1;
            tracker.EnterLayer(&position, &tree.read());
            match position.state {
                OcclusionState::kLayer => {
                    layers += 1;
                    let id = position.current_layer.expect("layer walk position");
                    let transform = tree.LayerDrawTransform(id);
                    tree.SetLayerOcclusion(id, tracker.GetCurrentOcclusionForLayer(&transform));
                }
                OcclusionState::kTargetSurface => target_surfaces += 1,
                OcclusionState::kContributingSurface => {
                    contributing_surfaces += 1;
                    let id = position
                        .current_render_surface
                        .expect("contributing surface walk position");
                    let transform = tree
                        .SurfaceDrawTransform(id, tracker.OcclusionSurfaceForContributingSurface());
                    let occlusion = tracker.GetCurrentOcclusionForContributingSurface(&transform);
                    tree.SetSurfaceOcclusion(id, &occlusion);
                }
                OcclusionState::kEnd => unreachable!(),
            }
            tracker.LeaveLayer(&position, &tree.read());
        });
        let unoccluded = tracker.ComputeVisibleRegionInScreen(&input.read());
        trace.set("positions", positions as f64);
        trace.set("layers", layers as f64);
        trace.set("target_surfaces", target_surfaces as f64);
        trace.set("contributing_surfaces", contributing_surfaces as f64);
        unoccluded
    }
}
