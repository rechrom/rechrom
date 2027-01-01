//! One owner thread for independently scheduled, thread-affine sequences.
//! Chromium 6c1d401f, base/task/sequence_manager/sequence_manager_impl.cc:
//! SelectNextTaskImpl (478-511), GetPendingWakeUp (575-610). The Page
//! event loop selects task priority. Here ready sequences take turns.
use std::{
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};

// Only the factory crosses threads. The resulting task owns the sequence's
// thread-affine objects until Stop, including during teardown.
type Task = Box<dyn FnMut() -> io::Result<Next>>;
type CreateTask = Box<dyn FnOnce() -> io::Result<Task> + Send>;

#[derive(Debug)]
pub enum Next {
    Again,
    Wait(Option<Instant>),
    Stop,
}

/// The embedding translates typed engine panics to its own error vocabulary.
pub type PanicHandler = fn(Box<dyn std::any::Any + Send>) -> io::Error;

enum Signal {
    Register {
        ready: Arc<AtomicBool>,
        target_id: u64,
        create: CreateTask,
        panic_error: PanicHandler,
        finished: Box<dyn FnOnce(io::Result<()>) + Send>,
    },
    Wake,
}

struct Sequence {
    ready: Arc<AtomicBool>,
    target_id: u64,
    task: Task,
    panic_error: PanicHandler,
    deadline: Option<Instant>,
    finished: Box<dyn FnOnce(io::Result<()>) + Send>,
}

/// Only the payload crosses threads. The owner itself may be thread-affine.
pub type OwnerTask<S> = Box<dyn FnOnce(&mut S) -> io::Result<()> + Send>;

pub struct TaskRunner<T> {
    commands: mpsc::Sender<T>,
    ready: Arc<AtomicBool>,
    thread: mpsc::Sender<Signal>,
}

impl<T> Clone for TaskRunner<T> {
    fn clone(&self) -> Self {
        Self {
            commands: self.commands.clone(),
            ready: self.ready.clone(),
            thread: self.thread.clone(),
        }
    }
}

impl<T> TaskRunner<T> {
    pub fn send(&self, command: T) -> Result<(), mpsc::SendError<T>> {
        self.commands.send(command)?;
        // Publish before waking. Clearing ready before draining the mailbox
        // ensures a concurrent post is either seen or schedules another turn.
        if !self.ready.swap(true, Ordering::AcqRel) {
            let _ = self.thread.send(Signal::Wake);
        }
        Ok(())
    }

    /// Register a typed producer on this sequence. The handler runs only
    /// when the scheduler admits its command. False means the owner is gone.
    pub fn register<S: 'static, A: Send + 'static>(
        &self,
        handler: fn(&mut S, A) -> io::Result<()>,
    ) -> impl Fn(A) -> bool + Clone
    where
        T: From<OwnerTask<S>>,
    {
        let runner = self.clone();
        move |value| {
            let task: OwnerTask<S> = Box::new(move |owner| handler(owner, value));
            runner.send(task.into()).is_ok()
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn test_channel() -> (Self, mpsc::Receiver<T>) {
        let queue = SequenceManager(mpsc::channel().0).create_queue();
        (queue.runner, queue.receiver)
    }
}

/// Registration consumes the queue. Clones of its runner can only post
/// commands, including before the factory starts on the owner thread.
pub struct TaskQueue<T> {
    runner: TaskRunner<T>,
    receiver: mpsc::Receiver<T>,
}

impl<T: Send + 'static> TaskQueue<T> {
    pub fn runner(&self) -> TaskRunner<T> {
        self.runner.clone()
    }

    pub fn register<F: FnMut() -> io::Result<Next> + 'static>(
        self,
        target_id: u64,
        panic_error: PanicHandler,
        create: impl FnOnce(mpsc::Receiver<T>, TaskRunner<T>) -> io::Result<F> + Send + 'static,
        finished: impl FnOnce(io::Result<()>) + Send + 'static,
    ) -> io::Result<()> {
        let Self { runner, receiver } = self;
        let thread = runner.thread.clone();
        thread
            .send(Signal::Register {
                ready: runner.ready.clone(),
                panic_error,
                target_id,
                create: Box::new(move || Ok(Box::new(create(receiver, runner)?))),
                finished: Box::new(finished),
            })
            .map_err(|_| io::Error::other("renderer thread stopped"))
    }
}

pub(super) struct SequenceManager(mpsc::Sender<Signal>);

