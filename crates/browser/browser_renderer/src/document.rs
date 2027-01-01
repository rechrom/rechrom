//! The renderer owns the mailbox, the clock and the thread-affine executor.
//! After draining the mailbox it obeys the single wake returned by NextTurn.
use crate::{sequence::PanicHandler, Next, TaskQueue, TaskRunner};
pub use event_loop::DocumentTask;
use event_loop::{
    EventLoopEngine, EventLoopExecutor, EventLoopMutation, ExecutionContextId, IEventLoopEngine,
    TaskPriority, TurnFeedback, WakeRequest,
};
use memory_allocator::MemoryAllocator;
use std::{io, sync::mpsc, time::Instant};

pub trait DocumentCommand: Sized {
    type Batch: Default;
    const ORDINARY: Self;

    fn kind(&self) -> DocumentTask;

    /// Only the first update reserves a position in the queue. Resolve the
    /// merged value on the owner just before executing it.
    fn stage(self, _: &mut Self::Batch) -> Option<Self> {
        Some(self)
    }
    fn resolve(self, _: &mut Self::Batch) -> Self {
        self
    }
}

/// Register work on the document owner without teaching the loop which
/// subsystem needs it. Each registration has its own place in the queue.
pub struct TaskSource<S, C> {
    priority: TaskPriority,
    requested: fn(&S) -> bool,
    create: fn() -> C,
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

pub struct DocumentSequence<C> {
    receiver: mpsc::Receiver<C>,
    engine: Box<dyn IEventLoopEngine<C, C, io::Error>>,
}

impl<C: DocumentCommand + Send + 'static> TaskQueue<C> {
    pub fn register_document<F: FnMut() -> io::Result<Next> + 'static>(
        self,
        target_id: u64,
        owner: MemoryAllocator,
        panic_error: PanicHandler,
        create: impl FnOnce(DocumentSequence<C>, TaskRunner<C>) -> io::Result<F> + Send + 'static,
        finished: impl FnOnce(io::Result<()>) + Send + 'static,
    ) -> io::Result<()> {
        self.register(
            target_id,
            panic_error,
            move |receiver, runner| {
                let engine = Box::new(EventLoopEngine::new_in(owner));
                create(DocumentSequence::new(receiver, engine), runner)
            },
            finished,
        )
    }
}

