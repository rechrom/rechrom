//! The facet traits method calls on the concrete LayerImpl owners need in
//! scope. Underscore imports only: no names are introduced, so glob-importing
//! this module cannot shadow types.
pub use crate::adapter::layer_impl::{
    LayerImplDeletionTrace as _, LayerImplDrawQuad as _, LayerImplNodeId as _,
    LayerImplOwner as _, LayerImplPushContext as _, LayerImplRenderPass as _,
    LayerImplSharedQuadState as _, LayerImplTraceValue as _, LayerImplTransform as _,
};
pub use crate::adapter::layer_tree_impl::{
    LayerTreeLayerContext as _, LayerTreePictureContext as _, LayerTreeScrollbarGeometry as _,
    LayerTreeSourceContext as _, LayerTreeSurfaceTransform as _, LayerTreeTransform as _,
};
pub use crate::adapter::picture_layer_impl::{
    PictureDiscardableImageMap as _, PictureDisplayItemList as _,
    PictureDisplayItemListFor as _, PicturePaintWorkletInput as _, PictureRasterSource as _,
    PictureRenderPass as _,
};
pub use crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryStyle as _;
pub use crate::adapter::solid_color_layer_impl::SolidColorRenderPass as _;
pub use crate::adapter::surface_layer_impl::SurfaceRenderPass as _;
pub use crate::adapter::tile_based_layer_impl::{
    TileBasedLayerContext as _, TileBasedRenderPass as _, TileBasedSharedQuadState as _,
};
pub use crate::adapter::{
    draw_property::{DrawFilters as _, DrawTransform as _},
    occlusion::OcclusionTransform as _,
    paint_worklet::PaintWorkletInput as _,
    property_tree::PropertyTreeRenderSurface as _,
    scrollbar::ScrollbarTransform as _,
};
pub use compositor_tile::picture_layer_tiling_types::TilingRasterSource as _;
pub use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplOwner as _;
pub use compositor_tree::region_backend::SkRegionBackend as _;
