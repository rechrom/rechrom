//! Typed Viz boundary used by cc::SurfaceLayerImpl. The resident layer owns
//! only Chromium's SurfaceRange and embedding flags; Surface lifetime and
//! resolution remain in the viz package.
#[allow(unused_imports)]
use crate::traits::*;
use super::{
    geometry::Rect,
    layer_tree_impl::Color4f,
    solid_color_layer_impl::SolidColorRenderPass,
};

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
