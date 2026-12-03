//! The facet traits method calls on the concrete LayerTreeImpl and LayerImpl
//! owners need in scope. Underscore imports only: no names are introduced, so
//! glob-importing this module cannot shadow types.
pub use compositor_layers::cc::layers::layer_impl::context::LayerImplDeletionTrace as _;
pub use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner as _;
pub use compositor_layers::cc::layers::layer_impl::context::LayerImplPushContext as _;
pub use compositor_layers::cc::layers::layer_impl::context::LayerImplTraceValue as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeCommitState as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerContext as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerStorage as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeMutatorHost as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreePictureLayer as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeRemainingStorage as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeRenderSurface as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbar as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarGeometry as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeSelectionBound as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeSourceContext as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeUIResourceRequest as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeUnsafeCommitState as _;
pub use crate::cc::trees::layer_tree_impl::services::LayerTreeViewTransitionRequest as _;
pub use crate::cc::trees::layer_tree_impl::services::SwapPromise as _;
pub use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle as _;
pub use compositor_layers::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass as _;
pub use compositor_layers::cc::layers::surface_layer_impl::render_pass::SurfaceRenderPass as _;
pub use compositor_layers::cc::layers::tile_based_layer_impl::render_pass::TileBasedLayerContext as _;
pub use compositor_layers::cc::trees::draw_property_utils::draw_property::DrawFilters as _;
pub use compositor_animation::paint_worklet::PaintWorkletInput as _;
pub use layerize_commit::property_tree_services::PropertyTreeRenderSurface as _;
pub use compositor_input::scrollbar_controller_boundary::ScrollbarTransform as _;
pub use compositor_tile::picture_layer_tiling_types::TilingRasterSource as _;
pub use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplOwner as _;
pub use compositor_tree::region_backend::SkRegionBackend as _;
