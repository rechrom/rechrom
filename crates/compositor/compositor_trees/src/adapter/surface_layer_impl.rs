//! Typed Viz boundary used by cc::SurfaceLayerImpl. The resident layer owns
//! only Chromium's SurfaceRange and embedding flags; Surface lifetime and
//! resolution remain in the viz package.
use crate::runtime::owner_types as cc_types;
#[allow(unused_imports)]
use crate::runtime::owner_types::traits::*;
use super::{
    geometry::Rect,
    layer_tree_impl::Color4f,
    solid_color_layer_impl::SolidColorRenderPass,
};

// Kept: extension method on viz_common::CompositorRenderPass (foreign type).
pub trait SurfaceRenderPass: SolidColorRenderPass {
    fn AppendSurfaceDrawQuad(
        &mut self,
        state: cc_types::SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        range: &cc_types::SurfaceRange,
        background_color: Color4f,
        stretch_content_to_fill_bounds: bool,
        is_reflection: bool,
        allow_merge: bool,
    );
}
