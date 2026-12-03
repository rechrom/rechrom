//! Live owner facets used by cc/trees/draw_property_utils. Layer identities and
//! effect ids resolve retained objects, never projections or copies of trees.
//! Setters mutate only the resident draw-property fields of those objects.
use super::{
    geometry::{Rect, Vector2dF},
    layer_tree_impl::PropertyTreesFor,
    property_tree::PropertyTreeTransform,
    property_types::{MaskFilterInfo, ViewTransitionElementResourceId},
};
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

// C2: moves with LayerImpl. The sole impl is the resident CompositorLayer
// (runtime/layer.rs); the draw walk reads LayerImpl's draw-property fields
// through it until those calls name LayerImpl directly.
pub trait DrawLayer {
    fn transform_tree_index(&self) -> i32;
    fn effect_tree_index(&self) -> i32;
    fn clip_tree_index(&self) -> i32;
    fn render_target_effect_tree_index(&self, trees: &PropertyTreesFor) -> i32;
    fn render_target(&self, trees: &PropertyTreesFor) -> Option<i32>;
    fn offset_to_transform_parent(&self) -> Vector2dF;
    fn draws_content(&self) -> bool;
    fn bounds(&self, trees: &PropertyTreesFor) -> super::geometry::Size;
    fn should_check_backface_visibility(&self) -> bool;
    fn EnsureValidPropertyTreeIndices(&self, trees: &PropertyTreesFor);
    fn is_clipped(&self) -> bool;
    fn clip_rect(&self) -> Rect;
    fn visible_layer_rect(&self) -> Rect;
    fn target_space_transform(&self, trees: &PropertyTreesFor) -> layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>;
    fn contributes_to_drawn_render_surface(&self) -> bool;
    fn ViewTransitionResourceId(&self) -> ViewTransitionElementResourceId;
    fn IsViewTransitionContentLayer(&self) -> bool;
    fn DebugName(&self) -> String;
}
/// Unique, call-scoped access to the same resident LayerImpl returned by
/// `DrawContext::layer`. The source mutates these fields directly; keeping the
/// setters on `&mut self` avoids an interior-mutability owner or copied draw
/// properties while preserving the source algorithm in draw_property_utils.
// C2: moves with LayerImpl (sole impl CompositorLayer, runtime/layer.rs).
pub trait DrawLayerMut: DrawLayer {
    fn SetScreenSpaceTransform(&mut self, transform: layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>);
    fn SetTargetSpaceTransform(&mut self, transform: layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>);
    fn SetScreenSpaceTransformIsAnimating(&mut self, value: bool);
    fn SetMaskFilterInfo(&mut self, info: MaskFilterInfo, is_fast_rounded_corner: bool);
    fn ApplyMaskFilterInfoTransform(&mut self, transform: &layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>);
    fn SetDrawOpacity(&mut self, value: f32);
    fn SetIsClipped(&mut self, value: bool);
    fn SetClipRect(&mut self, value: Rect);
    fn SetVisibleLayerRect(&mut self, value: Rect);
    fn SetVisibleDrawableContentRect(&mut self, value: Rect);
    fn set_contributes_to_drawn_render_surface(&mut self, value: bool);
    fn set_raster_even_if_not_drawn(&mut self, value: bool);
    /// Native static_cast after the valid VT-resource check. None means this
    /// actual resident owner is not the specialized scope-external subtype
    /// (no CompositorLayer variant is ViewTransitionContentLayerImpl yet).
    fn AsViewTransitionContentLayer(&mut self) -> Option<&mut dyn ViewTransitionContentDrawLayer> {
        None
    }
}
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
// C2: moves with LayerImpl (impls: LayerImpl's geometry view and any DrawLayer).
pub trait LayerVisibleRectLayer {
    fn effect_tree_index(&self) -> i32;
    fn clip_tree_index(&self) -> i32;
    fn transform_tree_index(&self) -> i32;
    fn offset_to_transform_parent(&self) -> Vector2dF;
}
impl LayerVisibleRectLayer for dyn DrawLayer + '_ {
    fn effect_tree_index(&self) -> i32 {
        DrawLayer::effect_tree_index(self)
    }
    fn clip_tree_index(&self) -> i32 {
        DrawLayer::clip_tree_index(self)
    }
    fn transform_tree_index(&self) -> i32 {
        DrawLayer::transform_tree_index(self)
    }
    fn offset_to_transform_parent(&self) -> Vector2dF {
        DrawLayer::offset_to_transform_parent(self)
    }
}
