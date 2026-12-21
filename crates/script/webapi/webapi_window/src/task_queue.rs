//! The Window's host task source: native tasks Page, DOM and the Window
//! bindings post to the frame's task runner (Blink
//! ExecutionContext::GetTaskRunner / LocalDOMWindow task sources). Moved from
//! crates/script/webapi/webapi/src/window_bindings.rs. The facade's Window bindings
//! own the round-robin selection between this queue, network completions and
//! timers (`RunTaskTurn`); this module owns the tasks and their readiness.

use javascript::javascript_runtime::{JavaScriptRealm, JavaScriptRuntime};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

// Rust borrow adapter for the Page-owned runtime captured by C++ host tasks.
// The task receives the turn's active runtime after the Window borrow is released.
pub type RuntimeTask = Box<dyn FnOnce(&mut dyn JavaScriptRuntime, &JavaScriptRealm)>;
pub type RuntimeTaskReady = Rc<dyn Fn(&mut dyn JavaScriptRuntime, &JavaScriptRealm) -> bool>;

struct AbortTimeoutCancellation(Rc<RefCell<Option<RuntimeTask>>>);
impl interaction::abort::CancellableAbortTask
    for AbortTimeoutCancellation
{
    fn Cancel(&self) {
        self.0.borrow_mut().take();
    }
}

pub enum HostTaskCallback {
    Plain(Box<dyn FnOnce()>),
    WithRuntime(RuntimeTask),
}
#[derive(Clone)]
pub enum HostTaskReady {
    Plain(Rc<dyn Fn() -> bool>),
    WithRuntime(RuntimeTaskReady),
}
struct HostTask {
    identity: Option<u64>,
    ready_at: Option<Instant>,
    never_ready: bool,
    run: Option<HostTaskCallback>,
    ready: Option<HostTaskReady>,
    /// A readiness gate a task turn already saw open (`NoteGate`): the
    /// task is runnable without asking again, and the loop's next deadline
    /// is now.
    known_ready: bool,
    /// Whether a task turn asked the readiness gate since the task was
    /// posted. A gate no turn asked yet (posted outside a task turn, its
    /// producer possibly finished already) makes the next deadline now, so
    /// one turn asks it; after that only the producer's wake does.
    gate_checked: bool,
}

/// What task selection reads about one queued task without running it.
pub struct HostTaskReadiness {
    pub ready: Option<HostTaskReady>,
    pub ready_at: Option<Instant>,
    pub never_ready: bool,
    pub known_ready: bool,
    pub gate_checked: bool,
}

/// One cross-thread task source of the Window: another thread posts its
/// tasks' data into a queue it shares with the source and wakes the
/// document thread (PostCrossThreadTask onto the Window's task runner,
/// platform/scheduler/public/post_cross_thread_task.h; the base
/// SequencedTaskRunner's incoming queue). At the start of the Window's next
/// turn `take` moves every posted entry onto this queue as an ordinary task
/// (`WindowTaskQueue::TakeCrossThreadTasks`). `has_posted` only reads the
/// shared queue; neither runs script.
struct CrossThreadSource {
    id: u64,
    has_posted: Rc<dyn Fn() -> bool>,
    take: Rc<dyn Fn()>,
}

/// The current WebSchedulingPriority of a WebSchedulingTaskQueue, read at
/// task selection (a dynamic-priority queue follows its TaskSignal's
/// priority, DOMScheduler::OnPriorityChange -> SetPriority): 0
/// user-blocking, 1 user-visible, 2 background.
pub type WebSchedulingPrioritySource = Rc<dyn Fn() -> u8>;

/// One task posted to a WebSchedulingTaskQueue of the frame
/// (FrameSchedulerImpl::CreateWebSchedulingTaskQueue; scheduler.postTask's
/// DOMTask and scheduler.yield's DOMTaskContinuation).
struct WebSchedulingTask {
    id: u64,
    priority: WebSchedulingPrioritySource,
    /// WebSchedulingQueueType::kContinuationQueue (scheduler.yield()).
    continuation: bool,
    ready_at: Instant,
    run: Option<RuntimeTask>,
}

/// The selection class of a web scheduling task: Blink's TaskPriority of
/// its queue (frame_scheduler_impl.cc:1166-1181, ComputePriority of a
/// WebSchedulingTaskQueue): kHighPriorityContinuation (0), kHighPriority
/// (1), kNormalPriorityContinuation (2), kNormalPriority (3),
/// kLowPriorityContinuation (4), kLowPriority (5). Lower runs first.
pub fn WebSchedulingClass(priority: u8, continuation: bool) -> u8 {
    priority.min(2) * 2 + u8::from(!continuation)
}

