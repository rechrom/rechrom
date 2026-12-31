//! Selection of tile task order and graph priorities on the impl sequence.
//! The manager keeps the graph, leases and completion callbacks alive until
//! the complete graph has been submitted to its task runner.

use crate::tile_manager::RasterCompletion;
use compositor_raster::{
    task::TaskGraph,
    tile_task::TileTaskRef,
    tile_task_graph::{
        CompletionTasks, InsertRasterTaskBatchWithCompletionEdges,
        InsertStandaloneDecodeTaskBatchWithCompletionEdge, RasterTaskBatchResult,
        RasterTaskGraphCandidate, StandaloneDecodeBatchResult, TILE_TASK_PRIORITY_BASE,
    },
};

// Kept: cc::TileManager::ScheduleTasks, raster and independent image decode batches.
pub trait ITileTaskEngine {
    fn ScheduleRasterTasks(&self, tasks: TileRasterTasks<'_>) -> ScheduledRasterTasks;
    fn ScheduleDecodeTasks(&self, tasks: TileDecodeTasks<'_>) -> ScheduledDecodeTasks;
}

pub struct TileTaskEngine;

impl ITileTaskEngine for TileTaskEngine {
    fn ScheduleRasterTasks(&self, tasks: TileRasterTasks<'_>) -> ScheduledRasterTasks {
        tasks.Schedule(TILE_TASK_PRIORITY_BASE as usize)
    }

    fn ScheduleDecodeTasks(&self, tasks: TileDecodeTasks<'_>) -> ScheduledDecodeTasks {
        let priority = tasks.next_priority();
        tasks.Schedule(priority)
    }
}

/// A batch can be reordered before insertion. Membership travels with each
/// task so moving a task never changes its activation or draw dependencies.
pub struct TileRasterTasks<'a> {
    pub(crate) graph: &'a mut TaskGraph<RasterCompletion>,
    pub(crate) candidates: Vec<RasterTaskGraphCandidate<RasterCompletion>>,
    pub(crate) completion: CompletionTasks<'a, RasterCompletion>,
}

pub struct ScheduledRasterTasks(pub(crate) RasterTaskBatchResult);

impl TileRasterTasks<'_> {
    pub fn len(&self) -> usize {
        self.candidates.len()
    }
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }
    pub fn SortByPriority(&mut self, mut priority: impl FnMut(TileTaskMembership) -> u32) {
        self.candidates
            .sort_by_key(|candidate| priority(candidate.membership));
    }
    pub fn Schedule(self, first_priority: usize) -> ScheduledRasterTasks {
        ScheduledRasterTasks(InsertRasterTaskBatchWithCompletionEdges(
            self.graph,
            self.candidates,
            first_priority,
            self.completion,
        ))
    }
}

pub use compositor_raster::tile_task_graph::RasterTaskGraphMembership as TileTaskMembership;

/// Standalone image tasks follow the raster batch. The manager retains
/// their locks until the new graph has been submitted.
pub struct TileDecodeTasks<'a> {
    pub(crate) graph: &'a mut TaskGraph<RasterCompletion>,
    pub(crate) tasks: &'a [TileTaskRef<RasterCompletion>],
    pub(crate) next_priority: usize,
    pub(crate) all_done: &'a TileTaskRef<RasterCompletion>,
}

pub struct ScheduledDecodeTasks(pub(crate) StandaloneDecodeBatchResult);

impl TileDecodeTasks<'_> {
    pub fn len(&self) -> usize {
        self.tasks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }
    pub fn next_priority(&self) -> usize {
        self.next_priority
    }
    pub fn Schedule(self, first_priority: usize) -> ScheduledDecodeTasks {
        ScheduledDecodeTasks(InsertStandaloneDecodeTaskBatchWithCompletionEdge(
            self.graph,
            self.tasks.iter().cloned(),
            first_priority,
            self.all_done,
        ))
    }
}
