//! Per-tile priority and decode decisions. Queue traversal owns the order
//! of regions. A region already visited by an iterator is a classification
//! hint, independent of the priority bin assigned to the tile.
use super::{
    visibility::{TileTwin, TileVisibility},
    PictureLayerTilingQueries, PictureLayerTilingState, PriorityBin, PriorityRectType, Rect,
    SelectedTile, Tile, TilePriority, WhichTree, WithTilingClient,
};

/// The same live candidate is available during queue filtering and ranking.
/// Queries for the pending viewport and the opposite tiling are lazy.
pub struct TileRankingContext<'a> {
    pub candidate: TileVisibility<'a>,
    pub(super) queries: &'a dyn PictureLayerTilingQueries,
}

impl<'a> TileRankingContext<'a> {
    pub(super) fn new(
        tiling: &'a PictureLayerTilingState,
        tile: &'a Tile,
        queries: &'a dyn PictureLayerTilingQueries,
    ) -> Self {
        Self {
            candidate: TileVisibility::new(tiling, tile, None),
            queries,
        }
    }

    pub fn HasValidTilePriorities(&self) -> bool {
        WithTilingClient(self.queries, self.candidate.tiling.client(), |client| {
            client.HasValidTilePriorities()
        })
    }

    pub fn PendingVisibleRect(&self) -> Rect {
        self.candidate.tiling.pending_visible_rect(self.queries)
    }

    pub fn Twin(&self) -> Option<TileTwin<'_>> {
        let state = self.candidate.tiling;
        let tile = self.candidate.tile;
        let twin = state.Twin(self.queries, SelectedTile { state, tile })?;
        Some(TileTwin { twin, tile })
    }

    pub fn content_to_screen_scale(&self) -> f32 {
        self.candidate.tiling.current_content_to_screen_scale_
    }

    pub fn min_preraster_distance(&self) -> f32 {
        self.candidate.tiling.min_preraster_distance_
    }

    pub fn max_preraster_distance(&self) -> f32 {
        self.candidate.tiling.max_preraster_distance_
    }

    pub fn max_skewport_extent(&self) -> f32 {
        self.candidate.tiling.max_skewport_extent_in_screen_space_
    }
}

// Kept: cc::PictureLayerTiling::ComputePriorityRectTypeForTile and ComputePriorityForTile (cc/tiles/picture_layer_tiling.cc:768-829).
pub trait ITileRankingEngine {
    /// Preserve visible membership for the activation and draw checks.
    fn ClassifyTile(
        &self,
        input: &TileRankingContext<'_>,
        phase: Option<PriorityRectType>,
    ) -> PriorityRectType;

    /// Required tiles with valid priorities must remain in the NOW bin.
    fn ComputePriority(
        &self,
        input: &TileRankingContext<'_>,
        kind: PriorityRectType,
        occluded: bool,
    ) -> TilePriority;
}

pub struct TileRankingEngine;

impl ITileRankingEngine for TileRankingEngine {
    // Source: cc/tiles/picture_layer_tiling.cc:809-829.
    fn ClassifyTile(
        &self,
        input: &TileRankingContext<'_>,
        phase: Option<PriorityRectType>,
    ) -> PriorityRectType {
        if let Some(kind) = phase {
            debug_assert_eq!(self.ClassifyTile(input, None), kind);
            return kind;
        }
        let tiling = input.candidate.tiling;
        let bounds = input.candidate.bounds();
        if tiling.current_visible_rect().Intersects(bounds) {
            return PriorityRectType::VISIBLE_RECT;
        }
        if input.PendingVisibleRect().Intersects(bounds) {
            return PriorityRectType::PENDING_VISIBLE_RECT;
        }
        if tiling.current_skewport_rect().Intersects(bounds) {
            return PriorityRectType::SKEWPORT_RECT;
        }
        if tiling.current_soon_border_rect().Intersects(bounds) {
            return PriorityRectType::SOON_BORDER_RECT;
        }
        debug_assert!(tiling.current_eventually_rect().Intersects(bounds));
        PriorityRectType::EVENTUALLY_RECT
    }

    // Source: cc/tiles/picture_layer_tiling.cc:768-807.
    fn ComputePriority(
        &self,
        input: &TileRankingContext<'_>,
        kind: PriorityRectType,
        occluded: bool,
    ) -> TilePriority {
        let tiling = input.candidate.tiling;
        let mut bin = if !input.HasValidTilePriorities() {
            PriorityBin::EVENTUALLY
        } else if occluded {
            PriorityBin::SOON
        } else {
            PriorityBin::NOW
        };
        match kind {
            PriorityRectType::VISIBLE_RECT | PriorityRectType::PENDING_VISIBLE_RECT => {
                return TilePriority::new(tiling.resolution(), bin, 0.);
            }
            PriorityRectType::SKEWPORT_RECT | PriorityRectType::SOON_BORDER_RECT => {
                bin = bin.max(PriorityBin::SOON);
            }
            PriorityRectType::EVENTUALLY_RECT => bin = PriorityBin::EVENTUALLY,
        }
        let scale = input.content_to_screen_scale();
        debug_assert!(scale > 0.);
        let distance = scale
            * tiling
                .current_visible_rect()
                .ManhattanInternalDistance(input.candidate.bounds()) as f32;
        TilePriority::new(tiling.resolution(), bin, distance)
    }
}

// Kept: cc::PictureLayerTiling::ShouldDecodeCheckeredImagesForTile and MakePrioritizedTile (cc/tiles/picture_layer_tiling.cc:661-692,708-746).
pub trait ITilePredecodeEngine {
    /// Queue admission also asks this question before the tile has a priority.
    fn ShouldDecodeCheckeredImages(&self, input: &TileRankingContext<'_>) -> bool;
    fn ShouldProcessImagesOnly(
        &self,
        input: &TileRankingContext<'_>,
        priority: &TilePriority,
    ) -> bool;
}

pub struct TilePredecodeEngine;

impl ITilePredecodeEngine for TilePredecodeEngine {
    fn ShouldDecodeCheckeredImages(&self, input: &TileRankingContext<'_>) -> bool {
        let tiling = input.candidate.tiling;
        if tiling.tree() == WhichTree::PENDING_TREE {
            return !input.candidate.IsOccludedOnCurrentTree();
        }
        let Some(twin) = input.Twin() else {
            return !input.candidate.IsOccludedOnCurrentTree();
        };
        tiling.TilingMatchesTileIndices(twin.tiling())
            && !twin.HasTile()
            && !twin.IsOccludedOnCurrentTree()
    }

    fn ShouldProcessImagesOnly(
        &self,
        input: &TileRankingContext<'_>,
        priority: &TilePriority,
    ) -> bool {
        let distance = priority.distance_to_visible;
        distance > input.min_preraster_distance()
            && (distance > input.max_preraster_distance()
                || distance > 0.5 * input.max_skewport_extent())
    }
}
