//! Per-Page task policy on a renderer main thread. The event loop selects
//! turns and rendering opportunities. The embedding delivers typed commands
//! and dispatches the selected one without blocking the shared thread.
use crate::Next;
use event_loop::{
    EventLoopEngine, EventLoopExecutor, EventLoopMutation, ExecutionContextId, ScheduledTask,
    TaskPriority, TaskToken, WakeRequest,
};
use std::{
    convert::Infallible,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentTask {
    Frame,
    Ordinary,
    Resource,
    LayoutCollection,
    ScriptCollection,
    UserBlocking,
}

pub trait DocumentCommand: Sized {
    const ORDINARY: Self;
    const LAYOUT_COLLECTION: Self;
    const SCRIPT_COLLECTION: Self;

    fn kind(&self) -> DocumentTask;
}

pub struct DocumentScheduler<C> {
    engine: EventLoopEngine<C, C>,
    token: u64,
    ordinary_queued: bool,
    layout_queued: bool,
    script_queued: bool,
}

impl<C: DocumentCommand> DocumentScheduler<C> {
    pub fn new_in(owner: memory_allocator::MemoryAllocator) -> Self {
        Self::new(EventLoopEngine::new_in(owner))
    }

    pub fn new(engine: EventLoopEngine<C, C>) -> Self {
        let mut scheduler = Self {
            engine,
            token: 0,
            ordinary_queued: false,
            layout_queued: false,
            script_queued: false,
        };
        scheduler.ordinary();
        scheduler
    }

    fn ordinary(&mut self) {
        if !self.ordinary_queued {
            self.post(C::ORDINARY);
        }
    }

    /// FrameSchedulerImpl::ComputeCanBeDeferredForRendering. Resource
    /// completions each need their own turn even if an ordinary task exists.
    pub fn post(&mut self, command: C) {
        use DocumentTask::*;
        let priority = match command.kind() {
            Frame => {
                self.engine.Apply(
                    EventLoopMutation::BeginMainFrame {
                        context: ExecutionContextId(1),
                        frame: command,
                    },
                    Instant::now(),
                );
                return;
            }
            Ordinary if self.ordinary_queued => return,
            Ordinary => {
                self.ordinary_queued = true;
                TaskPriority::Normal
            }
            Resource => TaskPriority::Normal,
            LayoutCollection | ScriptCollection => TaskPriority::Background,
            UserBlocking => TaskPriority::UserBlocking,
        };
        self.enqueue(command, priority);
    }

    fn enqueue(&mut self, command: C, priority: TaskPriority) {
        self.token += 1;
        let deferrable_for_rendering = matches!(
            command.kind(),
            DocumentTask::Ordinary | DocumentTask::Resource
        );
        self.engine.Apply(
            EventLoopMutation::PostTask(ScheduledTask {
                token: TaskToken(self.token),
                context: ExecutionContextId(1),
                priority,
                ready_at: None,
                deferrable_for_rendering,
                payload: command,
            }),
            Instant::now(),
        );
    }

    /// cppgc's foreground incremental sweeper runs at normal priority.
    /// Continuous input cannot cancel and reschedule an outstanding sweep.
    pub fn request_collections(&mut self, layout: bool, script: bool) {
        if layout && !self.layout_queued {
            self.layout_queued = true;
            self.enqueue(C::LAYOUT_COLLECTION, TaskPriority::Normal);
        }
        if script && !self.script_queued {
            self.script_queued = true;
            self.enqueue(C::SCRIPT_COLLECTION, TaskPriority::Background);
        }
    }

    /// MainThreadSchedulerImpl::DidHandleInputEventOnMainThread and
    /// UserModel::kDiscreteInputResponseDeadline.
    pub fn wait_for_input_response(&mut self, now: Instant) {
        self.engine.Apply(
            EventLoopMutation::DidProcessDiscreteInputResponse {
                deadline: now + Duration::from_millis(50),
            },
            now,
        );
    }

    pub fn next(&mut self, task_deadline: Option<Instant>) -> Result<C, Next> {
        let now = Instant::now();
        if task_deadline.is_some_and(|at| at <= now) {
            self.ordinary();
        }
        let mut selected = Selected(None);
        let wake = self.engine.OnWake(now, &mut selected).unwrap();
        let Some(command) = selected.0 else {
            // A deferred task's expired timer must not spin the shared thread.
            let timer = task_deadline.filter(|_| !self.ordinary_queued);
            return Err(match wake {
                WakeRequest::Now => Next::Again,
                WakeRequest::At(at) => Next::Wait(Some(timer.map_or(at, |t| t.min(at)))),
                WakeRequest::None => Next::Wait(timer),
                WakeRequest::Stop => Next::Stop,
            });
        };
        match command.kind() {
            DocumentTask::Ordinary => self.ordinary_queued = false,
            DocumentTask::LayoutCollection => self.layout_queued = false,
            DocumentTask::ScriptCollection => self.script_queued = false,
            DocumentTask::Resource => {}
            DocumentTask::Frame | DocumentTask::UserBlocking => self.ordinary(),
        }
        Ok(command)
    }
}

struct Selected<C>(Option<C>);

impl<C> EventLoopExecutor<C, C> for Selected<C> {
    type Error = Infallible;

    fn RunTask(
        &mut self,
        _: ExecutionContextId,
        _: TaskPriority,
        command: C,
    ) -> Result<(), Infallible> {
        self.0 = Some(command);
        Ok(())
    }

    fn UpdateRendering(&mut self, _: ExecutionContextId, frame: C) -> Result<(), Infallible> {
        self.0 = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{DocumentTask::*, *};

    impl DocumentCommand for DocumentTask {
        const ORDINARY: Self = Ordinary;
        const LAYOUT_COLLECTION: Self = LayoutCollection;
        const SCRIPT_COLLECTION: Self = ScriptCollection;

        fn kind(&self) -> Self {
            *self
        }
    }

    #[test]
    fn collections_are_independent_and_only_coalesce_while_queued() {
        let mut scheduler = DocumentScheduler::<DocumentTask>::new(EventLoopEngine::New());
        scheduler.request_collections(true, true);
        scheduler.request_collections(true, true);
        scheduler.post(UserBlocking);
        for kind in [UserBlocking, Ordinary, LayoutCollection, ScriptCollection] {
            assert_eq!(scheduler.next(None).unwrap(), kind);
        }
        assert!(matches!(scheduler.next(None), Err(Next::Wait(None))));
        scheduler.request_collections(true, false);
        assert_eq!(scheduler.next(None).unwrap(), LayoutCollection);
    }

    #[test]
    fn deferred_expired_timer_yields_until_the_discrete_input_frame() {
        let mut scheduler = DocumentScheduler::new(EventLoopEngine::New());
        let expired = Instant::now();
        // Use a future event stamp so scheduling pauses cannot expire the deadline.
        let input = expired + Duration::from_secs(60);
        scheduler.wait_for_input_response(input);
        scheduler.post(Resource);
        assert!(matches!(
            scheduler.next(Some(expired)),
            Err(Next::Wait(Some(at))) if at == input + Duration::from_millis(50)
        ));
        scheduler.post(Frame);
        assert_eq!(scheduler.next(Some(expired)).unwrap(), Frame);
        assert_eq!(scheduler.next(None).unwrap(), Ordinary);
        assert_eq!(scheduler.next(None).unwrap(), Resource);
        assert!(matches!(scheduler.next(None), Err(Next::Wait(None))));
    }
}
