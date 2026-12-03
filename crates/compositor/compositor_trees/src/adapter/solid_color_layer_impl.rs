//! Exact native Viz owned-output access used by solid-color quad emission.
use crate::runtime::owner_types as cc_types;
#[allow(unused_imports)]
use crate::runtime::owner_types::traits::*;
use super::{
    geometry::{Rect, RectF},
    layer_impl::LayerImplRenderPass,
    layer_tree_impl::{Color4f, ResourceId},
};
// Kept: extension methods on viz_common::CompositorRenderPass, a foreign type
// (implemented in runtime/frame.rs); the Viz quad output of cc's layers.
pub trait SolidColorRenderPass: LayerImplRenderPass {
    fn CreateAndAppendSharedQuadState(&mut self) -> cc_types::SharedQuadStateHandle;
    fn SharedQuadState(&self, state: cc_types::SharedQuadStateHandle) -> &cc_types::SharedQuadState;
    fn SharedQuadStateMutable(
        &mut self,
        state: cc_types::SharedQuadStateHandle,
    ) -> &mut cc_types::SharedQuadState;
    fn CreateAndAppendSolidColorDrawQuad(&mut self) -> cc_types::DrawQuadHandle;
    fn SolidColorDrawQuadSetNew(
        &mut self,
        quad: cc_types::DrawQuadHandle,
        state: cc_types::SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        color: Color4f,
        force_anti_aliasing_off: bool,
    );
    fn AppendScrollbarTextureQuad(
        &mut self,
        state: cc_types::SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        resource: ResourceId,
        tex_coord_rect: RectF,
        background: Color4f,
    );
}
