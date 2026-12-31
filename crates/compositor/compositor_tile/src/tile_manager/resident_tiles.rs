//! Shared lifecycle of the resident tiles. Picture layers own the actual tiles.
//! Only their current locators are kept in the selected store.
use super::*;

pub struct ResidentTiles {
    pub(super) identity_: TileManagerId,
    pub(super) client_: TileManagerClientId,
    pub(super) next_tile_id_: u64,
    pub(super) store: Box<dyn ITileStore>,
    pub(super) resource_pool_: Option<ResourcePoolId>,
    pub(super) num_of_tiles_with_checker_images_: i32,
    pub(super) pending_gpu_work_tiles_: HashSet<TileId>,
    pub(super) pending_tile_requirements_dirty_: bool,
    pub(super) active_url_: String,
    pub(super) global_state_: GlobalStateThatImpactsTilePriority,
    pub(super) did_oom_on_last_assign_: bool,
    pub(super) memory_stats_from_last_assign_: memory_history::Entry,
}

impl ResidentTiles {
    pub fn new(
        identity: TileManagerId,
        client: TileManagerClientId,
        store: Box<dyn ITileStore>,
    ) -> Self {
        assert_eq!(store.len(), 0, "a new manager requires an empty tile store");
        Self {
            identity_: identity,
            client_: client,
            next_tile_id_: 0,
            store,
            resource_pool_: None,
            num_of_tiles_with_checker_images_: 0,
            pending_gpu_work_tiles_: HashSet::new(),
            pending_tile_requirements_dirty_: false,
            active_url_: String::new(),
            global_state_: GlobalStateThatImpactsTilePriority::default(),
            did_oom_on_last_assign_: false,
            memory_stats_from_last_assign_: memory_history::Entry::default(),
        }
    }

    pub fn store(&self) -> &dyn ITileStore {
        &*self.store
    }

    pub fn SetResourcePool(&mut self, pool: Option<ResourcePoolId>) {
        self.resource_pool_ = pool;
    }

