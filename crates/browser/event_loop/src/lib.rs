#![feature(allocator_api, btreemap_alloc)]
#![allow(non_snake_case)]

//! Platform-independent browser event-loop scheduling.
//!
//! The embedding communication pump owns blocking and actual wake delivery.
//! `EventLoopEngine` owns task selection and rendering opportunities. Task
//! tokens and payloads are opaque: network, parser, timer and product command
//! meanings stay in the embedding layer. One
//! `OnWake` call executes at most one complete turn and returns the next wake
//! request to the embedder. The injected executor owns each task's internal
//! lifecycle, including any required microtask checkpoint.

use memory_allocator::MemoryAllocator;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExecutionContextId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TaskToken(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum TaskPriority {
    UserBlocking = 0,
    Normal = 1,
    Background = 2,
}

impl TaskPriority {
    const COUNT: usize = 3;

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug)]
pub struct ScheduledTask<T> {
    pub token: TaskToken,
    pub context: ExecutionContextId,
    pub priority: TaskPriority,
    pub ready_at: Option<Instant>,
    /// MainThreadTaskQueue::CanBeDeferredForRendering: the frame task queues
    /// FrameSchedulerImpl::ComputeCanBeDeferredForRendering marks deferrable
    /// (frame_scheduler_impl.cc:1442-1480; the default kAllTypes policy,
    /// blink/common/features.cc kTaskDeferralPolicyParam). DevTools and
    /// input work is never deferred.
    pub deferrable_for_rendering: bool,
    pub payload: T,
}

#[derive(Debug)]
pub enum EventLoopMutation<T, F> {
    PostTask(ScheduledTask<T>),
    /// MainThreadSchedulerImpl::OnTaskCompleted for a discrete input task
    /// that expects a main frame (DidHandleInputEventOnMainThread's
    /// is_frame_expected, main_thread_scheduler_impl.cc:1489-1495,
    /// 2840-2846): UseCase::kDiscreteInputResponse disables the deferrable
    /// queues (Policy::IsQueueEnabled, main_thread_scheduler_impl.cc:
    /// 2111-2147, kDeferRendererTasksAfterInput enabled by default) until
    /// the next BeginMainFrame task completes or
    /// UserModel::kDiscreteInputResponseDeadline (50 ms) after the input.
    DidProcessDiscreteInputResponse { deadline: Instant },
    CancelTask(TaskToken),
    RequestRendering(ExecutionContextId),
    BeginMainFrame {
        context: ExecutionContextId,
        frame: F,
    },
    DestroyContext(ExecutionContextId),
    Stop,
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
}

struct ReadyTask<T> {
    token: TaskToken,
    context: ExecutionContextId,
    deferrable_for_rendering: bool,
    payload: T,
}

struct DelayedTask<T> {
    token: TaskToken,
    context: ExecutionContextId,
    priority: TaskPriority,
    deferrable_for_rendering: bool,
    payload: T,
}

/// Scheduling state for one browser event loop.
///
/// It contains no message pump, channel, thread, platform clock or OS API.
/// The embedding pump applies mutations and calls `OnWake` when a previously
/// returned `WakeRequest` is delivered.
pub struct EventLoopEngine<T, F> {
    ready: [VecDeque<ReadyTask<T>, MemoryAllocator>; TaskPriority::COUNT],
    delayed: BTreeMap<(Instant, u64), DelayedTask<T>, MemoryAllocator>,
    rendering_requested: BTreeSet<ExecutionContextId, MemoryAllocator>,
    pending_rendering: BTreeMap<ExecutionContextId, F, MemoryAllocator>,
    next_delayed_order: u64,
    stopped: bool,
    executing: bool,
    rendered_last_turn: bool,
    /// any_thread().awaiting_discrete_input_response, ending at
    /// UserModel::TimeLeftUntilDiscreteInputResponseDeadline.
    discrete_input_response_deadline: Option<Instant>,
}

