//! Private command transport and execution placement for the canonical owners.
//! A mailbox entry can name an owner but cannot recover or call one. Commands
//! are consumed by the Engine with its current resident owner and live context.
use crate::cc::trees::layer_tree_host_impl::services::HostImplTask;
use compositor_scheduler::scheduler_host::SchedulerTask;
use compositor_values::task_runner::OnceClosure;
use compositor_values::task_runner::SequencedTaskRunner;
use compositor_values::task_runner::TaskLocation;
use compositor_scheduler::TimeDelta;
use compositor_scheduler::TimeTicks;
use crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner;
use crate::cc::raster::task::TaskGraph;
use crate::cc::raster::task::TaskRef;
use crate::cc::raster::task::TaskVector;
use crate::cc::raster::task_graph_runner::NamespaceToken;
use crate::cc::raster::task_graph_runner::TaskGraphRunner;
use crate::cc::tiles::tile_manager::TileManagerCommand;
use crate::CompositorExecutor;

use compositor_resource::resource_pool_boundary::WeakResourcePoolId;
use compositor_tile::tile_types::TileManagerId;
use compositor_raster::worker_dispatch::{
    DispatchRasterWorkerLanes, RunRasterWorkerUntilIdle, ScheduleRasterTaskGraph,
};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};

pub enum EngineTask {
    RenewTreePriority,
    PaintWorkletState {
        delegate: crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
        state: crate::cc::scheduler::scheduler_state_machine::PaintWorkletState,
    },

    AnimationWorkletState {
        delegate: crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
        state: crate::cc::trees::layer_tree_host_impl::services::AnimationWorkletMutationState,
        list: crate::cc::trees::layer_tree_impl::services::ElementListType,
    },

    RemoveLatencyMonitor {
        owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
        id: crate::cc::trees::layer_tree_host_impl::services::HostImplLatencyMonitorId,
    },
    ScrollbarAnimation {
        delegate: crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
        task: compositor_input::scrollbar_animation::ScrollbarAnimationTask,
    },
    DidNotProduceFrame {
        ack: compositor_scheduler::scheduler_host::BeginFrameAck,
        reason: crate::cc::scheduler::scheduler::FrameSkippedReason,
    },
    BeginFrameSourcePaused {
        paused: bool,
    },
    CheckerNeedsInvalidation {
        delegate: crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId,
    },
    Autoscroll {
        owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
    },
    ImageAnimation(compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTask),
    ImageDecoded {
        callback: crate::cc::trees::layer_tree_host_impl::services::HostImageDecodeCallback,
        succeeded: bool,
    },
    Host(HostImplTask),
    Metrics {
        target: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
        results: super::host_metrics::CustomTrackerResults,
    },
    PostedHost(
        crate::cc::trees::layer_tree_host_impl::services::HostImplPostedCompositorTask<
            super::metadata::FrameTimingDetails,
        >,
    ),
    Scheduler(SchedulerTask),
    PoolEviction(WeakResourcePoolId),
    Tile {
        owner: TileManagerId,
        alive: Weak<()>,
        command: TileManagerCommand,
    },
    TileTasksFinished {
        owner: TileManagerId,
        alive: Weak<()>,
        start: TimeTicks,
        all_tiles_done: bool,
    },
    PostedClosure(OnceClosure),
    RasterWorkCompleted,
    RasterFailure(std::io::Error),
}

/// Independent transport state only. Mutex never protects a tree, tile manager
/// or callback execution. Taking a command releases the lock before dispatch.
#[derive(Clone, Default)]
pub struct EngineTaskQueue(Arc<Mutex<VecDeque<EngineTask>>>);
impl EngineTaskQueue {
    pub fn Push(&self, task: EngineTask) {
        self.0
            .lock()
            .expect("compositor command transport")
            .push_back(task);
    }
    pub fn Pop(&self) -> Option<EngineTask> {
        self.0
            .lock()
            .expect("compositor command transport")
            .pop_front()
    }
    pub fn IsEmpty(&self) -> bool {
        self.0
            .lock()
            .expect("compositor command transport")
            .is_empty()
    }
}

