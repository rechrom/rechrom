//! One manager per attached host. The selected engine survives reattachment,
//! while resource handles and worker generations belong to this manager.
use super::super::services::HostImplTaskRunnerId;
use super::{ITileAssignmentEngine, ITileTaskEngine, Runtime, TilePrepareContext, TileResources};
use crate::runtime::{host_services::CpuHostCoreServices, tile_execution::TileExecution};
use compositor_tile::{
    tile_manager::{IImageControllerEngine, ImageControllerInit, TileManager},
    tile_manager_services::{TileManagerClientId, TileManagerRuntime},
    tile_manager_settings::TileManagerSettings,
};
use compositor_values::task_runner::SequencedTaskRunner;
use scroll_animation::TimeTicks;
use std::sync::{Arc, Weak};

pub use compositor_tile::{
    tile_manager::{
        ITileStore, ITileStoreEngine, ResidentTiles, TileEventResult, TileImages, TileManagerCommand,
        TileStore, TileStoreEngine,
    },
    tile_types::TileManagerId,
};

/// Consumed once on the impl sequence. A manager may keep only resident tiles
/// without constructing Chromium's task graph, notifiers or scheduling state.
pub struct TileManagerInit<'a> {
    pub(crate) owner: TileManagerId,
    pub(crate) client: TileManagerClientId,
    pub(crate) core: &'a dyn CpuHostCoreServices,
    pub(crate) runner: HostImplTaskRunnerId,
    pub(crate) image_worker: Arc<dyn SequencedTaskRunner>,
    pub(crate) task_limit: usize,
    pub(crate) running_on_renderer: bool,
    pub(crate) settings: TileManagerSettings,
    pub(crate) execution: &'a std::sync::Mutex<TileExecution>,
}

impl TileManagerInit<'_> {
    pub fn task_limit(&self) -> usize {
        self.task_limit
    }
    pub fn owner(&self) -> TileManagerId {
        self.owner
    }

    pub fn into_resident_tiles(self, store: Box<dyn ITileStore>) -> ResidentTiles {
        ResidentTiles::new(self.owner, self.client, store)
    }

    pub(crate) fn CreateDefault(
        self,
        store: Box<dyn ITileStore>,
        images: &dyn IImageControllerEngine,
    ) -> Box<dyn ITileManager> {
        let resident = ResidentTiles::new(self.owner, self.client, store);
        let origin = self.core.ResolveSequencedTaskRunner(self.runner);
        // Call the injected engine without holding the execution lock.
        let client = self.execution.lock().expect("tile execution").checker_client.clone();
        let tracking = images.CreateImages(ImageControllerInit {
            owner: self.owner,
            origin: &origin,
            worker: &self.image_worker,
            client: &client,
            enable_checker_imaging: self.settings.enable_checker_imaging,
            min_image_bytes_to_checker: self.settings.min_image_bytes_to_checker,
        });
        let binding = TileImages::new(self.owner);
        let mut execution = self
            .execution
            .lock()
            .expect("independent native tile capabilities");
        execution.InstallImages(binding, tracking);
        Box::new(TileManager::new(
            resident,
            origin,
            binding,
            self.task_limit,
            self.running_on_renderer,
            self.settings,
            execution.diagnostics.clone(),
            &mut *execution,
        ))
    }
}

/// Live host callbacks, scoped to one synchronous call. A worker can only
/// communicate through posted commands, never through this borrow.
pub struct TileManagerContext<'a, 'host>(pub(crate) &'a mut Runtime<'host>);

impl TileManagerContext<'_, '_> {
    fn client(&self) -> TileManagerClientId {
        TileManagerClientId(self.0.owner.0)
    }
    pub fn NotifyReadyToActivate(&mut self) {
        self.0.NotifyReadyToActivate(self.client());
    }
    pub fn NotifyReadyToDraw(&mut self) {
        self.0.NotifyReadyToDraw(self.client());
    }
    pub fn NotifyAllTileTasksCompleted(&mut self) {
        self.0.NotifyAllTileTasksCompleted(self.client());
    }
    pub fn SetNeedsRedraw(&mut self) {
        self.0.SetNeedsRedraw(self.client(), false, true);
    }
}