    // Source: cc/tiles/tile_manager.h:155-157
    pub fn memory_stats_from_last_assign(&self) -> &memory_history::Entry {
        &self.memory_stats_from_last_assign_
    }
    // Source: cc/tiles/tile_manager.h:251
    fn GetUniqueTileId(&mut self) -> Id {
        self.next_tile_id_ += 1;
        self.next_tile_id_
    }
    // Source: cc/tiles/tile_manager.h:137
    // Source: cc/tiles/tile_manager.cc:781-783
    pub fn DidModifyTilePriorities(&mut self) {
        self.pending_tile_requirements_dirty_ = true;
    }
    // Source: cc/tiles/tile_manager.h:154
    // Source: cc/tiles/tile_manager.cc:793-800
    pub fn BasicStateAsValueInto(&self, state: &mut (impl PropertyTrace + TilePriorityTrace)) {
        state.SetInteger(
            "tile_count",
            self.store.len().min(i32::MAX as usize) as i32,
        );
        state.SetBoolean("did_oom_on_last_assign", self.did_oom_on_last_assign_);
        state.BeginDictionary("global_state");
        self.global_state_.AsValueInto(state);
        state.EndDictionary();
    }
    // Source: cc/tiles/tile_manager.h:163-166
    pub fn SetGlobalStateForTesting(&mut self, state: &GlobalStateThatImpactsTilePriority) {
        self.global_state_ = state.clone();
    }
    // Source: cc/tiles/tile_manager.h:237
    pub fn set_active_url(&mut self, url: &str) {
        self.active_url_ = url.to_owned();
    }
    // Source: cc/tiles/tile_manager.h:250
    // Source: cc/tiles/tile_manager.cc:603-613
    fn Release(
        &mut self,
        tile: &mut Tile,
        context: &mut impl crate::tile_manager_services::TileReleaseRuntime,
    ) {
        if tile.raster_task_scheduled_with_checker_images() {
            self.num_of_tiles_with_checker_images_ -= 1;
        }
        debug_assert!(self.num_of_tiles_with_checker_images_ >= 0);
        assert!(tile.deleted());
        FreeResourcesForTile(
            tile,
            context.ResourcePoolMutable(self.resource_pool_.expect("source resource_pool_")),
            &mut self.num_of_tiles_with_checker_images_,
            &mut self.pending_gpu_work_tiles_,
        );
        context.NotifyTileStateChanged(self.client_, tile, false, true);
        assert_eq!(self.store.Remove(tile.id()), Some(tile.identity()));
    }
}
// Source: cc/tiles/tile_manager.h:251
// Actual manager identity/allocator plus independent call-scoped trace service.
// Construction cannot release a tile, so it requests only TileIdAllocator.
struct TileAllocationContext<'m, 's, C: TileTraceContext> {
    manager: &'m mut ResidentTiles,
    trace: &'s C,
}
impl<C: TileTraceContext> TileTraceContext for TileAllocationContext<'_, '_, C> {
    fn MakeDictIntoImplicitSnapshotWithCategory<V: PropertyTrace>(
        &self,
        category: &str,
        value: &mut V,
        name: &str,
        id: crate::tile_types::TileTraceId,
    ) {
        self.trace
            .MakeDictIntoImplicitSnapshotWithCategory(category, value, name, id);
    }
    fn TraceTileDeleted(
        &self,
        category: &str,
        event: &str,
        id: crate::tile_types::TileTraceId,
        flow_scope: &str,
    ) {
        self.trace.TraceTileDeleted(category, event, id, flow_scope);
    }
}
impl<C: TileTraceContext> TileIdAllocator for TileAllocationContext<'_, '_, C> {
    fn identity(&self) -> TileManagerId {
        self.manager.identity_
    }
    fn GetUniqueTileId(&mut self) -> Id {
        self.manager.GetUniqueTileId()
    }
}
impl ResidentTiles {
    // Source: cc/tiles/tile_manager.h:139-142
    // Source: cc/tiles/tile_manager.cc:1785-1798
    pub fn CreateTile(
        &mut self,
        info: &crate::tile::CreateInfo<crate::tile_types::RasterTransform>,
        layer_id: i32,
        source_frame_number: i32,
        flags: i32,
        trace: &impl TileTraceContext,
    ) -> Box<Tile> {
        debug_assert!(self.resource_pool_.is_some());
        let tile = Box::new(Tile::new(
            &mut TileAllocationContext {
                manager: self,
                trace,
            },
            info,
            layer_id,
            source_frame_number,
            flags,
        ));
        assert!(self.store.Insert(tile.identity()).is_none(), "duplicate tile id");
        tile
    }
}
// Safe call-scoped projection of source Tile's manager pointer. It cannot
// escape the Create/Destroy operation and never retains a pool or owner route.
pub(crate) struct TileReleaseContext<'m, 'c, C: crate::tile_manager_services::TileReleaseRuntime> {
    manager: &'m mut ResidentTiles,
    context: &'c mut C,
}
impl<C: crate::tile_manager_services::TileReleaseRuntime> TileTraceContext
    for TileReleaseContext<'_, '_, C>
{
    fn MakeDictIntoImplicitSnapshotWithCategory<V: PropertyTrace>(
        &self,
        category: &str,
        value: &mut V,
        name: &str,
        id: TileTraceId,
    ) {
        self.context
            .MakeDictIntoImplicitSnapshotWithCategory(category, value, name, id);
    }
    fn TraceTileDeleted(&self, category: &str, event: &str, id: TileTraceId, flow_scope: &str) {
        self.context
            .TraceTileDeleted(category, event, id, flow_scope);
    }
}
impl<C: crate::tile_manager_services::TileReleaseRuntime> TileIdAllocator
    for TileReleaseContext<'_, '_, C>
{
    fn identity(&self) -> TileManagerId {
        self.manager.identity_
    }
    fn GetUniqueTileId(&mut self) -> Id {
        self.manager.GetUniqueTileId()
    }
}
impl<C: crate::tile_manager_services::TileReleaseRuntime> TileReleaseContext<'_, '_, C> {
    // Source: cc/tiles/tile.cc:40-48 (tile_manager_->Release(this)).
    pub(crate) fn Release(&mut self, tile: &mut Tile) {
        self.manager.Release(tile, self.context);
    }
}
impl ResidentTiles {
    /// C++ stores a stable `Tile*` in this table. Rust resolves that pointer
    /// through its owning tiling, so a twin-tiling transfer must update the
    /// locator while preserving the native tile id and allocation.
    pub fn RebindTile(&mut self, old: TileId, new: TileId) {
        assert_eq!(old.manager, self.identity_);
        assert_eq!(new.manager, self.identity_);
        assert_eq!(old.id, new.id, "twin transfer preserves native Tile id");
        assert_eq!(self.store.Insert(new), Some(old), "tile locator changes exactly once");
        // A pending fence follows the tile to its new tiling as well.
        if self.pending_gpu_work_tiles_.remove(&old) {
            self.pending_gpu_work_tiles_.insert(new);
        }
    }
    // Source call chain: cc/tiles/tile.cc:40-48 -> TileManager::Release.
    // The runtime lends these exact owner fields and the actual live Tile.
    pub fn DestroyTile(
        &mut self,
        tile: &mut Tile,
        context: &mut impl crate::tile_manager_services::TileReleaseRuntime,
    ) {
        tile.Destroy(&mut TileReleaseContext {
            manager: self,
            context,
        });
    }

    pub fn identity(&self) -> TileManagerId {
        self.identity_
    }
}
