//! The worker thread's own task queues (Chromium platform/scheduler/worker:
//! NonMainThreadSchedulerBase over base::sequence_manager, worker_scheduler_
//! impl.cc and non_main_thread_task_queue.cc at 6c1d401f): the thread's
//! EnqueueOrder generator (SequenceManagerImpl's `enqueue_order_generator_`),
//! the tasks the global scope posts to its own task runners (the Web Locks
//! answers on TaskType::kWebLocks, the LockManager / PermissionService /
//! QuotaManagerHost replies) and the web scheduling task queues of
//! scheduler.postTask and scheduler.yield (WorkerSchedulerImpl::
//! CreateWebSchedulingTaskQueue).
//!
//! The worker loop (`worker_thread`) selects among these and its other task
//! sources by TaskPriority, then by the oldest EnqueueOrder
//! (TaskQueueSelector). A web scheduling queue's TaskPriority follows its
//! WebSchedulingPriority and queue type (NonMainThreadTaskQueue::
//! OnWebSchedulingPriorityChanged): user-blocking above the worker's normal
//! task queues, user-visible with them, background below them, each
//! continuation queue one step above its priority's task queue.

use dom_values::task_attribution::{TaskAttributionInfo, TaskAttributionTaskState};
use javascript::javascript_runtime::{JavaScriptFunction, JavaScriptHostRuntime};
use std::any::Any;
use std::cell::{Cell, RefCell};
use foundation::IdMap;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A task the global scope posted to its own task runner; it runs with the
/// worker loop's host runtime.
pub type PostedTask = Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>;

/// The selection class of a web scheduling queue: its TaskPriority
/// (non_main_thread_task_queue.cc OnWebSchedulingPriorityChanged):
/// kHighPriorityContinuation (0), kHighPriority (1),
/// kNormalPriorityContinuation (2), kNormalPriority (3),
/// kLowPriorityContinuation (4), kLowPriority (5). Lower runs first; the
/// worker's other task queues are kNormalPriority (3). `priority` is the
/// WebSchedulingPriority's index (0 user-blocking, 1 user-visible, 2
/// background).
pub fn WebSchedulingClass(priority: u8, continuation: bool) -> u8 {
    priority.min(2) * 2 + u8::from(!continuation)
}

/// The normal TaskPriority (kNormalPriority) of the worker's task queues.
pub const NORMAL_CLASS: u8 = 3;

/// One WebSchedulingTaskQueue: its current priority (WebSchedulingTaskQueue::
/// SetPriority) and its queue type (kContinuationQueue for scheduler.yield()).
struct WebSchedulingQueue {
    priority: u8,
    continuation: bool,
}

/// A DOMTask or DOMTaskContinuation posted to a web scheduling queue.
struct WebSchedulingTask {
    id: u64,
    queue: u64,
    ready_at: Instant,
    /// Its EnqueueOrder: at posting, or when its delay expires
    /// (MoveReadyDelayedTasksToWorkQueue).
    enqueue_order: Option<u64>,
    run: JavaScriptFunction,
    context: Option<JavaScriptFunction>,
    parent: Option<Rc<TaskAttributionInfo>>,
}

/// A selected web scheduling task: the bootstrap's task body, the
/// SchedulerTaskContext the task runs in (its abort and priority sources,
/// which scheduler.yield() inherits) and the posting task's attribution.
pub struct ScheduledWebSchedulingTask {
    pub run: JavaScriptFunction,
    pub context: Option<JavaScriptFunction>,
    pub parent: Option<Rc<TaskAttributionInfo>>,
    pub continuation: bool,
}

/// SchedulerTaskContext (scheduler_task_context.h) of a worker postTask
/// task: the bootstrap's closure over its abort and priority sources.
pub struct WorkerSchedulerTaskContext {
    pub context: JavaScriptFunction,
}

/// WebSchedulingTaskState (web_scheduling_task_state.cc): the task state a
/// worker DOMTask runs its callback in.
pub struct WorkerSchedulingTaskState {
    pub parent: Option<Rc<TaskAttributionInfo>>,
    pub context: Rc<WorkerSchedulerTaskContext>,
}

