//! Live layer/HUD/resource reads for canonical DebugRectHistory.
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Size;
use crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
use crate::cc::{
    base::region::Region, input::touch_action::TouchAction,
    layers::render_surface_impl::RenderSurfaceImpl,
};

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
    fn ScreenSpaceTransform(&self, trees: &PropertyTreesFor) -> layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>;
    fn ClearWebVitalsDebugRects(&mut self);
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
    /// The resident most-derived LayerImpl; the history reads it directly.
    fn debug_layer(&self, id: Self::Layer) -> &crate::runtime::layer::CompositorLayer;
    fn hud_mut(&mut self, id: Self::Layer) -> Option<&mut dyn DebugRectHud>;
    fn have_scroll_event_handlers(&self) -> bool;
    fn GetDamageRect(&self, surface: &RenderSurfaceImpl) -> Rect;
}

/// Accurate optional projection of the source HUD subtype. A layer with no
/// HUD owner returns None; no surrogate layer supplies fabricated HUD state.
pub trait DebugRectHudProjection {
    fn AsDebugRectHud(&mut self) -> Option<&mut dyn DebugRectHud>;
}
