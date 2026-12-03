//! The tile-based layer's per-call context and trace sink. Quads are appended
//! through the inherent viz_common CompositorRenderPass methods.
#[allow(unused_imports)]
use crate::traits::*;
/// Synchronous trace sink; no layer, tree or tile state is retained.
pub trait TileBasedTrace {
    fn CheckerboardTrace(&self, missing_tile_count: i32);
}

/// Per-call context family. It lends the same actual tree/services only at a
/// base call site; derived hooks receive that original context unchanged.
// Kept: two impls (LayerImplContext, PictureLayerImplContext), the
// TileBasedLayerImpl base over its derived layer contexts.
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
