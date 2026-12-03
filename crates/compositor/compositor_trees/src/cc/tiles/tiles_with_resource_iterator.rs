// Translation status: complete
// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
use compositor_tile::{
    picture_layer_tiling::PictureLayerTilingState,
    tile::Tile,
    tile_types::TileId,
    tiles_with_resource_iterator::ForEachResourceTileInTilingSet,
};
use std::collections::HashSet;

pub use compositor_tile::tiles_with_resource_iterator::{
    ResourceQueueLayer, TilesWithResourceIterator,
};


// Source: cc/tiles/tiles_with_resource_iterator.cc:13-22,37-103.
// A lending native layer range cannot keep an iterator into a previously lent
// layer across calls in safe Rust. The synchronous traversal below keeps the
// same FindNext* control flow on the call stack. Every leaf is the actual Tile;
// ControlFlow expresses caller early exit without a self-reference or relookup.
pub struct LayerResourceTileTraversal<'a> {
    active_layers: &'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>,
    secondary_layers: Option<&'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>>,
}
impl<'a> LayerResourceTileTraversal<'a> {
    pub fn FromResidentLayers(
        active_layers: &'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>,
        secondary_layers: Option<&'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>>,
    ) -> Self {
        Self {
            active_layers,
            secondary_layers,
        }
    }
}
impl compositor_tile::tile_manager_services::ResourceTileTraversal for LayerResourceTileTraversal<'_> {
    fn ForEachResourceTile(
        &mut self,
        callback: &mut dyn FnMut(
            &mut Tile,
            &PictureLayerTilingState,
        ) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()> {
        use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
        // Native visited_ spans both layer ranges for this traversal.
        let mut visited = HashSet::new();
        let mut visit_layer =
            |layer: &mut crate::cc::layers::picture_layer_impl::PictureLayerImpl| {
                ForEachResourceTileInPicture(
                    layer,
                    &mut visited,
                    &mut |tile, state, _notification| callback(tile, state),
                )
            };
        self.active_layers.ForEachPictureLayer(&mut visit_layer)?;
        if let Some(secondary) = self.secondary_layers.as_deref_mut() {
            secondary.ForEachPictureLayer(&mut visit_layer)?;
        }
        std::ops::ControlFlow::Continue(())
    }
}

// Source: cc/tiles/tiles_with_resource_iterator.cc:84-103. Shared traversal
// body for query-only and notifying callers. Every callback lends the current
// actual tile together with its own Picture's disjoint notification fields.
pub fn ForEachResourceTileInPicture(
    layer: &mut crate::cc::layers::picture_layer_impl::PictureLayerImpl,
    visited: &mut HashSet<TileId>,
    callback: &mut dyn FnMut(
        &mut Tile,
        &PictureLayerTilingState,
        &mut crate::cc::layers::picture_layer_impl::PictureResourceTileNotificationParts<'_>,
    ) -> std::ops::ControlFlow<()>,
) -> std::ops::ControlFlow<()>
{
    let (set, mut notification) = layer.SplitResourceTraversal();
    ForEachResourceTileInTilingSet(set, visited, &mut notification, callback)
}
