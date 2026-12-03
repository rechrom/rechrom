//! Live owner facets used by cc/trees/draw_property_utils. Layer identities and
//! effect ids resolve retained objects, never projections or copies of trees.
//! Setters mutate only the resident draw-property fields of those objects.
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Vector2dF;
use crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
use layerize_commit::property_tree_services::PropertyTreeTransform;
use layerize_commit::property_types::MaskFilterInfo;
use layerize_commit::property_types::ViewTransitionElementResourceId;
pub use compositor_draw::ViewTransitionToken;
use std::collections::BTreeSet;

// C2: gfx::Transform facet the draw walk calls; its one impl is on the shared
// value type (layerize_commit::transform::Transform) and becomes inherent when
// the draw package owns gfx::Transform's impl-side methods.
pub trait DrawTransform: PropertyTreeTransform {
    fn InverseOrIdentity(&self) -> Self;
    fn MapRectInt(&self, rect: Rect) -> Rect;
    fn ApplyMaskFilterInfo(&self, info: &mut MaskFilterInfo);
}
pub use layerize_commit::layer_value_backend::DrawFilters;

// The draw walk reads and writes LayerImpl draw properties directly on the
// resident CompositorLayer (runtime/layer.rs).
// C2: cc::ViewTransitionContentLayerImpl::SetOriginatingSurfaceContentRect;
// no impl until that LayerImpl subclass is translated.
pub trait ViewTransitionContentDrawLayer {
    fn SetOriginatingSurfaceContentRect(&mut self, rect: Rect);
}
/// The impl LayerTreeImpl's cc::PropertyTrees the draw walk updates.
pub type DrawPropertyTrees = PropertyTreesFor;
// Source dependency: components/viz/common/view_transition_element_resource_id.cc:49-56.
pub fn MatchesToken(
    id: ViewTransitionElementResourceId,
    tokens: &BTreeSet<ViewTransitionToken>,
) -> bool {
    !id.for_scope_snapshot && id.transition_token.is_some_and(|t| tokens.contains(&t))
}

/// Narrow live geometry consumed by source LayerVisibleRect (cc:1648-1725).
/// Splitting this read-only facet avoids manufacturing DrawLayer's unrelated
/// mutation capabilities when a resident LayerImpl is queried during hit-test.
// Kept: two impls (LayerImpl's geometry view and the resident CompositorLayer)
// share source LayerVisibleRect.
pub trait LayerVisibleRectLayer {
    fn effect_tree_index(&self) -> i32;
    fn clip_tree_index(&self) -> i32;
    fn transform_tree_index(&self) -> i32;
    fn offset_to_transform_parent(&self) -> Vector2dF;
}

