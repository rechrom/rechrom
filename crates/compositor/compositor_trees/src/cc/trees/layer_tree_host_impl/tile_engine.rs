//! Engines for the resident tile path. The manager, trees, resource pool
//! and command lifetimes stay on the host. Each call borrows them together.
use super::{tile_manager_runtime::Runtime, HostPictureQueueLayers, HostPictureSiblingQueries};
use compositor_layers::cc::layers::picture_layer_impl::PictureLayerEngines;
use compositor_tile::{
    tile_assignment::AssignTileWork,
    tile_manager::{IImageControllerEngine, TileAssignmentWork},
    tile_task_engine::{ITileTaskEngine, TileTaskEngine},
};

use std::rc::Rc;

mod manager;
mod resources;
pub use resources::TileResources;
pub use manager::{
    ITileManager, TileEvent, TileEventResult, TileImages, TileManagerCommand, TileManagerContext,
    TileManagerId, TileManagerInit, ITileStore, ITileStoreEngine, ResidentTiles, TileStore, TileStoreEngine,
};

pub use compositor_tile::{
    eviction_tile_priority_queue::EvictionTilePriorityQueue,
    raster_tile_priority_queue::{RasterTilePriorityQueue, Type as RasterQueueType},
    tile_assignment::{
        TileAssignmentConfig, TileAssignmentContext as TileAssignmentQueue, TileAssignmentOutcome,
    },
    TreePriority,
};

// Kept: cc::TileManager::PrepareTiles and PrepareToDraw on the impl sequence.
pub trait ITileEngine {
    /// Create fresh host state on attachment. The engine itself is retained.
    fn CreateManager(&self, init: TileManagerInit<'_>) -> Box<dyn ITileManager>;
    fn PrepareTiles(&self, context: TilePrepareContext<'_, '_>) -> bool;
    fn PrepareToDraw(&self, context: TileDrawContext<'_, '_>) -> bool;
    /// Readiness and idle eviction can request queues outside PrepareTiles.
    fn priority(&self) -> &dyn ITilePriorityEngine;
    /// Shared with picture layers once per host attachment.
    fn picture_layers(&self) -> Rc<PictureLayerEngines>;
}

pub struct TileEngine {
    picture_layers: Rc<PictureLayerEngines>,
    stores: Box<dyn ITileStoreEngine>,
    images: Box<dyn IImageControllerEngine>,
    priority: Box<dyn ITilePriorityEngine>,
    assignment: Box<dyn ITileAssignmentEngine>,
    tasks: Box<dyn ITileTaskEngine>,
}

impl TileEngine {
    pub fn new(
        picture_layers: Rc<PictureLayerEngines>,
        stores: Box<dyn ITileStoreEngine>,
        images: Box<dyn IImageControllerEngine>,
        priority: Box<dyn ITilePriorityEngine>,
        assignment: Box<dyn ITileAssignmentEngine>,
        tasks: Box<dyn ITileTaskEngine>,
    ) -> Self {
        Self {
            picture_layers,
            stores,
            images,
            priority,
            assignment,
            tasks,
        }
    }
}

impl Default for TileEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(PictureLayerEngines::default()),
            Box::new(TileStoreEngine),
            Box::new(crate::runtime::images::ImageControllerEngine::default()),
            Box::new(TilePriorityEngine),
            Box::new(TileAssignmentEngine),
            Box::new(TileTaskEngine),
        )
    }
}

impl ITileEngine for TileEngine {
    fn CreateManager(&self, init: TileManagerInit<'_>) -> Box<dyn ITileManager> {
        let store = self.stores.CreateStore(init.owner());
        init.CreateDefault(store, &*self.images)
    }

    fn PrepareTiles(&self, context: TilePrepareContext<'_, '_>) -> bool {
        context.Schedule(&*self.assignment, &*self.tasks)
    }

    fn PrepareToDraw(&self, context: TileDrawContext<'_, '_>) -> bool {
        context.CheckReadyToDraw()
    }

    fn picture_layers(&self) -> Rc<PictureLayerEngines> {
        self.picture_layers.clone()
    }

    fn priority(&self) -> &dyn ITilePriorityEngine {
        &*self.priority
    }
}

/// A posted refill reuses the last priority state. Only the initial prepare
/// updates the viewport and resets completion signals.
pub struct TilePrepareContext<'a, 'host> {
    manager: &'a mut dyn ITileManager,
    runtime: &'a mut Runtime<'host>,
    refill: bool,
}

impl<'a, 'host> TilePrepareContext<'a, 'host> {
    pub(crate) fn Prepare(
        manager: &'a mut dyn ITileManager,
        runtime: &'a mut Runtime<'host>,
    ) -> bool {
        runtime.engine.PrepareTiles(Self {
            manager,
            runtime,
            refill: false,
        })
    }