impl SequenceManager {
    pub(super) fn start(
        name: String,
        stack: usize,
        initialize: platform::ThreadInitializer,
        dedicated: bool,
    ) -> io::Result<Self> {
        let (thread, inbox) = mpsc::channel();
        std::thread::Builder::new()
            .name(name)
            .stack_size(stack)
            .spawn(move || {
                initialize();
                run(inbox, dedicated);
            })?;
        Ok(Self(thread))
    }

    // SequenceManagerImpl::CreateTaskQueueImpl (316-328). Every queue has
    // its own mailbox and wake flag, even if the owner is shared.
    pub(super) fn create_queue<T>(&self) -> TaskQueue<T> {
        let (commands, receiver) = mpsc::channel();
        TaskQueue {
            runner: TaskRunner {
                commands,
                ready: Arc::new(AtomicBool::new(false)),
                thread: self.0.clone(),
            },
            receiver,
        }
    }
}

fn run(inbox: mpsc::Receiver<Signal>, dedicated: bool) {
    let mut sequences = Vec::new();
    let mut deadline: Option<Instant> = None;
    let mut registered = false;
    loop {
        let signal = match deadline {
            Some(at) if at <= Instant::now() => None,
            Some(at) => match inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(signal) => Some(signal),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            },
            None => match inbox.recv() {
                Ok(signal) => Some(signal),
                Err(_) => return,
            },
        };
        for signal in signal.into_iter().chain(inbox.try_iter()) {
            if let Signal::Register {
                ready,
                target_id,
                create,
                panic_error,
                finished,
            } = signal
            {
                let _scope = browser_tracing::scope(browser_tracing::Context {
                    target_id,
                    ..Default::default()
                });
                registered = true;
                match catch_unwind(AssertUnwindSafe(create)) {
                    Ok(Ok(task)) => sequences.push(Sequence {
                        ready,
                        target_id,
                        task,
                        panic_error,
                        deadline: Some(Instant::now()),
                        finished,
                    }),
                    Ok(Err(error)) => finished(Err(error)),
                    Err(payload) => finished(Err(panic_error(payload))),
                }
            }
        }

        // One command per runnable producer per round. Only this outer loop
        // sleeps, using the earliest deadline across all producers.
        deadline = None;
        let mut i = 0;
        while i < sequences.len() {
            let sequence = &mut sequences[i];
            let due = sequence.deadline.is_some_and(|at| at <= Instant::now());
            if due || sequence.ready.load(Ordering::Acquire) {
                sequence.ready.swap(false, Ordering::AcqRel);
                let _scope = browser_tracing::scope(browser_tracing::Context {
                    target_id: sequence.target_id,
                    ..Default::default()
                });
                let turn = catch_unwind(AssertUnwindSafe(&mut sequence.task));
                sequence.deadline = match turn {
                    Ok(Ok(Next::Again)) => Some(Instant::now()),
                    Ok(Ok(Next::Wait(at))) => at,
                    stopped => {
                        let Sequence {
                            task,
                            panic_error,
                            finished,
                            ..
                        } = sequences.remove(i);
                        // Teardown is also Page code. Unwinding from a queued
                        // task's destructor must not terminate sibling Pages.
                        let dropped = catch_unwind(AssertUnwindSafe(|| drop(task)));
                        let result = stopped
                            .map_err(panic_error)
                            .and_then(|next| next.map(|_| ()))
                            .and(dropped.map_err(panic_error));
                        finished(result);
                        continue;
                    }
                };
            }
            if let Some(at) = sequence.deadline {
                deadline = Some(deadline.map_or(at, |earliest| at.min(earliest)));
            }
            i += 1;
        }
        // A late network callback can hold a sender after Page teardown.
        if dedicated && registered && sequences.is_empty() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_sources_post_to_the_owner_and_expire_with_its_mailbox() {
        use std::rc::Rc;

        let (runner, mailbox) = TaskRunner::<OwnerTask<Vec<Rc<String>>>>::test_channel();
        let append = runner.register(|owner: &mut Vec<Rc<String>>, text: String| {
            owner.push(Rc::new(text));
            Ok(())
        });
        let duplicate = runner.register(|owner: &mut Vec<Rc<String>>, index: usize| {
            owner.push(owner[index].clone());
            Ok(())
        });
        let producer = append.clone();
        std::thread::spawn(move || {
            assert!(producer("from worker".into()));
            assert!(duplicate(0));
        })
        .join()
        .unwrap();
        let mut owner = Vec::new();
        mailbox.try_recv().unwrap()(&mut owner).unwrap();
        assert_eq!(owner.len(), 1);
        mailbox.try_recv().unwrap()(&mut owner).unwrap();
        assert!(Rc::ptr_eq(&owner[0], &owner[1]));
        drop(mailbox);
        assert!(!append("late".into()));
    }
}
