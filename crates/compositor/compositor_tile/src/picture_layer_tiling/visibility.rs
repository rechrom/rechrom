//! Visibility and requirements for one borrowed cc::PictureLayerTiling entry.
//! The queue already knows visibility. Direct calls and pending-tree rechecks
//! must use the bounds of the tiling currently being queried.
use super::{
    Occlusion, PictureLayerTilingQueries, PictureLayerTilingState, Rect, SelectedTile, Tile,
    TileIndex, TileResolution, TwinRead, WhichTree, WithTilingClient,
};

#[derive(Clone, Copy)]
pub struct TileVisibility<'a> {
    pub tiling: &'a PictureLayerTilingState,
    pub(super) tile: &'a Tile,
    queue_visible: Option<bool>,
}

impl<'a> TileVisibility<'a> {
    pub(super) fn new(
        tiling: &'a PictureLayerTilingState,
        tile: &'a Tile,
        queue_visible: Option<bool>,
    ) -> Self {
        Self {
            tiling,
            tile,
            queue_visible,
        }
    }

    pub fn index(&self) -> TileIndex {
        TileIndex::new(self.tile.tiling_i_index(), self.tile.tiling_j_index())
    }

    pub fn bounds(&self) -> Rect {
        let index = self.index();
        self.tiling.tiling_data().TileBounds(index.i, index.j)
    }

    // Source: cc/tiles/picture_layer_tiling.h:284-288.
    pub fn IsVisible(&self) -> bool {
        self.queue_visible.unwrap_or_else(|| {
            self.bounds()
                .Intersects(*self.tiling.current_visible_rect())
        })
    }

    pub fn occlusion(&self) -> &Occlusion {
        &self.tiling.current_occlusion_in_layer_space_
    }

    pub fn IsOccludedOnCurrentTree(&self) -> bool {
        self.tiling.IsTileOccludedOnCurrentTree(self.tile)
    }
}

/// A recursive lookup can refer to the selected tile without borrowing
/// its map again. Only the matching index can be queried through this view.
pub struct TileTwin<'a> {
    pub(super) twin: TwinRead<'a>,
    pub(super) tile: &'a Tile,
}

impl TileTwin<'_> {
    pub fn tiling(&self) -> &PictureLayerTilingState {
        self.twin.state()
    }

    pub fn HasTile(&self) -> bool {
        self.twin.HasTileMatching(self.tile)
    }

    pub fn IsOccludedOnCurrentTree(&self) -> bool {
        self.tiling().IsTileOccludedOnCurrentTree(self.tile)
    }
}

pub struct TileActivationContext<'a> {
    pub candidate: TileVisibility<'a>,
    pub occluded: bool,
    pub(super) queries: &'a dyn PictureLayerTilingQueries,
    pub(super) selected: SelectedTile<'a>,
}

impl TileActivationContext<'_> {
    pub fn RequiresHighResToDraw(&self) -> bool {
        WithTilingClient(self.queries, self.candidate.tiling.client(), |client| {
            client.RequiresHighResToDraw()
        })
    }

    pub fn Twin(&self) -> Option<TileTwin<'_>> {
        let twin = self.candidate.tiling.Twin(self.queries, self.selected)?;
        Some(TileTwin {
            twin,
            tile: self.candidate.tile,
        })
    }

    /// The active tile substitutes for a missing pending tile. Preserve
    /// the selected entry when the pending query looks back at the active tree.
    pub fn IsRequiredOnPendingTree(&self, twin: &TileTwin<'_>) -> bool {
        let pending = twin.tiling();
        debug_assert_eq!(pending.tree(), WhichTree::PENDING_TREE);
        let tile = self.candidate.tile;
        pending.IsRequiredForActivation(
            TileVisibility::new(pending, tile, None),
            pending.IsTileOccludedWithSelected(tile, self.queries, self.selected),
            self.queries,
            self.selected,
        )
    }
}

