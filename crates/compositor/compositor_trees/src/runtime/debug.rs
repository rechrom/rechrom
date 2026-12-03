//! The diagnostic source walk borrows the actual layer table. Its tree queries
//! receive the caller's property trees and HUD access is a real subtype projection.
use super::{draw::LayerIds, layer::CompositorLayer};
use crate::cc::trees::debug_rect_history::debug_rect::DebugRectContext;
use crate::cc::trees::debug_rect_history::debug_rect::DebugRectHud;
use crate::cc::trees::debug_rect_history::debug_rect::DebugRectHudProjection;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Size;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::trees::layer_tree_host_impl::services::HostDebugDrawState;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
use crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
use crate::cc::base::region::Region;
use crate::cc::input::touch_action::TouchAction;
use crate::cc::layers::render_surface_impl::RenderSurfaceImpl;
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
    fn layers(&self) -> Self::Layers<'_> {
        crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList::iter(self.state.layers).map(crate::runtime::layer::CompositorLayer::id)
    }
    fn debug_layer(&self, id: i32) -> &crate::runtime::layer::CompositorLayer {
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