impl<C: DocumentCommand + 'static> DocumentSequence<C> {
    pub fn new(
        receiver: mpsc::Receiver<C>,
        engine: Box<dyn IEventLoopEngine<C, C, io::Error>>,
    ) -> Self {
        Self { receiver, engine }
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn test_channel() -> (TaskRunner<C>, Self) {
        let (runner, receiver) = TaskRunner::test_channel();
        (
            runner,
            Self::new(receiver, Box::new(EventLoopEngine::default())),
        )
    }

    pub fn bind<S, const N: usize>(
        self,
        owner: S,
        deadline: fn(&S, Instant) -> Option<Instant>,
        sources: [TaskSource<S, C>; N],
        execute: impl FnMut(&mut S, C, &mut TurnFeedback) -> io::Result<()>,
    ) -> impl FnMut() -> io::Result<Next> {
        let Self {
            receiver,
            mut engine,
        } = self;
        let mut executor = Owner {
            owner,
            deadline,
            sources,
            execute,
            batch: C::Batch::default(),
            feedback: TurnFeedback::default(),
        };
        let context = ExecutionContextId(1);
        engine.Apply(
            EventLoopMutation::Start {
                context,
                sources: N,
                ordinary: || C::ORDINARY,
            },
            Instant::now(),
        );
        move || {
            // Admit pending input before the ordinary task, even on startup.
            loop {
                let mutation = match receiver.try_recv() {
                    Ok(command) => {
                        let Some(command) = command.stage(&mut executor.batch) else {
                            continue;
                        };
                        EventLoopMutation::command(context, command.kind(), command)
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => EventLoopMutation::Stop,
                };
                if engine.Apply(mutation, Instant::now()).wake == WakeRequest::Stop {
                    return Ok(Next::Stop);
                }
            }
            Ok(match engine.NextTurn(Instant::now(), &mut executor)? {
                WakeRequest::Now => Next::Again,
                WakeRequest::At(at) => Next::Wait(Some(at)),
                WakeRequest::None => Next::Wait(None),
                WakeRequest::Stop => Next::Stop,
            })
        }
    }
}

struct Owner<S, C: DocumentCommand, F, const N: usize> {
    owner: S,
    deadline: fn(&S, Instant) -> Option<Instant>,
    sources: [TaskSource<S, C>; N],
    execute: F,
    batch: C::Batch,
    feedback: TurnFeedback,
}

impl<S, C, F, const N: usize> EventLoopExecutor<C, C> for Owner<S, C, F, N>
where
    C: DocumentCommand,
    F: FnMut(&mut S, C, &mut TurnFeedback) -> io::Result<()>,
{
    type Error = io::Error;

    fn RunTask(&mut self, _: ExecutionContextId, _: TaskPriority, command: C) -> io::Result<()> {
        self.feedback = TurnFeedback::default();
        (self.execute)(
            &mut self.owner,
            command.resolve(&mut self.batch),
            &mut self.feedback,
        )
    }

    fn UpdateRendering(&mut self, _: ExecutionContextId, frame: C) -> io::Result<()> {
        self.feedback = TurnFeedback::default();
        (self.execute)(&mut self.owner, frame, &mut self.feedback)
    }

    fn CompleteTurn(
        &mut self,
        request: &mut dyn FnMut(usize, TaskPriority, fn() -> C),
    ) -> TurnFeedback {
        for (id, source) in self.sources.iter().enumerate() {
            if (source.requested)(&self.owner) {
                request(id, source.priority, source.create);
            }
        }
        TurnFeedback {
            deadline: (self.deadline)(&self.owner, Instant::now()),
            completed_at: Some(Instant::now()),
            input_response: self.feedback.input_response,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Command {
        Ordinary,
        Resource,
        Input,
        Frame,
        Layout,
        Script,
        Suspend,
        Resume,
        Stop,
    }
    use Command::*;

    impl DocumentCommand for Command {
        type Batch = ();
        const ORDINARY: Self = Ordinary;

        fn kind(&self) -> DocumentTask {
            match self {
                Ordinary => DocumentTask::Ordinary,
                Resource => DocumentTask::Resource,
                Input => DocumentTask::UserBlocking,
                Frame => DocumentTask::Frame,
                Suspend => DocumentTask::Suspend,
                Resume => DocumentTask::Resume,
                Stop => DocumentTask::Stop,
                Layout | Script => unreachable!("registered sources bypass the mailbox"),
            }
        }
    }

    #[test]
    fn paused_page_keeps_its_queue_while_a_sibling_runs_and_rearms_its_timer() {
        let (runner, paused) = DocumentSequence::test_channel();
        let (other, sibling) = DocumentSequence::test_channel();
        let mut seen = Vec::new();
        let mut pump = paused.bind(
            (),
            |_, _| None,
            [],
            |_, task, _| {
                seen.push(task);
                Ok(())
            },
        );
        runner.send(Suspend).unwrap();
        runner.send(Input).unwrap();
        assert!(matches!(pump().unwrap(), Next::Wait(None)));
        let due = Instant::now() + Duration::from_secs(60);
        let mut run = sibling.bind(
            due,
            |at, _| Some(*at),
            [],
            |at, task, _| {
                if task == Resource {
                    *at += Duration::from_secs(1);
                }
                Ok(())
            },
        );
        assert!(matches!(run().unwrap(), Next::Wait(Some(at)) if at == due));
        other.send(Resource).unwrap();
        assert!(matches!(run().unwrap(), Next::Wait(Some(at)) if at > due));
        runner.send(Resume).unwrap();
        assert!(matches!(pump().unwrap(), Next::Again));
        assert!(matches!(pump().unwrap(), Next::Wait(None)));
        runner.send(Suspend).unwrap();
        runner.send(Stop).unwrap();
        assert!(matches!(pump().unwrap(), Next::Stop));
        drop(pump);
        assert_eq!(seen, [Input, Ordinary]);
    }

    #[test]
    fn failed_turn_propagates_the_error_and_releases_the_ordinary_slot() {
        let (runner, sequence) = DocumentSequence::test_channel();
        let mut calls = 0;
        let mut pump = sequence.bind(
            (),
            |_, _| None,
            [],
            |_, task, _| {
                assert_eq!(task, Ordinary);
                calls += 1;
                if calls == 1 {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                Ok(())
            },
        );
        assert_eq!(pump().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        runner.send(Ordinary).unwrap();
        assert!(matches!(pump().unwrap(), Next::Wait(None)));
        drop(pump);
        assert_eq!(calls, 2);
    }

    #[test]
    fn collections_are_independent_and_only_coalesce_while_queued() {
        let (runner, sequence) = DocumentSequence::test_channel();
        let mut seen = Vec::new();
        let sources = [
            TaskSource::foreground(|pending: &[bool; 2]| pending[0], || Layout),
            TaskSource::background(|pending: &[bool; 2]| pending[1], || Script),
        ];
        let mut pump = sequence.bind(
            [true, true],
            |_, _| None,
            sources,
            |pending, task, _| {
                seen.push(task);
                match task {
                    Layout => pending[0] = false,
                    Script => pending[1] = false,
                    Resource => pending[0] = true,
                    _ => {}
                }
                Ok(())
            },
        );
        runner.send(Input).unwrap();
        for _ in 0..3 {
            assert!(matches!(pump().unwrap(), Next::Again));
        }
        assert!(matches!(pump().unwrap(), Next::Wait(None)));
        runner.send(Resource).unwrap();
        assert!(matches!(pump().unwrap(), Next::Again));
        assert!(matches!(pump().unwrap(), Next::Wait(None)));
        drop(pump);
        assert_eq!(seen, [Input, Ordinary, Layout, Script, Resource, Layout]);
    }

    #[test]
    fn deferred_expired_timer_yields_until_the_discrete_input_frame() {
        let (runner, sequence) = DocumentSequence::test_channel();
        let expired = Instant::now();
        let input = expired + Duration::from_secs(60);
        let mut seen = Vec::new();
        let mut pump = sequence.bind(
            Some(expired),
            |at, _| *at,
            [],
            |timer, task, feedback| {
                seen.push(task);
                match task {
                    Input => feedback.input_response = Some(input),
                    Ordinary => *timer = None,
                    _ => {}
                }
                Ok(())
            },
        );
        runner.send(Input).unwrap();
        runner.send(Resource).unwrap();
        assert!(matches!(pump().unwrap(),
            Next::Wait(Some(at)) if at == input + Duration::from_millis(50)));
        runner.send(Frame).unwrap();
        assert!(matches!(pump().unwrap(), Next::Again));
        assert!(matches!(pump().unwrap(), Next::Again));
        assert!(matches!(pump().unwrap(), Next::Wait(None)));
        drop(pump);
        assert_eq!(seen, [Input, Frame, Ordinary, Resource]);
    }
}
