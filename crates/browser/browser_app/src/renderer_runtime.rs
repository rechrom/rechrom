//! Renderer execution shared by window controllers. Chromium creates the
//! compositor thread in RenderThreadImpl::InitializeCompositorThread
//! (content/renderer/render_thread_impl.cc:802-838). Each widget still has
//! its own cc task queues and impl state (widget_base.cc:239).
use std::{
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};

#[derive(Clone)]
pub(crate) struct RendererRuntime {
    compositor: mpsc::Sender<Signal>,
    pub(crate) raster: Arc<dyn executor::Executor>,
}

// Only the factory crosses threads. The resulting task owns the sequence's
// thread-affine cc objects until Stop, including during teardown.
type Task = Box<dyn FnMut() -> Next>;
type CreateTask = Box<dyn FnOnce() -> Task + Send>;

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
        failed: Box<dyn FnOnce(io::Error) + Send>,
    },
    Wake,
}

struct Sequence {
    ready: Arc<AtomicBool>,
    target_id: u64,
    task: Task,
    deadline: Option<Instant>,
    failed: Box<dyn FnOnce(io::Error) + Send>,
}

pub(crate) struct CompositorSender<T> {
    commands: mpsc::Sender<T>,
    ready: Arc<AtomicBool>,
    compositor: mpsc::Sender<Signal>,
}

impl<T> Clone for CompositorSender<T> {
    fn clone(&self) -> Self {
        Self {
            commands: self.commands.clone(),
            ready: self.ready.clone(),
            compositor: self.compositor.clone(),
        }
    }
}

impl<T> CompositorSender<T> {
    pub(crate) fn send(&self, command: T) -> Result<(), mpsc::SendError<T>> {
        self.commands.send(command)?;
        // Publish before waking. Clearing ready before draining the mailbox
        // ensures a concurrent post is either seen or schedules another turn.
        if !self.ready.swap(true, Ordering::AcqRel) {
            let _ = self.compositor.send(Signal::Wake);
        }
        Ok(())
    }

    pub(crate) fn register<F: FnMut() -> Next + 'static>(
        &self,
        target_id: u64,
        create: impl FnOnce() -> F + Send + 'static,
        failed: impl FnOnce(io::Error) + Send + 'static,
    ) -> io::Result<()> {
        self.compositor
            .send(Signal::Register {
                ready: self.ready.clone(),
                target_id,
                create: Box::new(move || Box::new(create())),
                failed: Box::new(failed),
            })
            .map_err(|_| io::Error::other("renderer compositor stopped"))
    }
}

impl RendererRuntime {
    pub(crate) fn new(context: &browser::BrowserContext) -> io::Result<Self> {
        let (compositor, inbox) = mpsc::channel();
        let initialize = context.platform.presentation_thread.clone();
        std::thread::Builder::new()
            .name("page-compositor".into())
            .stack_size(crate::thread_stack::COMPOSITOR)
            .spawn(move || {
                initialize();
                run(inbox);
            })?;
        Ok(Self {
            compositor,
            raster: context.threads.raster_executor.clone(),
        })
    }

    pub(crate) fn channel<T>(&self) -> (CompositorSender<T>, mpsc::Receiver<T>) {
        let (commands, receiver) = mpsc::channel();
        let sender = CompositorSender {
            commands,
            ready: Arc::new(AtomicBool::new(false)),
            compositor: self.compositor.clone(),
        };
        (sender, receiver)
    }
}

fn run(inbox: mpsc::Receiver<Signal>) {
    let mut sequences = Vec::new();
    let mut deadline: Option<Instant> = None;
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
                failed,
            } = signal
            {
                let _scope = browser_tracing::scope(browser_tracing::Context {
                    target_id,
                    ..Default::default()
                });
                match catch_unwind(AssertUnwindSafe(create)) {
                    Ok(task) => sequences.push(Sequence {
                        ready,
                        target_id,
                        task,
                        deadline: Some(Instant::now()),
                        failed,
                    }),
                    Err(payload) => failed(crate::page_error::panic_error(payload)),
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
                    Ok(Next::Again) => Some(Instant::now()),
                    Ok(Next::Wait(at)) => at,
                    stopped => {
                        let Sequence { task, failed, .. } = sequences.remove(i);
                        // Teardown is also Page code. Unwinding from a queued
                        // task's destructor must not terminate sibling Pages.
                        let dropped = catch_unwind(AssertUnwindSafe(|| drop(task)));
                        if let Some(payload) = stopped.err().or(dropped.err()) {
                            failed(crate::page_error::panic_error(payload));
                        }
                        continue;
                    }
                };
            }
            if let Some(at) = sequence.deadline {
                deadline = Some(deadline.map_or(at, |earliest| at.min(earliest)));
            }
            i += 1;
        }
    }
}
