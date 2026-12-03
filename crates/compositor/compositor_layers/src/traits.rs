//! The facet traits method calls on the concrete LayerImpl owners need in
//! scope. Underscore imports only: no names are introduced, so glob-importing
//! this module cannot shadow types.
pub use crate::cc::layers::layer_impl::context::LayerImplDeletionTrace as _;
pub use crate::cc::layers::layer_impl::context::LayerImplDrawQuad as _;
pub use crate::cc::layers::layer_impl::context::LayerImplNodeId as _;
pub use crate::cc::layers::layer_impl::context::LayerImplOwner as _;
pub use crate::cc::layers::layer_impl::context::LayerImplPushContext as _;
pub use crate::cc::layers::layer_impl::context::LayerImplRenderPass as _;
pub use crate::cc::layers::layer_impl::context::LayerImplSharedQuadState as _;
pub use crate::cc::layers::layer_impl::context::LayerImplTraceValue as _;
pub use crate::cc::layers::layer_impl::context::LayerImplTransform as _;
pub use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeLayerContext as _;
pub use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreePictureContext as _;
pub use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeScrollbarGeometry as _;
pub use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeSourceContext as _;
pub use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeSurfaceTransform as _;
pub use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeTransform as _;
pub use crate::cc::layers::picture_layer_impl::context::PictureDiscardableImageMap as _;
pub use crate::cc::layers::picture_layer_impl::context::PictureDisplayItemList as _;
pub use crate::cc::layers::picture_layer_impl::context::PictureDisplayItemListFor as _;
pub use crate::cc::layers::picture_layer_impl::context::PicturePaintWorkletInput as _;
pub use crate::cc::layers::picture_layer_impl::context::PictureRasterSource as _;
pub use crate::cc::layers::picture_layer_impl::context::PictureRenderPass as _;
pub use crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle as _;
pub use crate::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass as _;
pub use crate::cc::layers::surface_layer_impl::render_pass::SurfaceRenderPass as _;
pub use crate::cc::layers::tile_based_layer_impl::render_pass::TileBasedLayerContext as _;
pub use crate::cc::layers::tile_based_layer_impl::render_pass::TileBasedRenderPass as _;
pub use crate::cc::layers::tile_based_layer_impl::render_pass::TileBasedSharedQuadState as _;
pub use crate::cc::trees::draw_property_utils::draw_property::DrawFilters as _;
pub use crate::cc::trees::draw_property_utils::draw_property::DrawTransform as _;
pub use compositor_animation::paint_worklet::PaintWorkletInput as _;
pub use layerize_commit::property_tree_services::PropertyTreeRenderSurface as _;
pub use compositor_input::scrollbar_controller_boundary::ScrollbarTransform as _;
pub use compositor_tile::picture_layer_tiling_types::TilingRasterSource as _;
pub use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplOwner as _;
pub use compositor_tree::region_backend::SkRegionBackend as _;