#[derive(Default)]
struct WindowTaskQueueState {
    host_tasks: Vec<HostTask>,
    next_host_task: u64,
    cross_thread_sources: Vec<CrossThreadSource>,
    next_cross_thread_source: u64,
    web_scheduling: Vec<WebSchedulingTask>,
    next_web_scheduling_task: u64,
}

/// The Window's task runner (Blink `ExecutionContext::GetTaskRunner(TaskType)`
/// returns a `scoped_refptr<base::SingleThreadTaskRunner>` that posters hold
/// on their own). A clone is a handle to the same ordered queue, so a poster
/// never goes through the Window bindings: a native task posted while a
/// script call holds the Window (FormController::ScheduleRestore reached
/// from the layout update of `window.scrollTo`) lands in the queue the
/// Window's task turn selects from. Every borrow of the queue state is
/// released before a task, readiness callback or dropped payload runs.
#[derive(Clone, Default)]
pub struct WindowTaskQueue(Rc<RefCell<WindowTaskQueueState>>);

impl WindowTaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a cross-thread task source (see `CrossThreadSource`); the
    /// returned id unregisters it. The posting thread wakes the document
    /// thread's event loop itself, so no source is polled on a timer: it is
    /// read only when the loop runs a turn or asks for its next deadline.
    pub fn RegisterCrossThreadSource(&self, has_posted: Rc<dyn Fn() -> bool>, take: Rc<dyn Fn()>) -> u64 {
        let mut state = self.0.borrow_mut();
        state.next_cross_thread_source += 1;
        let id = state.next_cross_thread_source;
        state.cross_thread_sources.push(CrossThreadSource {
            id,
            has_posted,
            take,
        });
        id
    }

    pub fn UnregisterCrossThreadSource(&self, id: u64) {
        let removed = {
            let mut state = self.0.borrow_mut();
            let index = state.cross_thread_sources.iter().position(|source| source.id == id);
            index.map(|index| state.cross_thread_sources.remove(index))
        };
        // The source's callbacks drop after the queue borrow is released.
        drop(removed);
    }

    /// Whether another thread posted a task this Window has not taken yet.
    pub fn HasCrossThreadTasks(&self) -> bool {
        let sources: Vec<Rc<dyn Fn() -> bool>> = self
            .0
            .borrow()
            .cross_thread_sources
            .iter()
            .map(|source| source.has_posted.clone())
            .collect();
        sources.iter().any(|has_posted| has_posted())
    }

    /// Move every cross-thread posted task onto this queue (each source's
    /// `take` posts one ordinary task per entry, in posting order).
    pub fn TakeCrossThreadTasks(&self) {
        let sources: Vec<(Rc<dyn Fn() -> bool>, Rc<dyn Fn()>)> = self
            .0
            .borrow()
            .cross_thread_sources
            .iter()
            .map(|source| (source.has_posted.clone(), source.take.clone()))
            .collect();
        for (has_posted, take) in sources {
            if has_posted() {
                take();
            }
        }
    }

    fn Push(&self, task: HostTask) {
        self.0.borrow_mut().host_tasks.push(task);
    }

    pub fn EnqueueTask(&self, task: Box<dyn FnOnce()>, ready: Option<Rc<dyn Fn() -> bool>>) {
        self.Push(HostTask {
            identity: None,
            ready_at: None,
            never_ready: false,
            known_ready: false,
            gate_checked: false,
            run: Some(HostTaskCallback::Plain(task)),
            ready: ready.map(HostTaskReady::Plain),
        });
    }

    /// Cancellable native task on the same Window task source. EventHandler
    /// timers are task-runner timers, so DOMTimer's nesting clamp does not apply.
    pub fn EnqueueDelayedNativeTask(&self, delay: Duration, task: Box<dyn FnOnce()>) -> u64 {
        let mut state = self.0.borrow_mut();
        let identity = state.next_host_task;
        state.next_host_task = identity
            .checked_add(1)
            .expect("native Window task identity");
        state.host_tasks.push(HostTask {
            identity: Some(identity),
            ready_at: Some(Instant::now() + delay),
            never_ready: false,
            known_ready: false,
            gate_checked: false,
            run: Some(HostTaskCallback::Plain(task)),
            ready: None,
        });
        identity
    }

    /// AbortSignal::timeout uses the same Window task source with a
    /// cancellable callback payload, released synchronously on cancellation.
    pub fn EnqueueAbortTimeout(
        &self,
        delay: Duration,
        callback: RuntimeTask,
    ) -> Rc<dyn interaction::abort::CancellableAbortTask> {
        let callback = Rc::new(RefCell::new(Some(callback)));
        let captured = callback.clone();
        let ready_at = Instant::now().checked_add(delay);
        self.Push(HostTask {
            identity: None,
            ready_at,
            never_ready: ready_at.is_none(),
            known_ready: false,
            gate_checked: false,
            run: Some(HostTaskCallback::WithRuntime(Box::new(
                move |runtime, realm| {
                    let callback = captured.borrow_mut().take();
                    if let Some(callback) = callback {
                        callback(runtime, realm);
                    }
                },
            ))),
            ready: None,
        });
        Rc::new(AbortTimeoutCancellation(callback))
    }

    /// WebSchedulingTaskQueue::GetTaskRunner()->PostDelayedTask
    /// (DOMTask's constructor, dom_task.cc; DOMTaskContinuation,
    /// dom_task_continuation.cc): `task` becomes runnable after `delay` and
    /// is selected by its queue's current priority ([`WebSchedulingClass`]).
    /// The returned id cancels it (TaskHandle::Cancel).
    pub fn PostWebSchedulingTask(
        &self,
        priority: WebSchedulingPrioritySource,
        delay: Duration,
        continuation: bool,
        task: RuntimeTask,
    ) -> u64 {
        let mut state = self.0.borrow_mut();
        state.next_web_scheduling_task += 1;
        let id = state.next_web_scheduling_task;
        let now = Instant::now();
        state.web_scheduling.push(WebSchedulingTask {
            id,
            priority,
            continuation,
            ready_at: now.checked_add(delay).unwrap_or(now + Duration::from_secs(86400 * 365)),
            run: Some(task),
        });
        id
    }

    /// TaskHandle::Cancel of a posted web scheduling task.
    pub fn CancelWebSchedulingTask(&self, id: u64) {
        let cancelled = {
            let mut state = self.0.borrow_mut();
            let index = state.web_scheduling.iter().position(|task| task.id == id);
            index.map(|index| state.web_scheduling.remove(index))
        };
        drop(cancelled);
    }

    /// The SequenceManager's selection among the ready web scheduling
    /// tasks whose class `admit` accepts: the lowest class (highest
    /// TaskPriority), then the oldest posted (each queue is FIFO and equal
    /// priorities select by enqueue order).
    pub fn TakeWebSchedulingTask(&self, now: Instant, admit: &dyn Fn(u8) -> bool) -> Option<RuntimeTask> {
        let mut state = self.0.borrow_mut();
        let mut best: Option<(u8, u64, usize)> = None;
        for (index, task) in state.web_scheduling.iter().enumerate() {
            if task.ready_at > now {
                continue;
            }
            let class = WebSchedulingClass((task.priority)(), task.continuation);
            if !admit(class) {
                continue;
            }
            if best.is_none_or(|(c, id, _)| (class, task.id) < (c, id)) {
                best = Some((class, task.id, index));
            }
        }
        let (_, _, index) = best?;
        state.web_scheduling.remove(index).run
    }

    /// The earliest time a web scheduling task becomes ready.
    fn NextWebSchedulingDeadline(&self) -> Option<Instant> {
        self.0.borrow().web_scheduling.iter().map(|task| task.ready_at).min()
    }

    /// Whether a web scheduling task is posted (ready or delayed).
    pub fn HasWebSchedulingTasks(&self) -> bool {
        !self.0.borrow().web_scheduling.is_empty()
    }

    pub fn CancelNativeTask(&self, identity: u64) {
        let cancelled = {
            let mut state = self.0.borrow_mut();
            let index = state
                .host_tasks
                .iter()
                .position(|task| task.identity == Some(identity));
            index.map(|index| state.host_tasks.remove(index))
        };
        // The cancelled payload drops after the queue borrow is released.
        drop(cancelled);
    }

    // cpp: webapi/window_bindings.cc:354-360
    // Same host queue/readiness as EnqueueTask. Explicit runtime reborrowing
    // replaces C++ Page::Impl's retained JavaScriptRuntime pointer.
    pub fn EnqueueTaskWithRuntime(&self, task: RuntimeTask, ready: Option<Rc<dyn Fn() -> bool>>) {
        self.Push(HostTask {
            identity: None,
            ready_at: None,
            never_ready: false,
            known_ready: false,
            gate_checked: false,
            run: Some(HostTaskCallback::WithRuntime(task)),
            ready: ready.map(HostTaskReady::Plain),
        });
    }

    /// Prepare/poll runtime-owned resources before a task becomes runnable.
    /// Called without a Window borrow. Readiness must not execute page script.
    pub fn EnqueueTaskWithRuntimeReadiness(&self, task: RuntimeTask, ready: RuntimeTaskReady) {
        self.Push(HostTask {
            identity: None,
            ready_at: None,
            never_ready: false,
            known_ready: false,
            gate_checked: false,
            run: Some(HostTaskCallback::WithRuntime(task)),
            ready: Some(HostTaskReady::WithRuntime(ready)),
        });
    }

    /// The host-task part of the Window's next wake: a task is due at its
    /// delay, or now when it is ready. A task whose readiness gate a turn
    /// saw closed sets no deadline: the gate's producer (a resource load, an
    /// off-thread compile) wakes the document thread when it completes, as
    /// Blink's PendingScript::PendingScriptFinished posts the script's task
    /// only then (pending_script.cc), and that turn's readiness check
    /// (`NoteGate`) makes the task runnable. A gate no turn asked yet is
    /// asked by the next turn (now). Nothing is polled on a timer.
    pub fn NextDeadline(&self, now: Instant) -> Option<Instant> {
        let mut wake: Option<Instant> = None;
        let mut index = 0;
        // A plain readiness callback runs without the queue borrow, so it
        // may post to this queue.
        while let Some(HostTaskReadiness {
            ready,
            ready_at,
            never_ready,
            known_ready,
            gate_checked,
        }) = self.ReadinessAt(index)
        {
            index += 1;
            if never_ready {
                continue;
            }
            let due = if let Some(due) = ready_at.filter(|due| *due > now) {
                due
            } else {
                let ready = known_ready
                    || match &ready {
                        None => true,
                        Some(HostTaskReady::Plain(ready)) => ready(),
                        // Asked by the task turn, which has the runtime.
                        Some(HostTaskReady::WithRuntime(_)) => !gate_checked,
                    };
                if !ready {
                    continue;
                }
                now
            };
            wake = Some(wake.map_or(due, |current| current.min(due)));
        }
        // The web scheduling queues' tasks at their delay (now when ready).
        if let Some(due) = self.NextWebSchedulingDeadline() {
            let due = due.max(now);
            wake = Some(wake.map_or(due, |current| current.min(due)));
        }
        wake
    }

    /// Whether a due task waits on a readiness gate no turn has seen open.
    /// Only the bounded `RunFor` helper, which blocks its thread without an
    /// event loop to deliver the gate producers' wakes, re-checks these.
    pub fn HasUnreadyGatedTasks(&self, now: Instant) -> bool {
        self.0.borrow().host_tasks.iter().any(|task| {
            !task.never_ready
                && !task.known_ready
                && task.ready.is_some()
                && task.ready_at.is_none_or(|due| due <= now)
        })
    }

    /// A task turn asked the readiness gate of the task at `index`, which
    /// was `open` or not.
    pub fn NoteGate(&self, index: usize, open: bool) {
        if let Some(task) = self.0.borrow_mut().host_tasks.get_mut(index) {
            task.gate_checked = true;
            task.known_ready |= open;
        }
    }

    /// Readiness inputs of the task at `index`, read without running any
    /// readiness callback (they may reenter the Window).
    pub fn ReadinessAt(&self, index: usize) -> Option<HostTaskReadiness> {
        self.0.borrow().host_tasks.get(index).map(|t| HostTaskReadiness {
            ready: t.ready.clone(),
            ready_at: t.ready_at,
            never_ready: t.never_ready,
            known_ready: t.known_ready,
            gate_checked: t.gate_checked,
        })
    }

    /// Remove the selected task and return its callback.
    pub fn TakeAt(&self, index: usize) -> HostTaskCallback {
        let task = self.0.borrow_mut().host_tasks.remove(index);
        task.run.unwrap()
    }

    pub fn IsEmpty(&self) -> bool {
        let state = self.0.borrow();
        state.host_tasks.is_empty() && state.web_scheduling.is_empty()
    }

    pub fn Clear(&self) {
        let (cleared, sources, web_scheduling) = {
            let mut state = self.0.borrow_mut();
            (
                std::mem::take(&mut state.host_tasks),
                std::mem::take(&mut state.cross_thread_sources),
                std::mem::take(&mut state.web_scheduling),
            )
        };
        // The stopped tasks and sources drop after the queue borrow is
        // released.
        drop(cleared);
        drop(sources);
        drop(web_scheduling);
    }
}
