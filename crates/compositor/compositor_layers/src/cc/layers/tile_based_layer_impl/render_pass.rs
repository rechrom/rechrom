//! Exact external Viz storage and tracing values consumed by tile quads.
//! Tile selection, visibility, checkerboard and scale tracking stay canonical.
#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use crate::cc::layers::layer_impl::context::LayerImplSharedQuadState;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::layer_impl::layer_tree_impl::ResourceId;
use crate::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass;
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
    fn DrawQuad(&self, quad: crate::runtime::frame::DrawQuadHandle) -> &crate::runtime::frame::DrawQuad<layerize_commit::paint::ContentDisplayItemList<layerize_commit::skia_region::SkRegion>>;
    fn CreateAndAppendDebugBorderDrawQuad(&mut self) -> crate::runtime::frame::DrawQuadHandle;
    fn DebugBorderDrawQuadSetNew(
        &mut self,
        quad: crate::runtime::frame::DrawQuadHandle,
        state: crate::runtime::frame::SharedQuadStateHandle,
        geometry: Rect,
        visible: Rect,
        color: Color4f,
        width: f32,
    );
    fn CreateAndAppendTileDrawQuad(&mut self) -> crate::runtime::frame::DrawQuadHandle;
    fn TileDrawQuadSetNew(
        &mut self,
        quad: crate::runtime::frame::DrawQuadHandle,
        state: crate::runtime::frame::SharedQuadStateHandle,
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
    fn BaseContext(&mut self) -> crate::cc::layers::layer_impl::context::LayerImplContext<'_>;
}
impl TileBasedLayerContext
    for crate::cc::layers::layer_impl::context::LayerImplContext<'_>
{
    fn BaseContext(&mut self) -> crate::cc::layers::layer_impl::context::LayerImplContext<'_> {
        crate::cc::layers::layer_impl::context::LayerImplContext {
            tree: self.tree,
            services: self.services,
        }
    }
}