/// Posting always returns before the original callback can run, even when an
/// injected executor invokes its delivery closure immediately. Engine consumes
/// PostedClosure only after leaving the current source callback's borrow scope.
pub struct EngineSequencedTaskRunner {
    executor: Arc<dyn CompositorExecutor>,
    commands: EngineTaskQueue,
}
impl EngineSequencedTaskRunner {
    pub fn new(executor: Arc<dyn CompositorExecutor>, commands: EngineTaskQueue) -> Self {
        Self { executor, commands }
    }
}
impl SequencedTaskRunner for EngineSequencedTaskRunner {
    fn PostDelayedTask(&self, _location: TaskLocation, closure: OnceClosure, delay: TimeDelta) {
        let commands = self.commands.clone();
        self.executor.ExecuteAfter(
            delay,
            Box::new(move || {
                commands.Push(EngineTask::PostedClosure(closure));
            }),
        );
    }
    fn Now(&self) -> TimeTicks {
        self.executor.Now()
    }
    fn CalledOnValidThread(&self) -> bool {
        self.executor.RunsTasksInCurrentSequence()
    }
}

/// Placement adapter for the already translated queue/runner, not a worker
/// pool. The canonical runner alone selects tasks and changes task state.
/// ScheduleTasks is enqueue-only; Kick is called after the owner's source turn
/// ends. This preserves that contract even with a direct synchronous executor.
pub struct ExecutorTaskGraphRunner<C: 'static> {
    runner: Arc<SynchronousTaskGraphRunner<C>>,
    executor: Arc<dyn CompositorExecutor>,
    commands: EngineTaskQueue,
    needs_drain: AtomicBool,
    worker_limit: usize,
}
impl<C: 'static> ExecutorTaskGraphRunner<C> {
    pub fn new(
        executor: Arc<dyn CompositorExecutor>,
        commands: EngineTaskQueue,
        worker_limit: usize,
    ) -> Self {
        Self {
            runner: Arc::new(SynchronousTaskGraphRunner::new()),
            executor,
            commands,
            needs_drain: AtomicBool::new(false),
            worker_limit: worker_limit.max(1),
        }
    }
    pub(crate) fn NeedsDrain(&self) -> bool {
        self.needs_drain.load(Ordering::Acquire)
    }
    pub fn Kick(&self) {
        if !self.needs_drain.swap(false, Ordering::AcqRel) {
            return;
        }
        let trace_context = browser_tracing::context();
        DispatchRasterWorkerLanes(self.worker_limit, |_| {
            let runner = self.runner.clone();
            let commands = self.commands.clone();
            self.executor.Execute(Box::new(move || {
                let _context = browser_tracing::scope(trace_context);
                // TaskGraphWorkQueue marks a task running before releasing its
                // queue mutex, so independent executor lanes can drain the
                // same graph just like Chromium's raster worker pool. Owner
                // callbacks still return through the typed command queue.
                RunRasterWorkerUntilIdle(|| runner.RunUntilIdle());
                commands.Push(EngineTask::RasterWorkCompleted);
            }));
        });
    }
}
impl<C: 'static> TaskGraphRunner<C> for ExecutorTaskGraphRunner<C> {
    fn GenerateNamespaceToken(&self) -> NamespaceToken {
        self.runner.GenerateNamespaceToken()
    }
    fn ScheduleTasks(&self, token: NamespaceToken, graph: &mut TaskGraph<C>) {
        // TaskGraphWorkQueue's mutex is the synchronization boundary between
        // the cc origin sequence and the injected raster executor. Holding a
        // second lock through RunOnWorkerThread would turn asynchronous raster
        // into a synchronous input-thread stall.
        ScheduleRasterTaskGraph(graph.nodes.len(), graph.edges.len(), || {
            self.runner.ScheduleTasks(token, graph)
        });
        self.needs_drain.store(true, Ordering::Release);
    }
    fn ExternalDependencyCompletedForTask(&self, token: NamespaceToken, task: TaskRef<C>) {
        self.runner.ExternalDependencyCompletedForTask(token, task);
        self.needs_drain.store(true, Ordering::Release);
    }
    fn WaitForTasksToFinishRunning(&self, token: NamespaceToken) {
        // Native shutdown explicitly permits waiting. The runner's queue lock
        // arbitrates with any already posted drain one task at a time.
        self.runner.WaitForTasksToFinishRunning(token);
    }
    fn CollectCompletedTasks(&self, token: NamespaceToken, completed: &mut TaskVector<C>) {
        self.runner.CollectCompletedTasks(token, completed);
    }
    fn RunTasksUntilIdleForTest(&self) {
        self.runner.RunUntilIdle();
    }
}
