//! The diagnostic source walk borrows the actual layer table. Its tree queries
//! receive the caller's property trees and HUD access is a real subtype projection.
use super::{draw::LayerIds, layer::CompositorLayer};
use crate::{
    adapter::{
        debug_rect::{DebugRectContext, DebugRectHud, DebugRectHudProjection, DebugRectLayer},
        geometry::{Rect, Size},
        layer_impl::LayerImplOwner,
        layer_tree_host_impl::HostDebugDrawState,
        layer_tree_impl::{LayerTreeLayerList, PropertyTreesFor},
    },
    cc::{
        base::region::Region, input::touch_action::TouchAction,
        layers::render_surface_impl::RenderSurfaceImpl,
    },
};
impl DebugRectLayer for CompositorLayer {
    fn GetInvalidationRegionForDebugging(
        &self,
    ) -> Region<crate::runtime::owner_types::RegionBackend> {
        CompositorLayer::GetInvalidationRegionForDebugging(self)
    }
    fn draws_content(&self) -> bool {
        self.impl_base().draws_content()
    }
    fn ScreenSpaceTransform(&self, p: &PropertyTreesFor) -> crate::runtime::owner_types::Transform {
        self.impl_base().ScreenSpaceTransformForPropertyTrees(p)
    }
    fn LayerPropertyChanged(&self, p: &PropertyTreesFor) -> bool {
        self.impl_base().LayerPropertyChangedForPropertyTrees(p)
    }
    fn bounds(&self, p: &PropertyTreesFor) -> Size {
        self.impl_base().bounds_for_property_trees(p)
    }
    fn touch_action_region(
        &self,
    ) -> impl Iterator<
        Item = (
            TouchAction,
            &Region<crate::runtime::owner_types::RegionBackend>,
        ),
    > {
        self.impl_base()
            .touch_action_region()
            .iter()
            .map(|(action, region)| (*action, region))
    }
    fn wheel_event_handler_region(
        &self,
    ) -> &Region<crate::runtime::owner_types::RegionBackend> {
        self.impl_base().wheel_event_handler_region()
    }
    fn main_thread_scroll_hit_test_region(
        &self,
    ) -> &Region<crate::runtime::owner_types::RegionBackend> {
        self.impl_base().main_thread_scroll_hit_test_region()
    }
}
impl DebugRectHudProjection
    for CompositorLayer
{
    fn AsDebugRectHud(&mut self) -> Option<&mut dyn DebugRectHud> {
        // This actual enum contains Base/Solid/Picture/SolidScrollbar only.
        // No fabricated HUD fields or clear operation is attached to any one.
        None
    }
}
pub struct DebugContext<'a> {
    state: HostDebugDrawState<'a>,
}
impl<'a> DebugContext<'a> {
    pub fn new(state: HostDebugDrawState<'a>) -> Self {
        Self { state }
    }
}
impl DebugRectContext for DebugContext<'_> {
    type Layer = i32;
    type Layers<'a>
        = LayerIds<'a>
    where
        Self: 'a;
    type DebugLayer = crate::runtime::owner_types::Layer;
    fn layers(&self) -> Self::Layers<'_> {
        crate::adapter::layer_tree_impl::LayerTreeLayerList::iter(self.state.layers).map(crate::runtime::owner_types::Layer::id)
    }
    fn debug_layer(&self, id: i32) -> &crate::runtime::owner_types::Layer {
        self.state
            .layers
            .LayerById(id)
            .expect("source live debug layer")
    }
    fn hud_mut(&mut self, id: i32) -> Option<&mut dyn DebugRectHud> {
        self.state
            .layers
            .LayerByIdMut(id)
            .expect("source live HUD layer")
            .AsDebugRectHud()
    }
    fn have_scroll_event_handlers(&self) -> bool {
        self.state.have_scroll_event_handlers
    }
    fn GetDamageRect(&self, surface: &RenderSurfaceImpl) -> Rect {
        surface.GetDamageRect()
    }
}