/// Commands are still subject to the manager's generation checks.
pub enum TileEvent {
    Command {
        owner: TileManagerId,
        alive: Weak<()>,
        command: TileManagerCommand,
    },
    Completed {
        owner: TileManagerId,
        alive: Weak<()>,
        start: TimeTicks,
        has_pending_queries: bool,
    },
}

impl TileEvent {
    pub fn Dispatch(self, manager: &mut dyn ITileManager, runtime: &mut Runtime<'_>) {
        if manager.OnEvent(self, TileManagerContext(runtime)) == TileEventResult::Refill {
            TilePrepareContext::Refill(manager, runtime);
        }
    }
}

// Kept: cc::TileManager per-host ownership and frame-sink lifecycle.
pub trait ITileManager {
    fn resident(&self) -> &ResidentTiles;
    fn resident_mut(&mut self) -> &mut ResidentTiles;
    /// Borrow the same bindings across frame sinks, or return None for a
    /// manager without resident image tracking and a decode cache.
    fn images(&self) -> Option<&TileImages>;

    fn SetResources(&mut self, resources: TileResources, context: TileManagerContext<'_, '_>);
    fn Schedule(
        &mut self,
        context: TileManagerContext<'_, '_>,
        refill: bool,
        assignment: &dyn ITileAssignmentEngine,
        tasks: &dyn ITileTaskEngine,
    ) -> bool;
    fn PrepareToDraw(&mut self, context: TileManagerContext<'_, '_>) -> bool;
    fn OnEvent(&mut self, event: TileEvent, context: TileManagerContext<'_, '_>)
        -> TileEventResult;
    fn FinishTasksAndCleanUp(&mut self, context: TileManagerContext<'_, '_>);
    fn Destroy(&mut self, context: TileManagerContext<'_, '_>);
}

impl ITileManager for TileManager {
    fn images(&self) -> Option<&TileImages> {
        Some(self.images())
    }
    fn resident(&self) -> &ResidentTiles {
        self.resident()
    }
    fn resident_mut(&mut self) -> &mut ResidentTiles {
        self.resident_mut()
    }

    fn SetResources(&mut self, resources: TileResources, context: TileManagerContext<'_, '_>) {
        resources.Bind(self, context.0);
    }

    fn Schedule(
        &mut self,
        context: TileManagerContext<'_, '_>,
        refill: bool,
        assignment: &dyn ITileAssignmentEngine,
        tasks: &dyn ITileTaskEngine,
    ) -> bool {
        let runtime = context.0;
        if refill {
            self.CheckIfMoreTilesNeedToBePrepared(
                runtime,
                |queue, config| assignment.AssignTileWork(queue, config),
                tasks,
            );
            true
        } else {
            self.PrepareTiles(
                runtime.global,
                runtime,
                |queue, config| assignment.AssignTileWork(queue, config),
                tasks,
            )
        }
    }

    fn PrepareToDraw(&mut self, context: TileManagerContext<'_, '_>) -> bool {
        self.PrepareToDraw(context.0)
    }
    fn OnEvent(
        &mut self,
        event: TileEvent,
        context: TileManagerContext<'_, '_>,
    ) -> TileEventResult {
        match event {
            TileEvent::Command {
                owner,
                alive,
                command,
            } => self.OnCommand(owner, alive, command, context.0),
            TileEvent::Completed {
                owner,
                alive,
                start,
                has_pending_queries,
            } => {
                self.OnAllTileTasksFinished(owner, alive, start, has_pending_queries, context.0);
                TileEventResult::Done
            }
        }
    }
    fn FinishTasksAndCleanUp(&mut self, context: TileManagerContext<'_, '_>) {
        self.FinishTasksAndCleanUp(context.0)
    }
    fn Destroy(&mut self, context: TileManagerContext<'_, '_>) {
        self.Destroy(context.0)
    }
}
