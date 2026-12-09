//! The diagnostic source walk borrows the actual layer table. Its tree queries
//! receive the caller's property trees and HUD access is a real subtype projection.
use super::{draw::LayerIds, layer::CompositorLayer};
use crate::cc::trees::debug_rect_history::debug_rect::HeadsUpDisplayLayerImpl;
use layerize_commit::geometry::Rect;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::trees::layer_tree_host_impl::services::HostDebugDrawState;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
use crate::cc::layers::render_surface_impl::RenderSurfaceImpl;
/// Only live fields consumed by DebugRectHistory. Drawing and feature services
/// are deliberately absent; the history algorithm only reads layers/surfaces
/// and exclusively clears the resident HUD web-vitals vector.
pub struct DebugContext<'a> {
    state: HostDebugDrawState<'a>,
}
impl<'a> DebugContext<'a> {
    pub fn new(state: HostDebugDrawState<'a>) -> Self {
        Self { state }
    }
}
impl DebugContext<'_> {
    pub fn layers(&self) -> LayerIds<'_> {
        crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList::iter(self.state.layers).map(crate::runtime::layer::CompositorLayer::id)
    }
    /// The resident most-derived LayerImpl; the history reads it directly.
    pub fn debug_layer(&self, id: i32) -> &CompositorLayer {
        self.state
            .layers
            .LayerById(id)
            .expect("source live debug layer")
    }
    pub fn hud_mut(&mut self, id: i32) -> Option<&mut HeadsUpDisplayLayerImpl> {
        self.state
            .layers
            .LayerByIdMut(id)
            .expect("source live HUD layer")
            .AsHeadsUpDisplayLayerMut()
    }
    pub fn have_scroll_event_handlers(&self) -> bool {
        self.state.have_scroll_event_handlers
    }
    pub fn GetDamageRect(&self, surface: &RenderSurfaceImpl) -> Rect {
        surface.GetDamageRect()
    }
}
