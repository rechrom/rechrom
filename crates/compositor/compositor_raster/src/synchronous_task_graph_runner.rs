// Translation status: complete
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

// Source: cc/raster/synchronous_task_graph_runner.h:5-15
// Source: cc/raster/synchronous_task_graph_runner.cc:5-16
use super::task::{TaskGraph, TaskRef, TaskVector};
use super::task_graph_runner::{NamespaceToken, TaskGraphRunner};
use super::task_graph_work_queue::TaskGraphWorkQueue;
use crate::raster_task::{SynchronousRunnerTraceEvent, TraceRasterScope, TraceSynchronousRunner};
use std::sync::{Condvar, Mutex};

// Source: cc/raster/synchronous_task_graph_runner.h:16-46
// TaskGraphRunner is Send+Sync. The lock protects only its explicitly
// externally-synchronized native work_queue_, never a tree or the task body.
// The TRACE_EVENT scopes are this package's browser_tracing spans. No thread
// or clock is created.
pub struct SynchronousTaskGraphRunner<C = ()> {
    work_queue_: Mutex<TaskGraphWorkQueue<C>>,
    progress: Condvar,
}
impl<C> SynchronousTaskGraphRunner<C> {
    // Source: cc/raster/synchronous_task_graph_runner.cc:18
    pub fn new() -> Self {
        Self {
            work_queue_: Mutex::new(TaskGraphWorkQueue::new()),
            progress: Condvar::new(),
        }
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:24-26
    pub fn GenerateNamespaceToken(&self) -> NamespaceToken {
        self.work_queue_.lock().unwrap().GenerateNamespaceToken()
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:28-37
    pub fn ScheduleTasks(&self, token: NamespaceToken, graph: &mut TaskGraph<C>) {
        let _event = TraceSynchronousRunner(SynchronousRunnerTraceEvent::ScheduleTasks {
            num_nodes: graph.nodes.len(),
            num_edges: graph.edges.len(),
        });
        debug_assert!(token.IsValid());
        debug_assert!(!TaskGraphWorkQueue::DependencyMismatch(graph));
        self.work_queue_
            .lock()
            .unwrap()
            .ScheduleTasks(token, graph);
        self.progress.notify_all();
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:39-43
    pub fn ExternalDependencyCompletedForTask(&self, token: NamespaceToken, task: TaskRef<C>) {
        self.work_queue_
            .lock()
            .unwrap()
            .ExternalDependencyCompletedForTask(token, task);
        self.progress.notify_all();
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:45-59
    pub fn WaitForTasksToFinishRunning(&self, token: NamespaceToken) {
        let _event =
            TraceSynchronousRunner(SynchronousRunnerTraceEvent::WaitForTasksToFinishRunning);
        debug_assert!(token.IsValid());
        // ExecutorTaskGraphRunner can already have claimed the last task
        // on a raster lane. During shutdown an empty replacement graph
        // cancels queued tasks, but the running task still owns its tile.
        let mut queue = self.work_queue_.lock().unwrap();
        while let Some(namespace) = queue.GetNamespaceForToken(token) {
            if TaskGraphWorkQueue::HasFinishedRunningTasksInNamespace(namespace) {
                return;
            }
            if queue.HasReadyToRunTasks() {
                // A worker may win the race to claim this task. Recheck the
                // namespace in either case without holding the lock over work.
                drop(queue);
                self.RunTask();
                queue = self.work_queue_.lock().unwrap();
            } else {
                queue = self.progress.wait(queue).unwrap();
            }
        }
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:61-68
    pub fn CollectCompletedTasks(
        &self,
        token: NamespaceToken,
        completed_tasks: &mut TaskVector<C>,
    ) {
        let _event = TraceSynchronousRunner(SynchronousRunnerTraceEvent::CollectCompletedTasks);
        debug_assert!(token.IsValid());
        self.work_queue_
            .lock()
            .unwrap()
            .CollectCompletedTasks(token, completed_tasks);
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:70-73
    pub fn RunUntilIdle(&self) {
        while self.RunTask() {}
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:75-77
    pub fn RunTasksUntilIdleForTest(&self) {
        self.RunUntilIdle();
    }
    // Source: cc/raster/synchronous_task_graph_runner.h:34-35
    pub fn RunSingleTaskForTesting(&self) -> bool {
        self.RunTask()
    }
    // Source: cc/raster/synchronous_task_graph_runner.cc:79-109
    fn RunTask(&self) -> bool {
        let _heap_event = TraceRasterScope("HeapProfilerTaskExecution");
        let mut _event = TraceSynchronousRunner(SynchronousRunnerTraceEvent::RunTask);
        let prioritized_task = {
            let mut queue = self.work_queue_.lock().unwrap();
            let found = queue
                .ready_to_run_namespaces()
                .iter()
                .find(|(_, tasks)| !tasks.is_empty());
            let Some((&category, _)) = found else {
                return false;
            };
            queue.GetNextTaskToRun(category)
        };
        prioritized_task.task.RunOnWorkerThread();
        // TRACE_EVENT(... perfetto::TerminatingFlow::Global(trace_task_id())):
        // the RunTask scope records the flow it terminates.
        _event.set(
            "terminating_flow",
            prioritized_task.task.task().trace_task_id() as f64,
        );
        self.work_queue_
            .lock()
            .unwrap()
            .CompleteTask(prioritized_task);
        self.progress.notify_all();
        true
    }
}
// Source: cc/raster/synchronous_task_graph_runner.cc:20-22
impl<C> Drop for SynchronousTaskGraphRunner<C> {
    fn drop(&mut self) {
        debug_assert!(!self.work_queue_.get_mut().unwrap().HasReadyToRunTasks());
    }
}
// Source: cc/raster/synchronous_task_graph_runner.h:20-28
// The virtual interface forwards to the exact same native bodies above.
impl<C> TaskGraphRunner<C> for SynchronousTaskGraphRunner<C> {
    fn GenerateNamespaceToken(&self) -> NamespaceToken {
        Self::GenerateNamespaceToken(self)
    }
    fn ScheduleTasks(&self, token: NamespaceToken, graph: &mut TaskGraph<C>) {
        Self::ScheduleTasks(self, token, graph)
    }
    fn ExternalDependencyCompletedForTask(&self, token: NamespaceToken, task: TaskRef<C>) {
        Self::ExternalDependencyCompletedForTask(self, token, task)
    }
    fn WaitForTasksToFinishRunning(&self, token: NamespaceToken) {
        Self::WaitForTasksToFinishRunning(self, token)
    }
    fn CollectCompletedTasks(&self, token: NamespaceToken, tasks: &mut TaskVector<C>) {
        Self::CollectCompletedTasks(self, token, tasks)
    }
    fn RunTasksUntilIdleForTest(&self) {
        Self::RunTasksUntilIdleForTest(self)
    }
}

#[test]
fn shutdown_waits_for_a_task_already_claimed_by_a_raster_lane() {
    use crate::raster_task::TraceTaskIdProvider;
    use crate::task::{Node, Task, TaskImpl};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    struct Id;
    impl TraceTaskIdProvider for Id {
        fn GetNextGlobalTraceId(&self) -> u64 {
            1
        }
    }
    struct Raster {
        task: Task,
        started: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl TaskImpl for Raster {
        fn task(&self) -> &Task {
            &self.task
        }
        fn RunOnWorkerThread(&self) {
            self.started.send(()).unwrap();
            let _ = self.release.lock().unwrap().recv();
        }
        fn AsTileTask(&self) -> Option<&dyn crate::tile_task::TileTaskImpl<()>> {
            None
        }
    }

    let runner = SynchronousTaskGraphRunner::new();
    let token = runner.GenerateNamespaceToken();
    let (started, running) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    let task = Arc::new(Raster {
        task: Task::new(&Id),
        started,
        release: Mutex::new(proceed),
    });
    let mut graph = TaskGraph::new();
    graph.nodes.push(Node::new(task, 0, 0, 0, false));
    runner.ScheduleTasks(token, &mut graph);

    std::thread::scope(|scope| {
        scope.spawn(|| runner.RunUntilIdle());
        running.recv().unwrap();
        runner.ScheduleTasks(token, &mut TaskGraph::new());
        let (done, finished) = mpsc::channel();
        let runner = &runner;
        scope.spawn(move || {
            runner.WaitForTasksToFinishRunning(token);
            done.send(()).unwrap();
        });
        let early = finished.recv_timeout(Duration::from_millis(30));
        release.send(()).unwrap();
        assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    let mut completed = Vec::new();
    runner.CollectCompletedTasks(token, &mut completed);
    assert_eq!(completed.len(), 1);
}
