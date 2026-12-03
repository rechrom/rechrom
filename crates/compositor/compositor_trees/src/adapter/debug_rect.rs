//! Live layer/HUD/resource reads for canonical DebugRectHistory.
use super::{geometry::{Rect, Size}, layer_tree_impl::PropertyTreesFor};
use crate::cc::{
    base::region::Region, input::touch_action::TouchAction,
    layers::render_surface_impl::RenderSurfaceImpl,
};
use crate::runtime::owner_types as cc_types;
// Source dependency: cc/layers/heads_up_display_layer.h:20-24,27-31.
#[derive(Clone, Copy, Debug)]
pub enum WebVitalMetricType {
    kLayoutShift,
    kInteractionContentfulPaint,
    kNavigationContentfulPaint,
}
#[derive(Clone, Copy, Debug)]
pub struct WebVitalsDebugRect {
    pub r#type: WebVitalMetricType,
    pub rect: Rect,
}
// Kept: cc::HeadsUpDisplayLayerImpl is a LayerImpl subclass
// (cc/layers/heads_up_display_layer_impl.h); the HUD subtype is not yet a
// CompositorLayer variant, so the projection below returns None.
pub trait DebugRectHud {
    fn WebVitalsDebugRects(&self) -> &[WebVitalsDebugRect];
    fn ScreenSpaceTransform(&self, trees: &PropertyTreesFor) -> cc_types::Transform;
    fn ClearWebVitalsDebugRects(&mut self);
}
// C2: one impl (CompositorLayer, runtime/debug.rs); the history can call the
// concrete LayerImpl reads directly once DebugRectContext is folded in.
pub trait DebugRectLayer {
    fn GetInvalidationRegionForDebugging(&self) -> Region<cc_types::RegionBackend>;
    fn draws_content(&self) -> bool;
    fn ScreenSpaceTransform(&self, trees: &PropertyTreesFor) -> cc_types::Transform;
    fn LayerPropertyChanged(&self, trees: &PropertyTreesFor) -> bool;
    fn bounds(&self, trees: &PropertyTreesFor) -> Size;
    fn touch_action_region(
        &self,
    ) -> impl Iterator<Item = (TouchAction, &Region<cc_types::RegionBackend>)>;
    fn wheel_event_handler_region(&self) -> &Region<cc_types::RegionBackend>;
    fn main_thread_scroll_hit_test_region(&self) -> &Region<cc_types::RegionBackend>;
}
// Only live fields consumed by DebugRectHistory. Drawing and feature services
// are deliberately absent; the history algorithm only reads layers/surfaces
// and exclusively clears the resident HUD web-vitals vector.
// C2: one impl (runtime/debug.rs DebugContext).
pub trait DebugRectContext: Sized {
    type Layer: Copy + Eq;
    type Layers<'a>: Iterator<Item = Self::Layer>
    where
        Self: 'a;
    fn layers(&self) -> Self::Layers<'_>;
    type DebugLayer: DebugRectLayer;
    fn debug_layer(&self, id: Self::Layer) -> &Self::DebugLayer;
    fn hud_mut(&mut self, id: Self::Layer) -> Option<&mut dyn DebugRectHud>;
    fn have_scroll_event_handlers(&self) -> bool;
    fn GetDamageRect(&self, surface: &RenderSurfaceImpl) -> Rect;
}

/// Accurate optional projection of the source HUD subtype. A layer with no
/// HUD owner returns None; no surrogate layer supplies fabricated HUD state.
pub trait DebugRectHudProjection {
    fn AsDebugRectHud(&mut self) -> Option<&mut dyn DebugRectHud>;
}
