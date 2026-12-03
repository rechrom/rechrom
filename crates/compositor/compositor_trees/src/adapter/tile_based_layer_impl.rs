//! Exact external Viz storage and tracing values consumed by tile quads.
//! Tile selection, visibility, checkerboard and scale tracking stay canonical.
use crate::runtime::owner_types as cc_types;
#[allow(unused_imports)]
use crate::runtime::owner_types::traits::*;
use super::{
    geometry::{Rect, RectF},
    layer_impl::LayerImplSharedQuadState,
    layer_tree_impl::{Color4f, ResourceId},
    solid_color_layer_impl::SolidColorRenderPass,
};
pub trait TileBasedSharedQuadState<T>: LayerImplSharedQuadState<T> {
    fn quad_to_target_transform(&self) -> &T;
    fn quad_to_target_transform_mut(&mut self) -> &mut T;
    fn quad_layer_rect(&self) -> Rect;
    fn set_quad_layer_rect(&mut self, rect: Rect);
    fn visible_quad_layer_rect(&self) -> Rect;
    fn set_visible_quad_layer_rect(&mut self, rect: Rect);
    fn clip_rect(&self) -> Option<Rect>;
    fn set_clip_rect(&mut self, rect: Option<Rect>);
}
pub trait TileBasedRenderPass: SolidColorRenderPass {
    fn DrawQuad(&self, quad: cc_types::DrawQuadHandle) -> &cc_types::DrawQuad;
    fn CreateAndAppendDebugBorderDrawQuad(&mut self) -> cc_types::DrawQuadHandle;
    fn DebugBorderDrawQuadSetNew(
        &mut self,
        quad: cc_types::DrawQuadHandle,
        state: cc_types::SharedQuadStateHandle,
        geometry: Rect,
        visible: Rect,
        color: Color4f,
        width: f32,
    );
    fn CreateAndAppendTileDrawQuad(&mut self) -> cc_types::DrawQuadHandle;
    fn TileDrawQuadSetNew(
        &mut self,
        quad: cc_types::DrawQuadHandle,
        state: cc_types::SharedQuadStateHandle,
        geometry: Rect,
        visible: Rect,
        needs_blending: bool,
        resource: ResourceId,
        texture: RectF,
        nearest_neighbor: bool,
        force_anti_aliasing_off: bool,
    );
}
/// Synchronous trace sink; no layer, tree or tile state is retained.
pub trait TileBasedTrace {
    fn CheckerboardTrace(&self, missing_tile_count: i32);
}

/// Per-call context family. It lends the same actual tree/services only at a
/// base call site; derived hooks receive that original context unchanged.
pub trait TileBasedLayerContext {
    fn BaseContext(&mut self) -> super::layer_impl::LayerImplContext<'_>;
}
impl TileBasedLayerContext
    for super::layer_impl::LayerImplContext<'_>
{
    fn BaseContext(&mut self) -> super::layer_impl::LayerImplContext<'_> {
        super::layer_impl::LayerImplContext {
            tree: self.tree,
            services: self.services,
        }
    }
}
