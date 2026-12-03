//! Resident external values consumed by PrioritizedTile. Raster source and paint
//! worklet records remain owned by their existing packages/tiling owner.
use crate::{
    picture_layer_tiling::PictureLayerTiling,
    picture_layer_tiling_types::{PictureLayerTilingQueries, WithTilingClient},
    prioritized_tile::PrioritizedTile,
    tile::Tile,
};
use std::sync::Arc;
pub use compositor_values::prioritized_tile::ScrollOffsetMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterSourceTraceId(pub usize);

// Source: cc/tiles/prioritized_tile.h:33-42,54. The native Tile* and
// PictureLayerTiling* members are typed identities; each accessor resolves
// them against the live tiling queries for this one call.
impl PrioritizedTile {
    pub fn tile<'c>(
        &self,
        context: &'c (impl PictureLayerTilingQueries + ?Sized),
    ) -> Option<&'c Tile> {
        self.tile_id().map(|id| context.TileById(id))
    }
    pub fn raster_source<'c>(
        &self,
        context: &'c (impl PictureLayerTilingQueries + ?Sized),
    ) -> &'c Option<Arc<crate::tile_types::RasterSource>> {
        context
            .TilingById(self.source_tiling_id().expect("source nonnull tiling"))
            .raster_source()
    }
    // Source: cc/tiles/prioritized_tile.h:37-39.
    pub fn GetPaintWorkletRecords<'c>(
        &self,
        context: &'c (impl PictureLayerTilingQueries + ?Sized),
    ) -> &'c crate::tile_types::PaintWorkletRecordMap {
        let tiling = context.TilingById(self.source_tiling_id().expect("source nonnull tiling"));
        context.PaintWorkletRecordsForClient(tiling.client())
    }
    // Source: cc/tiles/prioritized_tile.h:40-42.
    pub fn GetRasterInducingScrollOffsets(
        &self,
        context: &(impl PictureLayerTilingQueries + ?Sized),
    ) -> ScrollOffsetMap {
        let tiling = context.TilingById(self.source_tiling_id().expect("source nonnull tiling"));
        WithTilingClient(context, tiling.client(), |client| {
            client.GetRasterInducingScrollOffsets()
        })
    }
    pub fn source_tiling<'c>(
        &self,
        context: &'c (impl PictureLayerTilingQueries + ?Sized),
    ) -> Option<&'c PictureLayerTiling> {
        self.source_tiling_id().map(|id| context.TilingById(id))
    }
}
