//! Live owner facets used by cc/trees/draw_property_utils. Layer identities and
//! effect ids resolve retained objects, never projections or copies of trees.
//! Setters mutate only the resident draw-property fields of those objects.
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Vector2dF;
use crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
use layerize_commit::property_types::ViewTransitionElementResourceId;
pub use compositor_draw::ViewTransitionToken;
use std::collections::BTreeSet;

pub use layerize_commit::layer_value_backend::DrawFilters;

// The draw walk reads and writes LayerImpl draw properties directly on the
// resident CompositorLayer (runtime/layer.rs).
/// cc::ViewTransitionContentLayerImpl
/// (cc/layers/view_transition_content_layer_impl.h), a LayerImpl subclass that
/// is not yet a CompositorLayer variant. It has no values until it is
/// translated, so CompositorLayer::AsViewTransitionContentLayer returns None.
pub enum ViewTransitionContentLayerImpl {}
impl ViewTransitionContentLayerImpl {
    // Source: cc/layers/view_transition_content_layer_impl.h
    // SetOriginatingSurfaceContentRect.
    pub fn SetOriginatingSurfaceContentRect(&mut self, _rect: Rect) {
        match *self {}
    }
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

