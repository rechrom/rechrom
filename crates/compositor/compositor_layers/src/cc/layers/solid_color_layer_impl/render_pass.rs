//! Exact native Viz owned-output access used by solid-color quad emission.
#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use crate::cc::layers::layer_impl::context::LayerImplRenderPass;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::layer_impl::layer_tree_impl::ResourceId;
// Kept: extension methods on viz_common::CompositorRenderPass, a foreign type
// (implemented in runtime/frame.rs); the Viz quad output of cc's layers.
pub trait SolidColorRenderPass: LayerImplRenderPass {
    fn CreateAndAppendSharedQuadState(&mut self) -> crate::runtime::frame::SharedQuadStateHandle;
    fn SharedQuadState(&self, state: crate::runtime::frame::SharedQuadStateHandle) -> &crate::runtime::frame::SharedQuadState<layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>>;
    fn SharedQuadStateMutable(
        &mut self,
        state: crate::runtime::frame::SharedQuadStateHandle,
    ) -> &mut crate::runtime::frame::SharedQuadState<layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>>;
    fn CreateAndAppendSolidColorDrawQuad(&mut self) -> crate::runtime::frame::DrawQuadHandle;
    fn SolidColorDrawQuadSetNew(
        &mut self,
        quad: crate::runtime::frame::DrawQuadHandle,
        state: crate::runtime::frame::SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        color: Color4f,
        force_anti_aliasing_off: bool,
    );
    fn AppendScrollbarTextureQuad(
        &mut self,
        state: crate::runtime::frame::SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        resource: ResourceId,
        tex_coord_rect: RectF,
        background: Color4f,
    );
}
