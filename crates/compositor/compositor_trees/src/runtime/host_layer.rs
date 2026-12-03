//! Source virtual dispatch on the actual resident most-derived layer. Tree
//! queries explicitly borrow this call's property trees; no layer view is owned.

#[allow(unused_imports)]
use crate::traits::*;
use super::layer::CompositorLayer;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage;
use crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
use crate::cc::base::region::Region;

impl
    crate::cc::trees::layer_tree_host_impl::services::HostImplHitTestLayer for CompositorLayer
{
    fn draws_content(&self) -> bool {
        self.impl_base().draws_content()
    }
    fn AsHitTestSurfaceLayer(
        &self,
    ) -> Option<&dyn crate::cc::trees::layer_tree_host_impl::services::HostHitTestSurfaceLayer> {
        // This enum's actual subtype family contains no SurfaceLayerImpl.
        // A future real Surface variant must project its resident owner here.
        None
    }
    fn is_clipped(&self) -> bool {
        self.impl_base().is_clipped()
    }
}
impl crate::cc::trees::layer_tree_host_impl::services::HostTile
    for crate::cc::tiles::tile::Tile
{
    fn tiling_id(&self) -> Option<compositor_tile::tile_types::PictureLayerTilingId> {
        self.tiling()
    }
    fn layer_id(&self) -> i32 {
        crate::cc::tiles::tile::Tile::layer_id(self)
    }
    fn required_for_draw(&self) -> bool {
        crate::cc::tiles::tile::Tile::required_for_draw(self)
    }
}

impl
    crate::cc::trees::layer_tree_host_impl::services::HostDisplayTileTiling
    for crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState
{
    fn raster_translation(&self) -> &layerize_commit::geometry::Vector2dF {
        layerize_commit::geometry::AxisTransform2d::translation(self.raster_transform())
    }
    fn raster_scale(&self) -> &layerize_commit::geometry::Vector2dF {
        layerize_commit::geometry::AxisTransform2d::scale(self.raster_transform())
    }
    fn tile_size(&self) -> layerize_commit::geometry::Size {
        crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState::tile_size(self)
    }
    fn tiling_rect(&self) -> &layerize_commit::geometry::Rect {
        crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState::tiling_rect(self)
    }
}