impl TaskAttributionTaskState for WorkerSchedulingTaskState {
    fn GetTaskAttributionInfo(&self) -> Option<Rc<TaskAttributionInfo>> {
        self.parent.clone()
    }
    fn GetSchedulerTaskContext(&self) -> Option<Rc<dyn Any>> {
        Some(self.context.clone())
    }
}

/// The worker thread's task queues (see the module documentation).
pub struct WorkerTaskQueue {
    next_order: Cell<u64>,
    posted: RefCell<VecDeque<(u64, PostedTask)>>,
    queues: RefCell<IdMap<u64, WebSchedulingQueue>>,
    next_queue: Cell<u64>,
    web_scheduling: RefCell<Vec<WebSchedulingTask>>,
    next_task: Cell<u64>,
}

impl Default for WorkerTaskQueue {
    fn default() -> Self {
        Self {
            next_order: Cell::new(1),
            posted: RefCell::new(VecDeque::new()),
            queues: RefCell::new(IdMap::new()),
            next_queue: Cell::new(0),
            web_scheduling: RefCell::new(Vec::new()),
            next_task: Cell::new(0),
        }
    }
}

impl WorkerTaskQueue {
    /// The thread's next EnqueueOrder: taken when an immediate task is
    /// posted, when a delayed task becomes ready, and when the loop first
    /// sees a task another thread posted.
    pub fn NextEnqueueOrder(&self) -> u64 {
        let order = self.next_order.get();
        self.next_order.set(order + 1);
        order
    }

    /// PostTask on one of the global scope's own (kNormalPriority) task
    /// runners.
    pub fn Post(&self, task: PostedTask) {
        let order = self.NextEnqueueOrder();
        self.posted.borrow_mut().push_back((order, task));
    }

    /// The EnqueueOrder of the oldest posted task.
    pub fn FrontPostedOrder(&self) -> Option<u64> {
        self.posted.borrow().front().map(|(order, _)| *order)
    }

    pub fn TakePosted(&self) -> Option<PostedTask> {
        self.posted.borrow_mut().pop_front().map(|(_, task)| task)
    }

    /// WorkerSchedulerImpl::CreateWebSchedulingTaskQueue of `priority`
    /// (0 user-blocking, 1 user-visible, 2 background) and queue type.
    pub fn CreateWebSchedulingQueue(&self, priority: u8, continuation: bool) -> u64 {
        let id = self.next_queue.get() + 1;
        self.next_queue.set(id);
        self.queues.borrow_mut().insert(
            id,
            WebSchedulingQueue {
                priority: priority.min(2),
                continuation,
            },
        );
        id
    }

    /// WebSchedulingTaskQueue::SetPriority (DOMScheduler::
    /// OnPriorityChange): the queue's tasks select at the new priority.
    pub fn SetWebSchedulingPriority(&self, queue: u64, priority: u8) {
        if let Some(queue) = self.queues.borrow_mut().get_mut(&queue) {
            queue.priority = priority.min(2);
        }
    }

    /// The queue's owner (its TaskSignal) was collected.
    pub fn ReleaseWebSchedulingQueue(&self, queue: u64) {
        self.queues.borrow_mut().remove(&queue);
    }

    /// PostDelayedCancellableTask on web scheduling queue `queue`: returns
    /// the task's handle.
    pub fn PostWebSchedulingTask(
        &self,
        queue: u64,
        delay_ms: u64,
        run: JavaScriptFunction,
        context: Option<JavaScriptFunction>,
        parent: Option<Rc<TaskAttributionInfo>>,
    ) -> u64 {
        let id = self.next_task.get() + 1;
        self.next_task.set(id);
        let now = Instant::now();
        let ready_at = now
            .checked_add(Duration::from_millis(delay_ms))
            .unwrap_or(now + Duration::from_secs(86400 * 365));
        let enqueue_order = (delay_ms == 0).then(|| self.NextEnqueueOrder());
        self.web_scheduling.borrow_mut().push(WebSchedulingTask {
            id,
            queue,
            ready_at,
            enqueue_order,
            run,
            context,
            parent,
        });
        id
    }

