//! External immutable raster values and call-scoped live owner capabilities.
//! All tiling/priority/creation/occlusion algorithms remain in the canonical
//! translated PictureLayerTiling; none of these services mirrors owner state.
use crate::{
    picture_layer_tiling::{PictureLayerTiling, PictureLayerTilingClient, PictureLayerTilingState},
    tile::{CreateInfo, Tile},
    tile_types::{PictureLayerTilingId, TileId, TileManagerId},
};
use compositor_tree::{geometry::Size, region::Region};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PictureLayerTilingClientId {
    // cc/layers/picture_layer_impl.cc:516-520,885-897. Resolve the native
    // pointer through the resident layer map. Twins share a layer number,
    // but each live allocation has its own stable ID.
    pub layer: i32,
    pub stable: i32,
}
/// Non-owning identity of an existing owner's resident invalidation field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PendingInvalidationId(pub PictureLayerTilingClientId);
pub trait PictureLayerTilingQueries {
    /// Source client pointers are borrowed only for this synchronous call.
    fn WithClient(
        &self,
        id: PictureLayerTilingClientId,
        callback: &mut dyn FnMut(&dyn PictureLayerTilingClient),
    );
    /// This native field reference belongs to the actual Picture allocation,
    /// independently of a temporary client-vtable wrapper.
    fn PaintWorkletRecordsForClient(
        &self,
        id: PictureLayerTilingClientId,
    ) -> &crate::tile_types::PaintWorkletRecordMap;
    fn TilingById(&self, id: PictureLayerTilingId) -> &PictureLayerTiling;
    fn TileById(&self, id: TileId) -> &Tile {
        self.TilingById(id.tiling).TileById(id)
    }
    fn IsClientOnActiveOrPendingTree(&self, id: PictureLayerTilingClientId) -> bool;
    /// Current resident source Set selection; scoped selected-twin contexts
    /// lend the same state directly while its owning Set is mutably executing.
    fn TilingStateForClientAndScale(
        &self,
        client: PictureLayerTilingClientId,
        scale: f32,
    ) -> Option<&PictureLayerTilingState>;
    fn PendingInvalidationById(&self, id: PendingInvalidationId) -> &Region;
}
pub trait PictureLayerTilingContext:
    PictureLayerTilingQueries + PictureLayerTileDestroyer
{
    fn CalculateTileSizeForClient(&mut self, id: PictureLayerTilingClientId, bounds: Size) -> Size;
    // Source callers: cc/tiles/picture_layer_tiling.cc:91 and native Tile
    // destruction (cc/tiles/tile.cc:40-48). These are synchronous field-split
    // forwarding points into canonical PictureLayerImpl/TileManager bodies.
    // No manager/pool/host reference is retained across the call.
    fn CreateTileForClient(
        &mut self,
        client: PictureLayerTilingClientId,
        info: &CreateInfo<crate::tile_types::RasterTransform>,
    ) -> Option<Box<Tile>>;
    fn IsCCSlimmingEnabled(&self) -> bool;
}

/// The destructor chain never queries a client. The current owner lends only
/// the synchronous canonical TileManager destroy/release action.
pub trait PictureLayerTileDestroyer {
    /// Rust identity bridge for C++'s stable `Tile*`. Moving the same Tile
    /// allocation between twin tilings changes only its resolver location.
    fn RebindTileWithManager(&mut self, old: TileId, new: TileId);
    fn DestroyTileWithManager(
        &mut self,
        manager: TileManagerId,
        tile: &mut Tile,
        tiling: &PictureLayerTilingState,
    );
}

/// A single scoped virtual call can return a native value, but cannot let its
/// borrowed client wrapper escape. No client is cached or allocated here.
pub fn WithTilingClient<Q: PictureLayerTilingQueries + ?Sized, R>(
    queries: &Q,
    id: PictureLayerTilingClientId,
    action: impl FnOnce(&dyn PictureLayerTilingClient) -> R,
) -> R {
    let mut action = Some(action);
    let mut result = None;
    queries.WithClient(id, &mut |client| {
        result = Some(action.take().expect("one synchronous native client borrow")(client))
    });
    result.expect("native client identity must resolve exactly once")
}
