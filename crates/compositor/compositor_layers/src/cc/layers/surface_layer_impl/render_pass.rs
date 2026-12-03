//! Typed Viz boundary used by cc::SurfaceLayerImpl. The resident layer owns
//! only Chromium's SurfaceRange and embedding flags; Surface lifetime and
//! resolution remain in the viz package.
#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::Rect;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass;

// Kept: extension method on viz_common::CompositorRenderPass (foreign type).
pub trait SurfaceRenderPass: SolidColorRenderPass {
    fn AppendSurfaceDrawQuad(
        &mut self,
        state: crate::runtime::frame::SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        range: &compositor_values::surface_id::SurfaceRange,
        background_color: Color4f,
        stretch_content_to_fill_bounds: bool,
        is_reflection: bool,
        allow_merge: bool,
    );
}