impl<T, F> Default for EventLoopEngine<T, F> {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl<T, F> EventLoopEngine<T, F> {
    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            ready: std::array::from_fn(|_| VecDeque::new_in(owner.clone())),
            delayed: BTreeMap::new_in(owner.clone()),
            rendering_requested: BTreeSet::new_in(owner.clone()),
            pending_rendering: BTreeMap::new_in(owner),
            next_delayed_order: 0,
            stopped: false,
            executing: false,
            rendered_last_turn: false,
            discrete_input_response_deadline: None,
        }
    }

    pub fn New() -> Self {
        Self::default()
    }

    pub fn Apply(&mut self, mutation: EventLoopMutation<T, F>, now: Instant) -> ApplyResult {
        if self.stopped {
            return ApplyResult::Wake(WakeRequest::Stop);
        }
        let mut effects = Vec::new();
        match mutation {
            EventLoopMutation::PostTask(task) => {
                if task.ready_at.is_some_and(|ready_at| ready_at > now) {
                    let order = self.next_delayed_order;
                    self.next_delayed_order = self.next_delayed_order.wrapping_add(1);
                    self.delayed.insert(
                        (task.ready_at.unwrap(), order),
                        DelayedTask {
                            token: task.token,
                            context: task.context,
                            priority: task.priority,
                            deferrable_for_rendering: task.deferrable_for_rendering,
                            payload: task.payload,
                        },
                    );
                } else {
                    self.ready[task.priority.index()].push_back(ReadyTask {
                        token: task.token,
                        context: task.context,
                        deferrable_for_rendering: task.deferrable_for_rendering,
                        payload: task.payload,
                    });
                }
            }
            EventLoopMutation::DidProcessDiscreteInputResponse { deadline } => {
                self.discrete_input_response_deadline = (deadline > now).then_some(deadline);
            }
            EventLoopMutation::CancelTask(token) => {
                for queue in &mut self.ready {
                    queue.retain(|task| task.token != token);
                }
                self.delayed.retain(|_, task| task.token != token);
            }
            EventLoopMutation::RequestRendering(context) => {
                if self.rendering_requested.insert(context) {
                    effects.push(EventLoopEffect::RequestBeginMainFrame(context));
                }
            }
            EventLoopMutation::BeginMainFrame { context, frame } => {
                self.rendering_requested.remove(&context);
                // A not-yet-started rendering opportunity may be superseded by
                // the newest compositor request. In-flight work is never
                // cancelled or rejected here based on a display deadline.
                self.pending_rendering.insert(context, frame);
            }
            EventLoopMutation::DestroyContext(context) => {
                self.rendering_requested.remove(&context);
                self.pending_rendering.remove(&context);
                for queue in &mut self.ready {
                    queue.retain(|task| task.context != context);
                }
                self.delayed.retain(|_, task| task.context != context);
            }
            EventLoopMutation::Stop => {
                self.stopped = true;
                return ApplyResult {
                    wake: WakeRequest::Stop,
                    effects,
                };
            }
        }
        self.PromoteReady(now);
        ApplyResult {
            wake: self.NextWake(),
            effects,
        }
    }

    /// Execute at most one complete browser turn.
    pub fn OnWake<E>(&mut self, now: Instant, executor: &mut E) -> Result<WakeRequest, E::Error>
    where
        E: EventLoopExecutor<T, F>,
    {
        if self.stopped {
            return Ok(WakeRequest::Stop);
        }
        assert!(!self.executing, "EventLoopEngine::OnWake must not reenter");
        self.executing = true;
        self.PromoteReady(now);

        let result = if let Some(task) = self.TakeReady(TaskPriority::UserBlocking) {
            Self::RunCompleteTask(executor, TaskPriority::UserBlocking, task)
        } else if self.rendered_last_turn {
            if let Some(task) = self.TakeReady(TaskPriority::Normal) {
                self.rendered_last_turn = false;
                Self::RunCompleteTask(executor, TaskPriority::Normal, task)
            } else if let Some((context, frame)) = self.pending_rendering.pop_first() {
                self.rendered_last_turn = true;
                // The main frame task answers the discrete input.
                self.discrete_input_response_deadline = None;
                executor.UpdateRendering(context, frame)
            } else if let Some(task) = self.TakeReady(TaskPriority::Background) {
                self.rendered_last_turn = false;
                Self::RunCompleteTask(executor, TaskPriority::Background, task)
            } else {
                Ok(())
            }
        } else if let Some((context, frame)) = self.pending_rendering.pop_first() {
            // Chromium's renderer scheduler prioritizes a pending rendering
            // opportunity, but it also prevents compositor work from starving
            // the default task queues. Once one rendering turn has run, admit
            // one ready normal task before another frame. This matters when a
            // frame takes longer than VSync: resource/decode completions must
            // still reach the document while newer BeginMainFrames coalesce.
            self.rendered_last_turn = true;
            // MainThreadSchedulerImpl::OnTaskCompleted: the main frame task
            // ends awaiting_discrete_input_response.
            self.discrete_input_response_deadline = None;
            executor.UpdateRendering(context, frame)
        } else if let Some(task) = self.TakeReady(TaskPriority::Normal) {
            self.rendered_last_turn = false;
            Self::RunCompleteTask(executor, TaskPriority::Normal, task)
        } else if let Some(task) = self.TakeReady(TaskPriority::Background) {
            self.rendered_last_turn = false;
            Self::RunCompleteTask(executor, TaskPriority::Background, task)
        } else {
            Ok(())
        };

        self.executing = false;
        result?;
        // The engine never reads a clock. A long-running turn may make a
        // returned `At` deadline immediately due; the embedding pump then
        // calls `OnWake` again with its fresh monotonic time.
        self.PromoteReady(now);
        Ok(self.NextWake())
    }

    /// Query the same scheduler queues without promoting or removing tasks.
    /// An idle deadline uses this to yield to work of higher priority; the
    /// embedding supplies the current monotonic time just as it does to OnWake.
    pub fn HasReadyTaskAtOrAbove(&self, priority: TaskPriority, now: Instant) -> bool {
        !self.stopped
            && (self.ready[..=priority.index()]
                .iter()
                .any(|queue| !queue.is_empty())
                || self
                    .delayed
                    .range(..=(now, u64::MAX))
                    .any(|(_, task)| task.priority <= priority))
    }
    pub fn HasPendingRendering(&self) -> bool {
        !self.stopped && !self.pending_rendering.is_empty()
    }

    pub fn NextWakeRequest(&mut self, now: Instant) -> WakeRequest {
        if self.stopped {
            return WakeRequest::Stop;
        }
        self.PromoteReady(now);
        self.NextWake()
    }

    fn RunCompleteTask<E>(
        executor: &mut E,
        priority: TaskPriority,
        task: ReadyTask<T>,
    ) -> Result<(), E::Error>
    where
        E: EventLoopExecutor<T, F>,
    {
        executor.RunTask(task.context, priority, task.payload)
    }

    fn PromoteReady(&mut self, now: Instant) {
        if self
            .discrete_input_response_deadline
            .is_some_and(|deadline| deadline <= now)
        {
            self.discrete_input_response_deadline = None;
        }
        while let Some((&(ready_at, order), _)) = self.delayed.first_key_value() {
            if ready_at > now {
                break;
            }
            let task = self.delayed.remove(&(ready_at, order)).unwrap();
            self.ready[task.priority.index()].push_back(ReadyTask {
                token: task.token,
                context: task.context,
                deferrable_for_rendering: task.deferrable_for_rendering,
                payload: task.payload,
            });
        }
    }

    /// The first task of `priority` whose queue is enabled: while a discrete
    /// input awaits its frame the deferrable queues are disabled
    /// (Policy::IsQueueEnabled); the other tasks keep their order.
    fn TakeReady(&mut self, priority: TaskPriority) -> Option<ReadyTask<T>> {
        let deferring = self.discrete_input_response_deadline.is_some();
        let queue = &mut self.ready[priority.index()];
        let position = queue
            .iter()
            .position(|task| !(deferring && task.deferrable_for_rendering))?;
        queue.remove(position)
    }

    fn NextWake(&self) -> WakeRequest {
        if self.stopped {
            return WakeRequest::Stop;
        }
        let deferring = self.discrete_input_response_deadline.is_some();
        if !self.pending_rendering.is_empty()
            || self.ready.iter().any(|queue| {
                queue
                    .iter()
                    .any(|task| !(deferring && task.deferrable_for_rendering))
            })
        {
            return WakeRequest::Now;
        }
        let delayed = self
            .delayed
            .first_key_value()
            .map(|(&(ready_at, _), _)| ready_at);
        // Deferred ready tasks become runnable at the response deadline.
        let deferred = self
            .discrete_input_response_deadline
            .filter(|_| self.ready.iter().any(|queue| !queue.is_empty()));
        match (delayed, deferred) {
            (Some(a), Some(b)) => WakeRequest::At(a.min(b)),
            (Some(at), None) | (None, Some(at)) => WakeRequest::At(at),
            (None, None) => WakeRequest::None,
        }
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
            token: TaskToken(id),
            context: ExecutionContextId(context),
            priority,
            ready_at: None,
            deferrable_for_rendering: false,
            payload,
        })
    }

    #[test]
    fn ready_queue_capacity_belongs_to_its_own_loop() {
        let owner = MemoryAllocator::new("EventLoop");
        let now = Instant::now();
        let mut engine = EventLoopEngine::new_in(owner.clone());
        engine.Apply(task(1, 7, TaskPriority::Normal, "a"), now);
        let live = owner.stats().unwrap().live_bytes;
        assert!(live > 0);
        engine.OnWake(now, &mut TestExecutor::default()).unwrap();
        // Emptying a queue retains the allocation for the next task.
        assert_eq!(owner.stats().unwrap().live_bytes, live);
        drop(engine);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn one_wake_runs_one_complete_task_turn() {
        let now = Instant::now();
        let mut engine = EventLoopEngine::New();
        engine.Apply(task(1, 7, TaskPriority::Normal, "a"), now);
        engine.Apply(task(2, 7, TaskPriority::Normal, "b"), now);
        let mut client = TestExecutor::default();

        assert_eq!(engine.OnWake(now, &mut client), Ok(WakeRequest::Now));
        assert_eq!(client.log, ["task:7:Normal:a"]);
        assert_eq!(engine.OnWake(now, &mut client), Ok(WakeRequest::None));
        assert_eq!(client.log, ["task:7:Normal:a", "task:7:Normal:b"]);
    }

    #[test]
    fn input_precedes_rendering_and_regular_tasks() {
        let now = Instant::now();
        let mut engine = EventLoopEngine::New();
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

        engine.OnWake(now, &mut client).unwrap();
        engine.OnWake(now, &mut client).unwrap();
        engine.OnWake(now, &mut client).unwrap();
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
        let mut engine = EventLoopEngine::New();
        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(1),
                frame: 10,
            },
            now,
        );
        let mut client = TestExecutor::default();
        engine.OnWake(now, &mut client).unwrap();

        engine.Apply(task(1, 1, TaskPriority::Normal, "resource"), now);
        engine.Apply(
            EventLoopMutation::BeginMainFrame {
                context: ExecutionContextId(1),
                frame: 11,
            },
            now,
        );
        engine.OnWake(now, &mut client).unwrap();
        engine.OnWake(now, &mut client).unwrap();

        assert_eq!(
            client.log,
            ["render:1:10", "task:1:Normal:resource", "render:1:11"]
        );
    }

    #[test]
    fn request_and_not_started_frames_are_coalesced() {
        let now = Instant::now();
        let mut engine: EventLoopEngine<&'static str, u64> = EventLoopEngine::New();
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
        assert_eq!(engine.OnWake(now, &mut client), Ok(WakeRequest::None));
        assert_eq!(client.log, ["render:4:21"]);
    }

    #[test]
    fn delayed_and_cancelled_tasks_do_not_poll() {
        let now = Instant::now();
        let due = now + Duration::from_millis(25);
        let mut engine = EventLoopEngine::New();
        let applied = engine.Apply(
            EventLoopMutation::PostTask(ScheduledTask {
                token: TaskToken(9),
                context: ExecutionContextId(1),
                priority: TaskPriority::Normal,
                ready_at: Some(due),
                deferrable_for_rendering: false,
                payload: "timer",
            }),
            now,
        );
        assert_eq!(applied.wake, WakeRequest::At(due));
        engine.Apply(EventLoopMutation::CancelTask(TaskToken(9)), now);
        let mut client = TestExecutor::default();
        assert_eq!(engine.OnWake(due, &mut client), Ok(WakeRequest::None));
        assert!(client.log.is_empty());
    }
}
