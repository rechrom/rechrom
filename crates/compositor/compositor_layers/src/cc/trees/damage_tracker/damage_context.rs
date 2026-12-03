//! The owning LayerTreeImpl as `DamageTracker::UpdateDamageTracking` walks it
//! (cc/trees/damage_tracker.cc:32-184). The tracker reads the resident
//! LayerImpl (`CompositorLayer`) and RenderSurfaceImpl directly; only the tree
//! walk is reached through this facet, because LayerTreeImpl lives in
//! compositor_trees above. Every tracker reference is the resident tracker
//! owned by its render surface; no tree, surface, layer or tracker state is
//! copied.

use crate::{
    cc::{
        layers::render_surface_impl::{PropertyTrees, RenderSurfaceImpl, Transform},
        trees::damage_tracker::DamageTracker,
    },
    runtime::layer::CompositorLayer,
};
use compositor_tree::geometry::Rect;

// Kept: DamageTracker::UpdateDamageTracking(LayerTreeImpl*) upward call
// (sole impl compositor_trees runtime::draw::DamageContext over LayerTreeImpl).
pub trait DamageContext: Sized {
    type LayerIterator<'a>: Iterator<Item = i32>
    where
        Self: 'a;
    type SurfaceIterator<'a>: Iterator<Item = i32>
    where
        Self: 'a;
    fn layers(&self) -> Self::LayerIterator<'_>;
    fn property_trees(&self) -> &PropertyTrees;
    fn hud_layer(&self) -> Option<i32>;
    fn GetRenderSurfaceList(&self) -> Self::SurfaceIterator<'_>;
    fn GetRenderSurface(&self, effect_id: i32) -> Option<i32>;
    fn LowestCommonAncestorWithRenderSurface(&self, first: i32, second: i32) -> i32;
    fn EffectTargetId(&self, effect_id: i32) -> i32;
    fn EffectTransformId(&self, effect_id: i32) -> i32;
    fn layer(&self, id: i32) -> &CompositorLayer;
    fn surface(&self, effect_id: i32) -> &RenderSurfaceImpl;
    fn damage_tracker(&self, effect_id: i32) -> &DamageTracker {
        self.surface(effect_id).damage_tracker()
    }
    fn GetViewTransitionTransform(&self, shared_element_rect: Rect, content_rect: Rect)
        -> Transform;
}