// Kept: cc::PictureLayerTiling::IsTileRequiredForActivation and IsTileRequiredForDraw (cc/tiles/picture_layer_tiling.h:290-353).
pub trait ITileRequirementEngine {
    fn IsRequiredForActivation(&self, input: TileActivationContext<'_>) -> bool;
    fn IsRequiredForDraw(&self, input: TileVisibility<'_>) -> bool;
}

pub struct TileRequirementEngine;

impl ITileRequirementEngine for TileRequirementEngine {
    // Source: cc/tiles/picture_layer_tiling.h:290-346.
    fn IsRequiredForActivation(&self, input: TileActivationContext<'_>) -> bool {
        let tiling = input.candidate.tiling;
        if tiling.tree() == WhichTree::PENDING_TREE {
            if !tiling.can_require_tiles_for_activation()
                || tiling.resolution() != TileResolution::HIGH_RESOLUTION
                || input.occluded
            {
                return false;
            }
            let index = input.candidate.index();
            if index.i >= tiling.tiling_data().num_tiles_x()
                || index.j >= tiling.tiling_data().num_tiles_y()
                || !input.candidate.IsVisible()
            {
                return false;
            }
            if input.RequiresHighResToDraw() {
                return true;
            }
            let Some(twin) = input.Twin() else {
                return true;
            };
            let active = twin.tiling();
            return !tiling.TilingMatchesTileIndices(active)
                || active.raster_size() != tiling.raster_size()
                || active.source().recorded_bounds() != tiling.source().recorded_bounds()
                || active.current_visible_rect() != tiling.current_visible_rect()
                || twin.HasTile();
        }
        let Some(twin) = input.Twin() else {
            return false;
        };
        tiling.TilingMatchesTileIndices(twin.tiling())
            && !twin.HasTile()
            && input.IsRequiredOnPendingTree(&twin)
    }

    // Source: cc/tiles/picture_layer_tiling.h:348-353.
    fn IsRequiredForDraw(&self, input: TileVisibility<'_>) -> bool {
        input.tiling.tree() == WhichTree::ACTIVE_TREE
            && input.tiling.resolution() == TileResolution::HIGH_RESOLUTION
            && input.IsVisible()
            && !input.IsOccludedOnCurrentTree()
    }
}

/// The opposite tree is resolved at most once, only when the local query
/// requires it. Resource traversal supplies its own borrowed resolver.
pub struct TileOcclusionContext<'a> {
    pub candidate: TileVisibility<'a>,
    pub(super) resolve_twin: &'a mut dyn FnMut() -> Option<TwinRead<'a>>,
}

impl<'a> TileOcclusionContext<'a> {
    pub fn Twin(self) -> Option<TileTwin<'a>> {
        Some(TileTwin {
            twin: (self.resolve_twin)()?,
            tile: self.candidate.tile,
        })
    }
}

// Kept: cc::PictureLayerTiling::IsTileOccluded and IsTileOccludedOnCurrentTree (cc/tiles/picture_layer_tiling.h:371-398, cc/tiles/picture_layer_tiling.cc:645-659).
pub trait ITileOcclusionEngine {
    fn IsTileOccludedOnCurrentTree(&self, input: TileVisibility<'_>) -> bool;
    fn IsTileOccluded(&self, input: TileOcclusionContext<'_>) -> bool;
}

pub struct TileOcclusionEngine;

impl ITileOcclusionEngine for TileOcclusionEngine {
    // Source: cc/tiles/picture_layer_tiling.cc:645-659.
    fn IsTileOccludedOnCurrentTree(&self, input: TileVisibility<'_>) -> bool {
        if !input.occlusion().HasOcclusion() {
            return false;
        }
        let mut query = input.bounds();
        query.Intersect(*input.tiling.current_visible_rect());
        !query.IsEmpty()
            && input
                .occlusion()
                .IsOccluded(input.tiling.EnclosingLayerRectFromContentsRect(query))
    }

    // Source: cc/tiles/picture_layer_tiling.h:371-398.
    fn IsTileOccluded(&self, input: TileOcclusionContext<'_>) -> bool {
        if !input.candidate.IsOccludedOnCurrentTree() {
            return false;
        }
        let tiling = input.candidate.tiling;
        if tiling.tree() == WhichTree::PENDING_TREE {
            return true;
        }
        let Some(twin) = input.Twin() else {
            return true;
        };
        !tiling.TilingMatchesTileIndices(twin.tiling())
            || twin.HasTile()
            || twin.IsOccludedOnCurrentTree()
    }
}
