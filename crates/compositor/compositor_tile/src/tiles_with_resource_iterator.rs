// Translation status: complete
// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/tiles/tiles_with_resource_iterator.h:1-78 (the cursor class is
// the synchronous traversal below and LayerTreeHostImpl's layer walk).
// Source: cc/tiles/tiles_with_resource_iterator.cc:1-115
use crate::{
    picture_layer_tiling::PictureLayerTilingState,
    picture_layer_tiling_set::PictureLayerTilingSet,
    tile::Tile,
    tile_types::TileId,
};
use std::{collections::HashSet, ops::ControlFlow};

// Source: cc/tiles/tiles_with_resource_iterator.cc:84-103. This is the
// package-owned resource eligibility and ordering algorithm. The facade lends
// the concrete Picture notification state as an opaque value.
pub fn ForEachResourceTileInTilingSet<N>(
    set: &mut PictureLayerTilingSet,
    visited: &mut HashSet<TileId>,
    notification: &mut N,
    callback: &mut dyn FnMut(&mut Tile, &PictureLayerTilingState, &mut N) -> ControlFlow<()>,
) -> ControlFlow<()>
{
    let mut tilings = set.TilingsMutable();
    while let Some(tiling) = tilings.next() {
        let (state, mut tiles) = tiling.StateAndTileIterator();
        let mut found_in_tiling = false;
        while !tiles.AtEnd() {
            let tile = tiles
                .GetCurrent()
                .expect("native TileMap entry is non-null");
            if visited.insert(tile.identity()) && tile.draw_info().has_resource() {
                found_in_tiling = true;
                callback(tile, state, notification)?;
            }
            tiles.Next();
        }
        // FindNextInPictureLayerTilingSet increments twice only when its
        // initial FindNextInTileIterator found no eligible tile. After a
        // successful tile, Next advances once at cc:45.
        if !found_in_tiling {
            tilings.next();
        }
    }
    ControlFlow::Continue(())
}
