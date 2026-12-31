//! Resident tile lookup by stable cc::Tile::Id. A twin transfer changes
//! the tiling and index, while the tile allocation stays with its layer.
use crate::{
    tile::Id,
    tile_types::{TileId, TileManagerId},
};
use std::collections::HashMap;

/// Create an empty index for each attached manager, retained across sink changes.
// Kept: cc::TileManager::tiles_ (cc/tiles/tile_manager.h).
pub trait ITileStoreEngine {
    fn CreateStore(&self, owner: TileManagerId) -> Box<dyn ITileStore>;
}

/// Tile ids are unique within one manager. Insert returns the previous locator
/// for the same id so the owner can verify a twin transfer without a second lookup.
// Kept: cc::TileManager::tiles_ (cc/tiles/tile_manager.cc:1785-1798).
pub trait ITileStore {
    fn Get(&self, id: Id) -> Option<TileId>;
    fn Insert(&mut self, tile: TileId) -> Option<TileId>;
    fn Remove(&mut self, id: Id) -> Option<TileId>;
    fn len(&self) -> usize;
    fn ForEach(&self, visit: &mut dyn FnMut(TileId));
}

pub struct TileStoreEngine;

impl ITileStoreEngine for TileStoreEngine {
    fn CreateStore(&self, _owner: TileManagerId) -> Box<dyn ITileStore> {
        Box::new(TileStore::default())
    }
}

#[derive(Default)]
pub struct TileStore {
    tiles: HashMap<Id, TileId>,
}

impl ITileStore for TileStore {
    fn Get(&self, id: Id) -> Option<TileId> {
        self.tiles.get(&id).copied()
    }

    fn Insert(&mut self, tile: TileId) -> Option<TileId> {
        self.tiles.insert(tile.id, tile)
    }

    fn Remove(&mut self, id: Id) -> Option<TileId> {
        self.tiles.remove(&id)
    }

    fn len(&self) -> usize {
        self.tiles.len()
    }

    fn ForEach(&self, visit: &mut dyn FnMut(TileId)) {
        self.tiles.values().copied().for_each(visit);
    }
}