    pub(super) fn Refill(manager: &'a mut dyn ITileManager, runtime: &'a mut Runtime<'host>) {
        runtime.engine.PrepareTiles(Self {
            manager,
            runtime,
            refill: true,
        });
    }

    pub fn is_refill(&self) -> bool {
        self.refill
    }

    pub fn Schedule(
        self,
        assignment: &dyn ITileAssignmentEngine,
        tasks: &dyn ITileTaskEngine,
    ) -> bool {
        self.manager.Schedule(
            TileManagerContext(self.runtime),
            self.refill,
            assignment,
            tasks,
        )
    }
}

pub struct TileDrawContext<'a, 'host> {
    manager: &'a mut dyn ITileManager,
    runtime: &'a mut Runtime<'host>,
}

impl<'a, 'host> TileDrawContext<'a, 'host> {
    pub(crate) fn Prepare(
        manager: &'a mut dyn ITileManager,
        runtime: &'a mut Runtime<'host>,
    ) -> bool {
        runtime.engine.PrepareToDraw(Self { manager, runtime })
    }

    pub fn CheckReadyToDraw(self) -> bool {
        self.manager.PrepareToDraw(TileManagerContext(self.runtime))
    }
}

// One dispatch per assignment walk. The queue's per-tile operations remain
// statically dispatched on the concrete, borrowed resident work.
pub type TileAssignmentContext<'a, 'host> = TileAssignmentWork<'a, Runtime<'host>>;

// Kept: cc::TileManager::AssignGpuMemoryToTiles.
pub trait ITileAssignmentEngine {
    fn AssignTileWork(
        &self,
        queue: &mut TileAssignmentContext<'_, '_>,
        config: TileAssignmentConfig,
    ) -> TileAssignmentOutcome;
}

pub struct TileAssignmentEngine;

impl ITileAssignmentEngine for TileAssignmentEngine {
    fn AssignTileWork(
        &self,
        queue: &mut TileAssignmentContext<'_, '_>,
        config: TileAssignmentConfig,
    ) -> TileAssignmentOutcome {
        AssignTileWork(queue, config)
    }
}

// Kept: cc::TileManagerClient::BuildRasterQueue and BuildEvictionQueue.
pub trait ITilePriorityEngine {
    fn BuildRasterQueue(
        &self,
        context: TilePriorityContext<'_>,
        priority: TreePriority,
        kind: RasterQueueType,
    ) -> Box<dyn RasterTilePriorityQueue>;
    fn BuildEvictionQueue(
        &self,
        context: TilePriorityContext<'_>,
    ) -> Box<EvictionTilePriorityQueue>;
}

pub struct TilePriorityEngine;

impl ITilePriorityEngine for TilePriorityEngine {
    fn BuildRasterQueue(
        &self,
        context: TilePriorityContext<'_>,
        priority: TreePriority,
        kind: RasterQueueType,
    ) -> Box<dyn RasterTilePriorityQueue> {
        context.RasterQueue(priority, kind)
    }

    fn BuildEvictionQueue(
        &self,
        context: TilePriorityContext<'_>,
    ) -> Box<EvictionTilePriorityQueue> {
        context.EvictionQueue()
    }
}

/// The source queries also resolve recycle-tree identities, but only active
/// and eligible pending layers are candidates for raster and eviction.
pub struct TilePriorityContext<'a> {
    queries: &'a HostPictureSiblingQueries<'a>,
    active: HostPictureQueueLayers<'a>,
    pending: HostPictureQueueLayers<'a>,
}

impl<'a> TilePriorityContext<'a> {
    pub(super) fn new(queries: &'a HostPictureSiblingQueries<'a>) -> Self {
        Self {
            queries,
            active: HostPictureQueueLayers::new(queries.active.as_ref()),
            pending: HostPictureQueueLayers::new(queries.pending.as_ref()),
        }
    }

    pub fn ExcludePending(&mut self) {
        self.pending = HostPictureQueueLayers::new(None);
    }

    pub fn ExcludeActive(&mut self) {
        self.active = HostPictureQueueLayers::new(None);
    }

    pub fn RasterQueue(
        self,
        priority: TreePriority,
        kind: RasterQueueType,
    ) -> Box<dyn RasterTilePriorityQueue> {
        <dyn RasterTilePriorityQueue>::Create(
            self.active,
            self.pending,
            priority,
            kind,
            self.queries,
        )
    }

    pub fn EvictionQueue(self) -> Box<EvictionTilePriorityQueue> {
        let mut queue = Box::new(EvictionTilePriorityQueue::new());
        queue.Build(self.active, self.pending, self.queries);
        queue
    }
}
