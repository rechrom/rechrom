#![feature(allocator_api, btreemap_alloc)]
#![allow(non_snake_case)]

//! Ready and delayed work for one owner. The caller supplies time, the
//! enabled priorities and the executor. No clock, worker or message pump.
use memory_allocator::MemoryAllocator;
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExecutionContextId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TaskToken {
    /// A cancellable post identified by its producer.
    Id(u64),
    /// Independent fire-and-forget posts never coalesce.
    Anonymous,
    /// Coalesced work from a registered source on this queue.
    Source(usize),
    Timer,
}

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

/// The event loop can reserve a rendering opportunity by limiting which
/// priorities may run ahead of it. A call dispatches at most one payload.
pub trait ITaskQueueEngine<T> {
    fn PostTask(&mut self, task: ScheduledTask<T>, now: Instant);
    fn CancelTask(&mut self, token: TaskToken);
    fn DestroyContext(&mut self, context: ExecutionContextId);
    fn RunOne(
        &mut self,
        now: Instant,
        through: TaskPriority,
        deferring: bool,
        run: &mut dyn FnMut(TaskToken, ExecutionContextId, TaskPriority, T),
    );
    fn HasReadyTaskAtOrAbove(&self, priority: TaskPriority, now: Instant) -> bool;
    fn NextDeadline(&mut self, now: Instant, deferred_until: Option<Instant>) -> Option<Instant>;
}

struct ReadyTask<T> {
    token: TaskToken,
    context: ExecutionContextId,
    deferrable: bool,
    payload: T,
}

pub struct TaskQueueEngine<T> {
    ready: [VecDeque<ReadyTask<T>, MemoryAllocator>; TaskPriority::COUNT],
    delayed: BTreeMap<(Instant, u64), ScheduledTask<T>, MemoryAllocator>,
    order: u64,
}

impl<T> TaskQueueEngine<T> {
    pub fn new() -> Self {
        Self::new_in(Default::default())
    }

    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            ready: std::array::from_fn(|_| VecDeque::new_in(owner.clone())),
            delayed: BTreeMap::new_in(owner),
            order: 0,
        }
    }

    fn enqueue(&mut self, task: ScheduledTask<T>) {
        self.ready[task.priority.index()].push_back(ReadyTask {
            token: task.token,
            context: task.context,
            deferrable: task.deferrable_for_rendering,
            payload: task.payload,
        });
    }

    fn promote(&mut self, now: Instant) {
        while self
            .delayed
            .first_key_value()
            .is_some_and(|(&(at, _), _)| at <= now)
        {
            let (_, task) = self.delayed.pop_first().unwrap();
            self.enqueue(task);
        }
    }
}

impl<T> Default for TaskQueueEngine<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ITaskQueueEngine<T> for TaskQueueEngine<T> {
    fn PostTask(&mut self, task: ScheduledTask<T>, now: Instant) {
        if let Some(at) = task.ready_at.filter(|&at| at > now) {
            self.delayed.insert((at, self.order), task);
            self.order = self.order.wrapping_add(1);
        } else {
            self.enqueue(task);
        }
    }

    fn CancelTask(&mut self, token: TaskToken) {
        for queue in &mut self.ready {
            queue.retain(|task| task.token != token);
        }
        self.delayed.retain(|_, task| task.token != token);
    }

    fn DestroyContext(&mut self, context: ExecutionContextId) {
        for queue in &mut self.ready {
            queue.retain(|task| task.context != context);
        }
        self.delayed.retain(|_, task| task.context != context);
    }

    fn RunOne(
        &mut self,
        now: Instant,
        through: TaskPriority,
        deferring: bool,
        run: &mut dyn FnMut(TaskToken, ExecutionContextId, TaskPriority, T),
    ) {
        self.promote(now);
        for priority in [
            TaskPriority::UserBlocking,
            TaskPriority::Normal,
            TaskPriority::Background,
        ] {
            if priority > through {
                break;
            }
            let queue = &mut self.ready[priority.index()];
            // Skip disabled queues without reordering their work.
            if let Some(index) = queue.iter().position(|task| !deferring || !task.deferrable) {
                let task = queue.remove(index).unwrap();
                run(task.token, task.context, priority, task.payload);
                return;
            }
        }
    }

    fn HasReadyTaskAtOrAbove(&self, priority: TaskPriority, now: Instant) -> bool {
        self.ready[..=priority.index()]
            .iter()
            .any(|q| !q.is_empty())
            || self
                .delayed
                .range(..=(now, u64::MAX))
                .any(|(_, task)| task.priority <= priority)
    }

    fn NextDeadline(&mut self, now: Instant, deferred_until: Option<Instant>) -> Option<Instant> {
        self.promote(now);
        let delayed = self.delayed.first_key_value().map(|(&(at, _), _)| at);
        let mut ready = None;
        for task in self.ready.iter().flatten() {
            if !task.deferrable || deferred_until.is_none() {
                return Some(now);
            }
            ready = deferred_until;
        }
        ready.into_iter().chain(delayed).min()
    }
}
