#![feature(allocator_api, btreemap_alloc)]
#![allow(non_snake_case)]

//! Platform-independent browser event-loop scheduling.
//!
//! The embedding communication pump owns blocking and actual wake delivery.
//! `EventLoopEngine` owns task selection and rendering opportunities. Task
//! tokens and payloads are opaque: network, parser, timer and product command
//! meanings stay in the embedding layer. One
//! `NextTurn` call executes at most one complete turn and returns the next wake
//! request to the embedder. The injected executor owns each task's internal
//! lifecycle, including any required microtask checkpoint.

use memory_allocator::MemoryAllocator;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

pub use task_queue::{
    ExecutionContextId, ITaskQueueEngine, ScheduledTask, TaskPriority, TaskQueueEngine, TaskToken,
};

#[derive(Debug)]
pub enum EventLoopMutation<T, F> {
    PostTask(ScheduledTask<T>),
    Wake,
    /// Bind the owner’s ordinary task and queue its initial turn. Input and
    /// frame turns request this task again, independently of resource posts.
    Start {
        context: ExecutionContextId,
        ordinary: fn() -> T,
        sources: usize,
    },
    CancelTask(TaskToken),
    RequestRendering(ExecutionContextId),
    BeginMainFrame {
        context: ExecutionContextId,
        frame: F,
    },
    DestroyContext(ExecutionContextId),
    /// A suspended loop still accepts posts, cancellations and teardown.
    /// The owner resumes it between turns through the same mutation port.
    Suspend,
    Resume,
    Stop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentTask {
    Frame,
    Ordinary,
    Resource,
    UserBlocking,
    Suspend,
    Resume,
    Stop,
}

impl<T> EventLoopMutation<T, T> {
    /// Resource completions each keep a separate turn. Only ordinary and
    /// resource work may wait for the response to a discrete input.
    pub fn command(context: ExecutionContextId, kind: DocumentTask, command: T) -> Self {
        use DocumentTask::*;
        match kind {
            Frame => Self::BeginMainFrame {
                context,
                frame: command,
            },
            Ordinary => Self::Wake,
            Suspend => Self::Suspend,
            Resume => Self::Resume,
            Stop => Self::Stop,
            Resource | UserBlocking => Self::PostTask(ScheduledTask {
                token: TaskToken::Anonymous,
                context,
                priority: if kind == Resource {
                    TaskPriority::Normal
                } else {
                    TaskPriority::UserBlocking
                },
                ready_at: None,
                deferrable_for_rendering: kind == Resource,
                payload: command,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventLoopEffect {
    RequestBeginMainFrame(ExecutionContextId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WakeRequest {
    Now,
    At(Instant),
    None,
    Stop,
}

#[derive(Debug)]
pub struct ApplyResult {
    pub wake: WakeRequest,
    pub effects: Vec<EventLoopEffect>,
}

impl ApplyResult {
    fn Wake(wake: WakeRequest) -> Self {
        Self {
            wake,
            effects: Vec::new(),
        }
    }
}

/// Only the payload crosses threads. The owner itself may be thread-affine.
pub type OwnerTask<S> = Box<dyn FnOnce(&mut S) -> std::io::Result<()> + Send>;

/// Register work on the document owner without teaching the loop which
/// subsystem needs it. Each registration has its own place in the queue.
pub struct TaskSource<S, C> {
    pub priority: TaskPriority,
    pub requested: fn(&S) -> bool,
    pub create: fn() -> C,
}

impl<S, C> TaskSource<S, C> {
    pub fn foreground(requested: fn(&S) -> bool, create: fn() -> C) -> Self {
        Self {
            priority: TaskPriority::Normal,
            requested,
            create,
        }
    }

    pub fn background(requested: fn(&S) -> bool, create: fn() -> C) -> Self {
        Self {
            priority: TaskPriority::Background,
            requested,
            create,
        }
    }
}

/// Facts sampled by the owner after a successful task or frame. The loop
/// uses the completion time so a long turn cannot leave an expired wake.
#[derive(Default)]
pub struct TurnFeedback {
    pub completed_at: Option<Instant>,
    pub deadline: Option<Instant>,
    /// MainThreadSchedulerImpl::OnTaskCompleted for a discrete input task
    /// that expects a main frame (DidHandleInputEventOnMainThread's
    /// is_frame_expected, main_thread_scheduler_impl.cc:1489-1495,
    /// 2840-2846): UseCase::kDiscreteInputResponse disables the deferrable
    /// queues (Policy::IsQueueEnabled, main_thread_scheduler_impl.cc:
    /// 2111-2147, kDeferRendererTasksAfterInput enabled by default) until
    /// the next BeginMainFrame task completes or
    /// UserModel::kDiscreteInputResponseDeadline (50 ms) after the input.
    pub input_response: Option<Instant>,
}

pub trait EventLoopExecutor<T, F> {
    type Error;

    /// Execute one complete task turn. The client owns the task's domain
    /// semantics, including the microtask checkpoint required after a web
    /// task; the scheduler never reaches into Page, DOM or a script runtime.
    fn RunTask(
        &mut self,
        context: ExecutionContextId,
        priority: TaskPriority,
        task: T,
    ) -> Result<(), Self::Error>;

    fn UpdateRendering(&mut self, context: ExecutionContextId, frame: F)
        -> Result<(), Self::Error>;

    /// Enumerate requested sources in registration order. The payload is
    /// constructed only when the source has no outstanding task.
    fn CompleteTurn(
        &mut self,
        _request: &mut dyn FnMut(usize, TaskPriority, fn() -> T),
    ) -> TurnFeedback {
        TurnFeedback::default()
    }
}

/// A single owner calls NextTurn after delivering new work or a deadline.
/// Waiting for that wake remains the renderer's responsibility.
pub trait IEventLoopEngine<T, F, E> {
    fn Apply(&mut self, mutation: EventLoopMutation<T, F>, now: Instant) -> ApplyResult;
    fn NextTurn(
        &mut self,
        now: Instant,
        executor: &mut dyn EventLoopExecutor<T, F, Error = E>,
    ) -> Result<WakeRequest, E>;
}

enum Timer {
    Idle,
    Immediate,
    At(Instant),
}

struct Owner<T> {
    context: ExecutionContextId,
    ordinary: fn() -> T,
    timer: Timer,
    pending: Vec<bool, MemoryAllocator>,
}

impl<T> Owner<T> {
    fn release(&mut self, token: TaskToken) {
        match token {
            TaskToken::Timer => self.timer = Timer::Idle,
            TaskToken::Source(id) => {
                if let Some(pending) = self.pending.get_mut(id) {
                    *pending = false;
                }
            }
            _ => {}
        }
    }
}

/// Frame admission, input response policy and the lifecycle of one event loop.
pub struct EventLoopEngine<T, F> {
    allocator: MemoryAllocator,
    tasks: Box<dyn ITaskQueueEngine<T>>,
    owner: Option<Owner<T>>,
    rendering_requested: BTreeSet<ExecutionContextId, MemoryAllocator>,
    pending_rendering: BTreeMap<ExecutionContextId, F, MemoryAllocator>,
    stopped: bool,
    suspended: bool,
    rendered_last_turn: bool,
    discrete_input_response_deadline: Option<Instant>,
}

impl<T: 'static, F> Default for EventLoopEngine<T, F> {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl<T: 'static, F> EventLoopEngine<T, F> {
    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self::with_allocator(Box::new(TaskQueueEngine::new_in(owner.clone())), owner)
    }
}

impl<T, F> EventLoopEngine<T, F> {
    pub fn new(tasks: Box<dyn ITaskQueueEngine<T>>) -> Self {
        Self::with_allocator(tasks, Default::default())
    }

    pub fn with_allocator(tasks: Box<dyn ITaskQueueEngine<T>>, owner: MemoryAllocator) -> Self {
        Self {
            tasks,
            owner: None,
            allocator: owner.clone(),
            rendering_requested: BTreeSet::new_in(owner.clone()),
            pending_rendering: BTreeMap::new_in(owner),
            stopped: false,
            suspended: false,
            rendered_last_turn: false,
            discrete_input_response_deadline: None,
        }
    }

    pub fn Apply(&mut self, mutation: EventLoopMutation<T, F>, now: Instant) -> ApplyResult {
        use EventLoopMutation::*;
        if self.stopped {
            return ApplyResult::Wake(WakeRequest::Stop);
        }
        let mut effects = Vec::new();
        match mutation {
            Start {
                context,
                ordinary,
                sources,
            } => {
                assert!(self.owner.is_none(), "event loop already bound");
                let mut pending = Vec::new_in(self.allocator.clone());
                pending.resize(sources, false);
                self.owner = Some(Owner {
                    context,
                    ordinary,
                    timer: Timer::Idle,
                    pending,
                });
                self.schedule_ordinary(Timer::Immediate, now);
            }
            Wake => self.schedule_ordinary(Timer::Immediate, now),
            PostTask(task) => self.tasks.PostTask(task, now),
            CancelTask(token) => {
                self.tasks.CancelTask(token);
                if let Some(owner) = &mut self.owner {
                    owner.release(token);
                }
            }
            RequestRendering(context) => {
                if self.rendering_requested.insert(context) {
                    effects.push(EventLoopEffect::RequestBeginMainFrame(context));
                }
            }
            BeginMainFrame { context, frame } => {
                self.rendering_requested.remove(&context);
                // Only a not-yet-started rendering opportunity can be superseded.
                self.pending_rendering.insert(context, frame);
            }
            DestroyContext(context) => {
                self.rendering_requested.remove(&context);
                self.pending_rendering.remove(&context);
                self.tasks.DestroyContext(context);
                if self
                    .owner
                    .as_ref()
                    .is_some_and(|owner| owner.context == context)
                {
                    self.owner = None;
                }
            }
            Suspend => self.suspended = true,
            Resume => self.suspended = false,
            Stop => self.stopped = true,
        }
        ApplyResult {
            wake: self.NextWakeRequest(now),
            effects,
        }
    }

    /// One outstanding ordinary turn per owner. A ready turn supersedes
    /// any timer and remains queued until it actually runs.
    fn schedule_ordinary(&mut self, next: Timer, now: Instant) {
        let Some(owner) = &mut self.owner else { return };
        match (&owner.timer, &next) {
            (Timer::Immediate, _) | (Timer::Idle, Timer::Idle) => return,
            (Timer::At(old), Timer::At(new)) if old == new => return,
            (Timer::At(_), _) => self.tasks.CancelTask(TaskToken::Timer),
            _ => {}
        }
        owner.timer = next;
        let ready_at = match owner.timer {
            Timer::Idle => return,
            Timer::Immediate => None,
            Timer::At(at) => Some(at),
        };
        self.tasks.PostTask(
            ScheduledTask {
                token: TaskToken::Timer,
                context: owner.context,
                priority: TaskPriority::Normal,
                ready_at,
                deferrable_for_rendering: true,
                payload: (owner.ordinary)(),
            },
            now,
        );
    }

    /// One nonblocking turn. Input outranks frames. After a rendering turn,
    /// admit a normal task before another frame so loading cannot starve.
    pub fn NextTurn<E: EventLoopExecutor<T, F> + ?Sized>(
        &mut self,
        now: Instant,
        executor: &mut E,
    ) -> Result<WakeRequest, E::Error> {
        if self.stopped || self.suspended {
            return Ok(self.NextWakeRequest(now));
        }
        let through = if self.pending_rendering.is_empty() {
            TaskPriority::Background
        } else if self.rendered_last_turn {
            TaskPriority::Normal
        } else {
            TaskPriority::UserBlocking
        };
        let deferring = self.deferral(now).is_some();
        let mut result = None;
        self.tasks.RunOne(
            now,
            through,
            deferring,
            &mut |token, context, priority, task| {
                if let Some(owner) = &mut self.owner {
                    owner.release(token);
                }
                let input = priority == TaskPriority::UserBlocking;
                if !input {
                    self.rendered_last_turn = false;
                }
                result = Some(executor.RunTask(context, priority, task).map(|()| input));
            },
        );
        let follow_up = if let Some(result) = result {
            result?
        } else if let Some((context, frame)) = self.pending_rendering.pop_first() {
            self.rendered_last_turn = true;
            self.discrete_input_response_deadline = None;
            executor.UpdateRendering(context, frame)?;
            true
        } else {
            return Ok(self.NextWakeRequest(now));
        };

        if follow_up {
            self.schedule_ordinary(Timer::Immediate, now);
        }
        let feedback = executor.CompleteTurn(&mut |source, priority, create| {
            let Some(owner) = &mut self.owner else { return };
            let Some(pending) = owner.pending.get_mut(source) else {
                return;
            };
            if !*pending {
                *pending = true;
                self.tasks.PostTask(
                    ScheduledTask {
                        token: TaskToken::Source(source),
                        context: owner.context,
                        priority,
                        ready_at: None,
                        deferrable_for_rendering: false,
                        payload: create(),
                    },
                    now,
                );
            }
        });
        let now = feedback.completed_at.unwrap_or(now);
        if let Some(input) = feedback.input_response {
            self.discrete_input_response_deadline = Some(input + Duration::from_millis(50));
        }
        self.schedule_ordinary(feedback.deadline.map_or(Timer::Idle, Timer::At), now);
        Ok(self.NextWakeRequest(now))
    }

    fn deferral(&self, now: Instant) -> Option<Instant> {
        self.discrete_input_response_deadline.filter(|&at| at > now)
    }

    pub fn HasReadyTaskAtOrAbove(&self, priority: TaskPriority, now: Instant) -> bool {
        !self.stopped && !self.suspended && self.tasks.HasReadyTaskAtOrAbove(priority, now)
    }

    pub fn HasPendingRendering(&self) -> bool {
        !self.stopped && !self.pending_rendering.is_empty()
    }

    pub fn NextWakeRequest(&mut self, now: Instant) -> WakeRequest {
        if self.stopped {
            return WakeRequest::Stop;
        }
        if self.suspended {
            return WakeRequest::None;
        }
        let deadline = self.tasks.NextDeadline(now, self.deferral(now));
        match deadline {
            _ if !self.pending_rendering.is_empty() => WakeRequest::Now,
            Some(at) if at <= now => WakeRequest::Now,
            Some(at) => WakeRequest::At(at),
            None => WakeRequest::None,
        }
    }
}

impl<T, F, E> IEventLoopEngine<T, F, E> for EventLoopEngine<T, F> {
    fn Apply(&mut self, mutation: EventLoopMutation<T, F>, now: Instant) -> ApplyResult {
        self.Apply(mutation, now)
    }

    fn NextTurn(
        &mut self,
        now: Instant,
        executor: &mut dyn EventLoopExecutor<T, F, Error = E>,
    ) -> Result<WakeRequest, E> {
        self.NextTurn(now, executor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;
    use std::time::Duration;

    #[derive(Default)]
    struct TestExecutor {
        log: Vec<String>,
    }

    impl EventLoopExecutor<&'static str, u64> for TestExecutor {
        type Error = Infallible;

        fn RunTask(
            &mut self,
            context: ExecutionContextId,
            priority: TaskPriority,
            task: &'static str,
        ) -> Result<(), Self::Error> {
            self.log
                .push(format!("task:{}:{priority:?}:{task}", context.0));
            Ok(())
        }

        fn UpdateRendering(
            &mut self,
            context: ExecutionContextId,
            frame: u64,
        ) -> Result<(), Self::Error> {
            self.log.push(format!("render:{}:{frame}", context.0));
            Ok(())
        }
    }

    fn task(
        id: u64,
        context: u64,
        priority: TaskPriority,
        payload: &'static str,
    ) -> EventLoopMutation<&'static str, u64> {
        EventLoopMutation::PostTask(ScheduledTask {
            token: TaskToken::Id(id),
            context: ExecutionContextId(context),
            priority,
            ready_at: None,
            deferrable_for_rendering: false,
            payload,
        })
    }

    #[test]
    fn suspension_preserves_due_work_and_honors_cancellation_teardown_and_stop() {
        use EventLoopMutation::*;
        let mut engine = EventLoopEngine::new(Box::new(TaskQueueEngine::new()));
        let mut client = TestExecutor::default();
        let start = Instant::now();
        let due = start + Duration::from_secs(1);
        let context = ExecutionContextId(1);
        engine.Apply(Suspend, start);
        engine.Apply(task(1, 1, TaskPriority::Normal, "cancel"), start);
        engine.Apply(CancelTask(TaskToken::Id(1)), start);
        for (id, owner, payload) in [(2, 2, "gone"), (3, 1, "first"), (4, 1, "second")] {
            let result = engine.Apply(
                PostTask(ScheduledTask {
                    token: TaskToken::Id(id),
                    context: ExecutionContextId(owner),
                    priority: TaskPriority::Normal,
                    ready_at: Some(due),
                    deferrable_for_rendering: false,
                    payload,
                }),
                start,
            );
            assert_eq!(result.wake, WakeRequest::None);
        }
        engine.Apply(DestroyContext(ExecutionContextId(2)), start);
        engine.Apply(BeginMainFrame { context, frame: 9 }, start);
        engine.Apply(task(5, 1, TaskPriority::UserBlocking, "input"), start);
        assert_eq!(engine.NextTurn(due, &mut client), Ok(WakeRequest::None));
        assert!(client.log.is_empty());
        assert_eq!(engine.Apply(Resume, due).wake, WakeRequest::Now);
        for count in 1..=4 {
            let wake = engine.NextTurn(due, &mut client).unwrap();
            assert_eq!(client.log.len(), count);
            assert_eq!(
                wake,
                if count < 4 {
                    WakeRequest::Now
                } else {
                    WakeRequest::None
                }
            );
        }
        assert_eq!(
            client.log,
            [
                "task:1:UserBlocking:input",
                "render:1:9",
                "task:1:Normal:first",
                "task:1:Normal:second"
            ]
        );
        engine.Apply(Suspend, due);
        engine.Apply(Stop, due);
        assert_eq!(engine.Apply(Resume, due).wake, WakeRequest::Stop);
        assert_eq!(engine.NextTurn(due, &mut client), Ok(WakeRequest::Stop));
    }

    #[test]
    fn ready_queue_capacity_belongs_to_its_own_loop() {
        let owner = MemoryAllocator::new("EventLoop");
        let now = Instant::now();
        let mut engine = EventLoopEngine::new_in(owner.clone());
        engine.Apply(task(1, 7, TaskPriority::Normal, "a"), now);
        let live = owner.stats().unwrap().live_bytes;
        assert!(live > 0);
        engine.NextTurn(now, &mut TestExecutor::default()).unwrap();
        // Emptying a queue retains the allocation for the next task.
        assert_eq!(owner.stats().unwrap().live_bytes, live);
        drop(engine);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn one_wake_runs_one_complete_task_turn() {
        let now = Instant::now();
        let mut engine = EventLoopEngine::default();
        engine.Apply(task(1, 7, TaskPriority::Normal, "a"), now);
        engine.Apply(task(2, 7, TaskPriority::Normal, "b"), now);
        let mut client = TestExecutor::default();

        assert_eq!(engine.NextTurn(now, &mut client), Ok(WakeRequest::Now));
        assert_eq!(client.log, ["task:7:Normal:a"]);
        assert_eq!(engine.NextTurn(now, &mut client), Ok(WakeRequest::None));
        assert_eq!(client.log, ["task:7:Normal:a", "task:7:Normal:b"]);
    }

    #[test]
    fn input_precedes_rendering_and_regular_tasks() {
        let now = Instant::now();
        let mut engine = EventLoopEngine::default();
        engine.Apply(task(1, 1, TaskPriority::Normal, "ordinary"), now);
        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(1),
                frame: 10,
            },
            now,
        );
        engine.Apply(task(2, 1, TaskPriority::UserBlocking, "input"), now);
        let mut client = TestExecutor::default();

        engine.NextTurn(now, &mut client).unwrap();
        engine.NextTurn(now, &mut client).unwrap();
        engine.NextTurn(now, &mut client).unwrap();
        assert_eq!(
            client.log,
            [
                "task:1:UserBlocking:input",
                "render:1:10",
                "task:1:Normal:ordinary"
            ]
        );
    }

    #[test]
    fn continuous_rendering_does_not_starve_regular_tasks() {
        let now = Instant::now();
        let mut engine = EventLoopEngine::default();
        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(1),
                frame: 10,
            },
            now,
        );
        let mut client = TestExecutor::default();
        engine.NextTurn(now, &mut client).unwrap();

        engine.Apply(task(1, 1, TaskPriority::Normal, "resource"), now);
        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(1),
                frame: 11,
            },
            now,
        );
        engine.NextTurn(now, &mut client).unwrap();
        engine.NextTurn(now, &mut client).unwrap();

        assert_eq!(
            client.log,
            ["render:1:10", "task:1:Normal:resource", "render:1:11"]
        );
    }

    #[test]
    fn request_and_not_started_frames_are_coalesced() {
        let now = Instant::now();
        let mut engine: EventLoopEngine<&'static str, u64> = EventLoopEngine::default();
        let first = engine.Apply(
            EventLoopMutation::RequestRendering(ExecutionContextId(4)),
            now,
        );
        let duplicate = engine.Apply(
            EventLoopMutation::RequestRendering(ExecutionContextId(4)),
            now,
        );
        assert_eq!(
            first.effects,
            [EventLoopEffect::RequestBeginMainFrame(ExecutionContextId(
                4
            ))]
        );
        assert!(duplicate.effects.is_empty());

        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(4),
                frame: 20,
            },
            now,
        );
        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(4),
                frame: 21,
            },
            now,
        );
        let mut client = TestExecutor::default();
        assert_eq!(engine.NextTurn(now, &mut client), Ok(WakeRequest::None));
        assert_eq!(client.log, ["render:4:21"]);
    }

    #[test]
    fn delayed_and_cancelled_tasks_do_not_poll() {
        let now = Instant::now();
        let due = now + Duration::from_millis(25);
        let mut engine = EventLoopEngine::default();
        let applied = engine.Apply(
            EventLoopMutation::PostTask(ScheduledTask {
                token: TaskToken::Id(9),
                context: ExecutionContextId(1),
                priority: TaskPriority::Normal,
                ready_at: Some(due),
                deferrable_for_rendering: false,
                payload: "timer",
            }),
            now,
        );
        assert_eq!(applied.wake, WakeRequest::At(due));
        engine.Apply(EventLoopMutation::CancelTask(TaskToken::Id(9)), now);
        let mut client = TestExecutor::default();
        assert_eq!(engine.NextTurn(due, &mut client), Ok(WakeRequest::None));
        assert!(client.log.is_empty());
    }
}
