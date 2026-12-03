//! Platform-neutral trace identity allocation and the TRACE_EVENT scopes of
//! the canonical raster Task, task-graph queue and TileTaskManager. The scopes
//! are `browser_tracing` spans under this package's `compositor.raster`
//! category. This module creates no thread, worker, scheduler, or thread pool.
pub trait TraceTaskIdProvider {
    fn GetNextGlobalTraceId(&self) -> u64;
}

/// A cc/raster TRACE_EVENT scope (base/trace_event/trace_event.h): the
/// span closes when the guard drops.
pub type RasterTraceScope = browser_tracing::Span;

/// TRACE_EVENT0("cc", name) under this package's trace category.
pub fn TraceRasterScope(name: &'static str) -> RasterTraceScope {
    browser_tracing::span("compositor.raster", name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileTaskManagerTraceEvent {
    ScheduleTasks,
    CheckForCompletedTasks,
    Shutdown,
}

// Source: cc/tiles/tile_task_manager.cc:38-41,49-67,69-79 (the TRACE_EVENT0
// opening each method).
pub fn TraceTileTaskManager(event: TileTaskManagerTraceEvent) -> RasterTraceScope {
    TraceRasterScope(match event {
        TileTaskManagerTraceEvent::ScheduleTasks => "TileTaskManagerImpl::ScheduleTasks",
        TileTaskManagerTraceEvent::CheckForCompletedTasks => {
            "TileTaskManagerImpl::CheckForCompletedTasks"
        }
        TileTaskManagerTraceEvent::Shutdown => "TileTaskManagerImpl::Shutdown",
    })
}

#[derive(Clone, Copy, Debug)]
pub enum SynchronousRunnerTraceEvent {
    ScheduleTasks { num_nodes: usize, num_edges: usize },
    WaitForTasksToFinishRunning,
    CollectCompletedTasks,
    RunTask,
}

// Source: cc/raster/synchronous_task_graph_runner.cc:28-37,45-59,61-68,79-109
// (the TRACE_EVENT opening each method; ScheduleTasks records the graph's node and edge counts).
pub fn TraceSynchronousRunner(event: SynchronousRunnerTraceEvent) -> RasterTraceScope {
    match event {
        SynchronousRunnerTraceEvent::ScheduleTasks {
            num_nodes,
            num_edges,
        } => {
            let mut scope = TraceRasterScope("SynchronousTaskGraphRunner::ScheduleTasks");
            scope.set("num_nodes", num_nodes as f64);
            scope.set("num_edges", num_edges as f64);
            scope
        }
        SynchronousRunnerTraceEvent::WaitForTasksToFinishRunning => {
            TraceRasterScope("SynchronousTaskGraphRunner::WaitForTasksToFinishRunning")
        }
        SynchronousRunnerTraceEvent::CollectCompletedTasks => {
            TraceRasterScope("SynchronousTaskGraphRunner::CollectCompletedTasks")
        }
        SynchronousRunnerTraceEvent::RunTask => {
            TraceRasterScope("SynchronousTaskGraphRunner::RunTask")
        }
    }
}
