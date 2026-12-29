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
pub(crate) enum Next {
    Again,
    Wait(Option<Instant>),
    Stop,
}

enum Signal {
    Register {
        ready: Arc<AtomicBool>,
        target_id: u64,
        create: CreateTask,
        finished: Box<dyn FnOnce(io::Result<()>) + Send>,
    },
    Wake,
}

struct Sequence {
    ready: Arc<AtomicBool>,
    target_id: u64,
    task: Task,
    deadline: Option<Instant>,
    finished: Box<dyn FnOnce(io::Result<()>) + Send>,
}

pub(crate) struct SequenceSender<T> {
    commands: mpsc::Sender<T>,
    ready: Arc<AtomicBool>,
    thread: mpsc::Sender<Signal>,
}

impl<T> Clone for SequenceSender<T> {
    fn clone(&self) -> Self {
        Self {
            commands: self.commands.clone(),
            ready: self.ready.clone(),
            thread: self.thread.clone(),
        }
    }
}

impl<T> SequenceSender<T> {
    pub(crate) fn send(&self, command: T) -> Result<(), mpsc::SendError<T>> {
        self.commands.send(command)?;
        // Publish before waking. Clearing ready before draining the mailbox
        // ensures a concurrent post is either seen or schedules another turn.
        if !self.ready.swap(true, Ordering::AcqRel) {
            let _ = self.thread.send(Signal::Wake);
        }
        Ok(())
    }

    pub(crate) fn register<F: FnMut() -> io::Result<Next> + 'static>(
        &self,
        target_id: u64,
        create: impl FnOnce() -> io::Result<F> + Send + 'static,
        finished: impl FnOnce(io::Result<()>) + Send + 'static,
    ) -> io::Result<()> {
        self.thread
            .send(Signal::Register {
                ready: self.ready.clone(),
                target_id,
                create: Box::new(move || Ok(Box::new(create()?))),
                finished: Box::new(finished),
            })
            .map_err(|_| io::Error::other("renderer thread stopped"))
    }
}

#[derive(Clone)]
pub(crate) struct SequenceThread(mpsc::Sender<Signal>);

impl SequenceThread {
    pub(crate) fn start(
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

    pub(crate) fn channel<T>(&self) -> (SequenceSender<T>, mpsc::Receiver<T>) {
        let (commands, receiver) = mpsc::channel();
        let sender = SequenceSender {
            commands,
            ready: Arc::new(AtomicBool::new(false)),
            thread: self.0.clone(),
        };
        (sender, receiver)
    }

    #[cfg(test)]
    pub(crate) fn test_channel<T>() -> (SequenceSender<T>, mpsc::Receiver<T>) {
        Self(mpsc::channel().0).channel()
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
                        deadline: Some(Instant::now()),
                        finished,
                    }),
                    Ok(Err(error)) => finished(Err(error)),
                    Err(payload) => finished(Err(crate::page_error::panic_error(payload))),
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
                        let Sequence { task, finished, .. } = sequences.remove(i);
                        // Teardown is also Page code. Unwinding from a queued
                        // task's destructor must not terminate sibling Pages.
                        let dropped = catch_unwind(AssertUnwindSafe(|| drop(task)));
                        let result = stopped
                            .map_err(crate::page_error::panic_error)
                            .and_then(|next| next.map(|_| ()))
                            .and(dropped.map_err(crate::page_error::panic_error));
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