    /// TaskHandle::Cancel. The task is dropped after the queue's borrow.
    pub fn CancelWebSchedulingTask(&self, id: u64) {
        let removed = {
            let mut tasks = self.web_scheduling.borrow_mut();
            tasks
                .iter()
                .position(|task| task.id == id)
                .map(|index| tasks.remove(index))
        };
        drop(removed);
    }

    /// The selection class of `task` (a released queue selects as
    /// user-visible).
    fn Class(queues: &IdMap<u64, WebSchedulingQueue>, task: &WebSchedulingTask) -> (u8, bool) {
        match queues.get(&task.queue) {
            Some(queue) => (WebSchedulingClass(queue.priority, queue.continuation), queue.continuation),
            None => (NORMAL_CLASS, false),
        }
    }

    /// TaskQueueSelector among the ready web scheduling tasks whose class
    /// `admit` accepts: the lowest class (highest TaskPriority), then the
    /// oldest EnqueueOrder. Returns (class, order, index).
    fn Select(&self, now: Instant, admit: &dyn Fn(u8) -> bool) -> Option<(u8, u64, usize)> {
        let queues = self.queues.borrow();
        let mut best: Option<(u8, u64, usize)> = None;
        for (index, task) in self.web_scheduling.borrow().iter().enumerate() {
            if task.ready_at > now {
                continue;
            }
            let (class, _) = Self::Class(&queues, task);
            if !admit(class) {
                continue;
            }
            let order = task.enqueue_order.unwrap_or(u64::MAX);
            if best.is_none_or(|(c, o, _)| (class, order) < (c, o)) {
                best = Some((class, order, index));
            }
        }
        best
    }

    /// The EnqueueOrder of the task [`Self::TakeWebSchedulingTask`] takes
    /// with `admit`.
    pub fn FrontWebSchedulingOrder(&self, now: Instant, admit: &dyn Fn(u8) -> bool) -> Option<u64> {
        self.Select(now, admit).map(|(_, order, _)| order)
    }

    /// Take the web scheduling task the selector chooses among the classes
    /// `admit` accepts.
    pub fn TakeWebSchedulingTask(
        &self,
        now: Instant,
        admit: &dyn Fn(u8) -> bool,
    ) -> Option<ScheduledWebSchedulingTask> {
        let (_, _, index) = self.Select(now, admit)?;
        let task = self.web_scheduling.borrow_mut().remove(index);
        let continuation = Self::Class(&self.queues.borrow(), &task).1;
        Some(ScheduledWebSchedulingTask {
            run: task.run,
            context: task.context,
            parent: task.parent,
            continuation,
        })
    }

    /// The delayed web scheduling tasks that became due without an
    /// EnqueueOrder yet: (due time, task id).
    pub fn DueUnordered(&self, now: Instant) -> Vec<(Instant, u64)> {
        self.web_scheduling
            .borrow()
            .iter()
            .filter(|task| task.enqueue_order.is_none() && task.ready_at <= now)
            .map(|task| (task.ready_at, task.id))
            .collect()
    }

    /// Give due task `id` its EnqueueOrder.
    pub fn SetDueOrder(&self, id: u64, order: u64) {
        if let Some(task) = self.web_scheduling.borrow_mut().iter_mut().find(|task| task.id == id) {
            task.enqueue_order.get_or_insert(order);
        }
    }

    /// The earliest time a web scheduling task becomes ready.
    pub fn NextWebSchedulingDeadline(&self) -> Option<Instant> {
        self.web_scheduling.borrow().iter().map(|task| task.ready_at).min()
    }

    /// The global scope's teardown: every queued task and its script values
    /// go before the realm.
    pub fn Clear(&self) {
        let posted = std::mem::take(&mut *self.posted.borrow_mut());
        drop(posted);
        let tasks = std::mem::take(&mut *self.web_scheduling.borrow_mut());
        drop(tasks);
        self.queues.borrow_mut().clear();
    }
}
