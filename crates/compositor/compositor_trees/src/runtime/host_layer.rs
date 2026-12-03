//! Source virtual dispatch on the actual resident most-derived layer. Tree
//! queries explicitly borrow this call's property trees; no layer view is owned.
use crate::runtime::owner_types as cc_types;
#[allow(unused_imports)]
use crate::runtime::owner_types::traits::*;
use super::layer::CompositorLayer;
use crate::{
    adapter::{
        layer_impl::LayerImplOwner,
        layer_tree_host_impl::ContentColorUsage,
        layer_tree_impl::PropertyTreesFor,
    },
    cc::base::region::Region,
};

impl
    crate::adapter::layer_tree_host_impl::HostImplHitTestLayer for CompositorLayer
{
    fn draws_content(&self) -> bool {
        self.impl_base().draws_content()
    }
    fn AsHitTestSurfaceLayer(
        &self,
    ) -> Option<&dyn crate::adapter::layer_tree_host_impl::HostHitTestSurfaceLayer> {
        // This enum's actual subtype family contains no SurfaceLayerImpl.
        // A future real Surface variant must project its resident owner here.
        None
    }
    fn is_clipped(&self) -> bool {
        self.impl_base().is_clipped()
    }
}
impl crate::adapter::layer_tree_host_impl::HostTile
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
    crate::adapter::layer_tree_host_impl::HostDisplayTileTiling
    for crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState
{
    fn raster_translation(&self) -> &crate::adapter::geometry::Vector2dF {
        crate::adapter::geometry::AxisTransform2d::translation(self.raster_transform())
    }
    fn raster_scale(&self) -> &crate::adapter::geometry::Vector2dF {
        crate::adapter::geometry::AxisTransform2d::scale(self.raster_transform())
    }
    fn tile_size(&self) -> crate::adapter::geometry::Size {
        crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState::tile_size(self)
    }
    fn tiling_rect(&self) -> &crate::adapter::geometry::Rect {
        crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState::tiling_rect(self)
    }
}
