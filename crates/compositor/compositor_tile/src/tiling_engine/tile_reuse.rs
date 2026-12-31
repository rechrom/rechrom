//! Read-only decisions for cc::PictureLayerTiling. The resident tiling owns
//! creation, removal, partial raster bookkeeping and moves during activation.
use crate::{
    picture_layer_tiling::{PictureLayerTiling, PictureLayerTilingState},
    picture_layer_tiling_types::{PictureLayerTilingQueries, WithTilingClient},
    tile::CreateInfo,
    tile_index::TileIndex,
    tile_types::RasterTransform,
    tiling_data::Iterator as DataIterator,
};
use compositor_tree::{geometry::Rect, region::Region};
use std::collections::BTreeMap;

/// The layer region is borrowed. Only the rectangles being visited are
/// transformed into this resolution's content coordinates.
pub struct TileInvalidation<'a> {
    pub tiling: &'a PictureLayerTilingState,
    pub region: &'a Region,
}

impl TileInvalidation<'_> {
    pub fn ContentRects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.region
            .into_iter()
            .map(|rect| self.tiling.EnclosingContentsRectFromLayerRect(rect))
    }
}

/// One entry per affected tile, consumed in index order before the next update.
pub type InvalidatedTiles = BTreeMap<TileIndex, Rect>;

// Kept: cc::PictureLayerTiling::RemoveTilesInRegion, ShouldCreateTileAt and CreateMissingTilesInLiveTilesRect (cc/tiles/picture_layer_tiling.cc:97-136,283-328,344-405).
pub trait ITileInvalidationEngine {
    /// Keep the full damage of each contributing rectangle, including borders.
    fn InvalidatedTiles(&self, damage: TileInvalidation<'_>) -> InvalidatedTiles;
    /// Reuse only needs to know if there is a first intersection.
    fn Intersects(&self, damage: TileInvalidation<'_>, tile: Rect) -> bool;
    /// Partial raster needs the union of all intersections with the new tile.
    fn InvalidatedContentRect(&self, damage: TileInvalidation<'_>, tile: Rect) -> Rect;
}

pub struct TileInvalidationEngine;

impl ITileInvalidationEngine for TileInvalidationEngine {
    // Source: cc/tiles/picture_layer_tiling.cc:283-328.
    fn InvalidatedTiles(&self, damage: TileInvalidation<'_>) -> InvalidatedTiles {
        let mut tiles = InvalidatedTiles::new();
        let eventually = damage.tiling.current_eventually_rect();
        if eventually.IsEmpty() {
            return tiles;
        }
        let data = damage.tiling.tiling_data();
        let expanded = data.ExpandRectToTileBounds(eventually);
        for rect in damage.ContentRects() {
            let mut coverage = rect;
            coverage.Intersect(expanded);
            if coverage.IsEmpty() {
                continue;
            }
            let mut iter = DataIterator::new(data, &coverage, true);
            while iter.IsValid() {
                tiles
                    .entry(TileIndex::from(iter.index()))
                    .or_default()
                    .Union(rect);
                iter.Advance();
            }
        }
        tiles
    }

    fn Intersects(&self, damage: TileInvalidation<'_>, tile: Rect) -> bool {
        damage.ContentRects().any(|rect| rect.Intersects(tile))
    }

    fn InvalidatedContentRect(&self, damage: TileInvalidation<'_>, tile: Rect) -> Rect {
        let mut invalidated = Rect::default();
        for mut rect in damage.ContentRects() {
            rect.Intersect(tile);
            invalidated.Union(rect);
        }
        invalidated
    }
}

/// Only pending tiles with an active twin can defer creation. The invalidation
/// query stays lazy so incompatible grids and sources need no region lookup.
pub struct TileReuseContext<'a> {
    pub pending: &'a PictureLayerTilingState,
    pub active: &'a PictureLayerTiling,
    pub candidate: &'a CreateInfo<RasterTransform>,
    pub(crate) queries: &'a dyn PictureLayerTilingQueries,
    pub(crate) invalidation: &'a dyn ITileInvalidationEngine,
}

impl TileReuseContext<'_> {
    pub fn IntersectsInvalidation(&self) -> bool {
        let id = WithTilingClient(self.queries, self.pending.client(), |client| {
            client.GetPendingInvalidation(self.queries)
        })
        .expect("source nonnull pending invalidation");
        self.invalidation.Intersects(
            TileInvalidation {
                tiling: self.pending,
                region: self.queries.PendingInvalidationById(id),
            },
            self.candidate.content_rect,
        )
    }
}

// Kept: cc::PictureLayerTiling::ShouldCreateTileAt (cc/tiles/picture_layer_tiling.cc:344-405).
pub trait ITileReuseEngine {
    /// A false result leaves the active slot in place during activation.
    fn ShouldCreateTileAt(&self, input: TileReuseContext<'_>) -> bool;
}

pub struct TileReuseEngine;

impl ITileReuseEngine for TileReuseEngine {
    fn ShouldCreateTileAt(&self, input: TileReuseContext<'_>) -> bool {
        let pending = input.pending;
        let active = input.active;
        let info = input.candidate;
        if !pending.TilingMatchesTileIndices(active)
            || pending.can_use_lcd_text() != active.can_use_lcd_text()
            || pending.raster_transform() != active.raster_transform()
            || !active.source().IntersectsRect(info.enclosing_layer_rect)
            || input.IntersectsInvalidation()
        {
            return true;
        }
        active
            .TileAt(info.tiling_i_index, info.tiling_j_index)
            .is_none()
            && pending.current_visible_rect().Intersects(info.content_rect)
    }
}
