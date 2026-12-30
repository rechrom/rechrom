//! Injectable execution of finite, owned work. No engine or Page dependencies.
pub mod completion;

use std::{
    io,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
pub type Task = Box<dyn FnOnce() + Send + 'static>;

/// A single waiting sequence with a coalescing wake. Wake must be retained
/// if posted between the scheduler checking its queue and entering wait.
/// Like MessagePump::ScheduleWork, a wake is a request to recheck the queue.
pub trait DeadlineTimer: Send + Sync {
    fn wake(&self);
    fn wait_until(&self, deadline: Option<std::time::Instant>) -> io::Result<()>;
}

#[derive(Default)]
pub struct PortableTimer {
    pending: std::sync::Mutex<bool>,
    changed: std::sync::Condvar,
}

impl DeadlineTimer for PortableTimer {
    fn wake(&self) {
        *self.pending.lock().unwrap() = true;
        self.changed.notify_one();
    }

    fn wait_until(&self, deadline: Option<std::time::Instant>) -> io::Result<()> {
        let pending = self.pending.lock().unwrap();
        let mut pending = match deadline {
            Some(deadline) => {
                self.changed
                    .wait_timeout_while(
                        pending,
                        deadline.saturating_duration_since(std::time::Instant::now()),
                        |pending| !*pending,
                    )
                    .unwrap()
                    .0
            }
            None => self
                .changed
                .wait_while(pending, |pending| !*pending)
                .unwrap(),
        };
        *pending = false;
        Ok(())
    }
}

struct DelayedTasks {
    timer: Arc<dyn DeadlineTimer>,
    stopped: std::sync::atomic::AtomicBool,
}

impl DelayedTasks {
    fn run(
        &self,
        receiver: std::sync::mpsc::Receiver<(std::time::Instant, Task)>,
        ready: Arc<PoolWorkers>,
    ) -> io::Result<()> {
        let mut pending = Vec::new();
        loop {
            pending.extend(receiver.try_iter());
            if self.stopped.load(std::sync::atomic::Ordering::Acquire) {
                return Ok(());
            }
            let next = pending
                .iter()
                .enumerate()
                .min_by_key(|(_, (deadline, _))| *deadline)
                .map(|(index, (deadline, _))| (index, *deadline));
            // Recheck time after every wake. An earlier task can be posted
            // while arming the timer, and a previous timer can still fire.
            if let Some((index, deadline)) = next {
                if deadline <= std::time::Instant::now() {
                    let (_, task) = pending.swap_remove(index);
                    ready.post(task)?;
                    continue;
                }
            }
            self.timer.wait_until(next.map(|(_, deadline)| deadline))?;
        }
    }
}

/// An accepted task runs exactly once. Implementations may execute inline or
/// on another thread. Err means it was not executed. Panics are not IO errors.
pub trait Executor: Send + Sync {
    fn execute(&self, task: Task) -> io::Result<()>;
    fn execute_after(&self, delay: Duration, task: Task) -> io::Result<()>;
    /// True when `execute` runs the task on the caller's stack before
    /// returning. Such an executor has no run loop of its own, so a sequence
    /// owner above it must hold delayed tasks and run them on a later turn
    /// instead of blocking the poster.
    fn is_inline(&self) -> bool {
        false
    }
}
#[derive(Default)]
pub struct InlineExecutor;
impl Executor for InlineExecutor {
    fn execute(&self, task: Task) -> io::Result<()> {
        task();
        Ok(())
    }

    fn execute_after(&self, delay: Duration, task: Task) -> io::Result<()> {
        std::thread::sleep(delay);
        task();
        Ok(())
    }

    fn is_inline(&self) -> bool {
        true
    }
}
/// Platform implementation. Embedders can replace this with a pool or scheduler.
/// Engines never create OS threads or depend on a JoinHandle.
pub struct ThreadExecutor {
    name: String,
    stack_size: usize,
}
impl ThreadExecutor {
    pub fn new(name: impl Into<String>, stack_size: usize) -> Self {
        Self {
            name: name.into(),
            stack_size,
        }
    }
}
impl Executor for ThreadExecutor {
    fn execute(&self, task: Task) -> io::Result<()> {
        std::thread::Builder::new()
            .name(self.name.clone())
            .stack_size(self.stack_size)
            .spawn(task)
            .map(|_| ())
    }

    fn execute_after(&self, delay: Duration, task: Task) -> io::Result<()> {
        std::thread::Builder::new()
            .name(format!("{}-timer", self.name))
            .stack_size(self.stack_size)
            .spawn(move || {
                std::thread::sleep(delay);
                task();
            })
            .map(|_| ())
    }
}
pub fn inline() -> Arc<dyn Executor> {
    Arc::new(InlineExecutor)
}

// A reusable platform pool with inline progress for nested work when saturated.
thread_local! { static CURRENT_POOL: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) }; }
static NEXT_POOL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
// Chromium base/task/thread_pool/thread_group_impl.cc:907-949,995-1035
// separates the concurrency limit from the number of workers started.
// Each Rechrom pool has its own queue, so avoid a standby thread per pool.
// A started lane stays available for subsequent bursts (including raster).
struct PoolWorkers {
    id: u64,
    name: String,
    stack_size: usize,
    initialize_thread: Arc<dyn Fn() + Send + Sync>,
    lanes: usize,
    started: AtomicUsize,
    starting: Mutex<()>,
    outstanding: Arc<AtomicUsize>,
    sender: std::sync::mpsc::Sender<Task>,
    receiver: Arc<Mutex<std::sync::mpsc::Receiver<Task>>>,
}

impl PoolWorkers {
    #[cold]
    fn start_lane_if_needed(&self) -> io::Result<()> {
        let _guard = self.starting.lock().unwrap();
        let started = self.started.load(Ordering::Relaxed);
        // Other posters can arrive out of order or finish while we wait.
        if started >= self.lanes || started >= self.outstanding.load(Ordering::SeqCst) {
            return Ok(());
        }
        let id = self.id;
        let receiver = self.receiver.clone();
        let outstanding = self.outstanding.clone();
        let initialize_thread = self.initialize_thread.clone();
        std::thread::Builder::new()
            .name(format!("{}-{}", self.name, started))
            .stack_size(self.stack_size)
            .spawn(move || {
                initialize_thread();
                CURRENT_POOL.set(Some(id));
                loop {
                    let task = receiver.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(task) = task else { break };
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
                    outstanding.fetch_sub(1, Ordering::SeqCst);
                }
            })?;
        self.started.store(started + 1, Ordering::Release);
        Ok(())
    }

    fn post(&self, task: Task) -> io::Result<()> {
        // Count queued work too. Concurrent coordinators may both submit
        // children and wait before a newly spawned lane begins executing.
        let previous = self.outstanding.fetch_add(1, Ordering::SeqCst);
        let nested = CURRENT_POOL.get() == Some(self.id);
        if previous >= self.lanes && nested {
            self.outstanding.fetch_sub(1, Ordering::SeqCst);
            task();
            return Ok(());
        }
        let started = self.started.load(Ordering::Acquire);
        if previous >= started && started < self.lanes {
            if let Err(error) = self.start_lane_if_needed() {
                self.outstanding.fetch_sub(1, Ordering::SeqCst);
                return Err(error);
            }
        }
        self.sender.send(task).map_err(|_| {
            self.outstanding.fetch_sub(1, Ordering::SeqCst);
            io::Error::other("executor stopped")
        })
    }
}

pub struct PoolExecutor {
    workers: Arc<PoolWorkers>,
    delayed_sender: Mutex<Option<std::sync::mpsc::Sender<(std::time::Instant, Task)>>>,
    delayed: Arc<DelayedTasks>,
}
impl PoolExecutor {
    pub fn new(name: &str, stack_size: usize, lanes: usize) -> io::Result<Self> {
        Self::new_with_thread_initializer(name, stack_size, lanes, Arc::new(|| {}))
    }

    /// Constructs the same reusable pool while letting the embedding apply
    /// platform thread policy before either worker or timer work begins.
    /// Engines still see only `Executor`; thread placement and QoS remain an
    /// application responsibility.
    pub fn new_with_thread_initializer(
        name: &str,
        stack_size: usize,
        lanes: usize,
        initialize_thread: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::new_with_timer(
            name,
            stack_size,
            lanes,
            initialize_thread,
            Arc::new(PortableTimer::default()),
        )
    }

    /// The timer belongs to this pool's delayed worker. Scheduling and task
    /// ownership remain with the executor.
    pub fn new_with_timer(
        name: &str,
        stack_size: usize,
        lanes: usize,
        initialize_thread: Arc<dyn Fn() + Send + Sync>,
        timer: Arc<dyn DeadlineTimer>,
    ) -> io::Result<Self> {
        if lanes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "executor requires a lane",
            ));
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        Ok(Self {
            workers: Arc::new(PoolWorkers {
                id: NEXT_POOL.fetch_add(1, Ordering::Relaxed),
                name: name.to_owned(),
                stack_size,
                initialize_thread,
                lanes,
                started: AtomicUsize::new(0),
                starting: Mutex::new(()),
                outstanding: Arc::new(AtomicUsize::new(0)),
                sender,
                receiver: Arc::new(Mutex::new(receiver)),
            }),
            delayed_sender: Mutex::new(None),
            delayed: Arc::new(DelayedTasks {
                timer,
                stopped: std::sync::atomic::AtomicBool::new(false),
            }),
        })
    }

    // An immediate-only pool needs no dedicated deadline waiter.
    // On Web each such waiter otherwise owns a Worker, Wasm instance and stack.
    fn timer_sender(&self) -> io::Result<std::sync::mpsc::Sender<(std::time::Instant, Task)>> {
        let mut slot = self.delayed_sender.lock().unwrap();
        if let Some(sender) = &*slot {
            return Ok(sender.clone());
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let ready = self.workers.clone();
        let worker = self.delayed.clone();
        let initialize_thread = self.workers.initialize_thread.clone();
        std::thread::Builder::new()
            .name(format!("{}-timer", self.workers.name))
            .stack_size(self.workers.stack_size)
            .spawn(move || {
                initialize_thread();
                if let Err(error) = worker.run(receiver, ready) {
                    eprintln!("executor-delayed-timer: {error}");
                }
            })?;
        *slot = Some(sender.clone());
        Ok(sender)
    }
}
impl Executor for PoolExecutor {
    fn execute(&self, task: Task) -> io::Result<()> {
        self.workers.post(task)
    }

    fn execute_after(&self, delay: Duration, task: Task) -> io::Result<()> {
        let deadline = std::time::Instant::now() + delay;
        self.timer_sender()?
            .send((deadline, task))
            .map_err(|_| io::Error::other("executor timer stopped"))?;
        self.delayed.timer.wake();
        Ok(())
    }
}

impl Drop for PoolExecutor {
    fn drop(&mut self) {
        if self.delayed_sender.get_mut().unwrap().is_none() {
            return;
        }
        self.delayed
            .stopped
            .store(true, std::sync::atomic::Ordering::Release);
        self.delayed.timer.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_deadline_interrupts_an_armed_timer_and_drop_wakes_an_idle_worker() {
        struct Timer {
            waits: std::sync::mpsc::Sender<Option<std::time::Instant>>,
            inner: PortableTimer,
        }
        impl DeadlineTimer for Timer {
            fn wake(&self) {
                self.inner.wake();
            }
            fn wait_until(&self, deadline: Option<std::time::Instant>) -> io::Result<()> {
                self.waits.send(deadline).unwrap();
                self.inner.wait_until(deadline)
            }
        }
        let (tx, waits) = std::sync::mpsc::channel();
        let pool = PoolExecutor::new_with_timer(
            "deadline-test",
            1024 * 1024,
            1,
            Arc::new(|| {}),
            Arc::new(Timer {
                waits: tx,
                inner: Default::default(),
            }),
        )
        .unwrap();
        let timeout = Duration::from_secs(3);
        assert!(pool.delayed_sender.lock().unwrap().is_none());
        let (tx, tasks) = std::sync::mpsc::channel();
        let later = tx.clone();
        pool.execute_after(
            Duration::from_secs(60),
            Box::new(move || later.send(2).unwrap()),
        )
        .unwrap();
        // The waiter may run before the first message arrives.
        while waits.recv_timeout(timeout).unwrap().is_none() {}
        pool.execute_after(Duration::ZERO, Box::new(move || tx.send(1).unwrap()))
            .unwrap();
        assert_eq!(tasks.recv_timeout(timeout).unwrap(), 1);
        drop(pool);
        // The timer thread drops the pending closure without waiting 60 seconds.
        assert_eq!(
            tasks.recv_timeout(timeout),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn pool_starts_only_demanded_lanes() {
        let pool = PoolExecutor::new("demand", 1024 * 1024, 3).unwrap();
        let timeout = Duration::from_secs(3);
        assert_eq!(pool.workers.started.load(Ordering::Acquire), 0);
        let (tx, started) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let first = tx.clone();
        pool.execute(Box::new(move || {
            first.send(()).unwrap();
            wait.recv_timeout(timeout).unwrap();
        }))
        .unwrap();
        started.recv_timeout(timeout).unwrap();
        assert_eq!(pool.workers.started.load(Ordering::Acquire), 1);
        pool.execute(Box::new(move || tx.send(()).unwrap()))
            .unwrap();
        started.recv_timeout(timeout).unwrap();
        assert_eq!(pool.workers.started.load(Ordering::Acquire), 2);
        release.send(()).unwrap();
    }

    #[test]
    fn implementations_execute_owned_tasks_and_pool_accepts_nested_work() {
        let local = std::thread::current().id();
        let value = Arc::new(std::sync::Mutex::new(None));
        let result = value.clone();
        InlineExecutor
            .execute(Box::new(move || {
                *result.lock().unwrap() = Some(std::thread::current().id())
            }))
            .unwrap();
        assert_eq!(*value.lock().unwrap(), Some(local));
        let pool = Arc::new(PoolExecutor::new("executor-test", 1024 * 1024, 1).unwrap());
        let nested = pool.clone();
        let (done, result) = std::sync::mpsc::channel();
        pool.execute(Box::new(move || {
            let (child, child_result) = std::sync::mpsc::channel();
            nested
                .execute(Box::new(move || {
                    child.send(std::thread::current().id()).unwrap()
                }))
                .unwrap();
            done.send(
                child_result
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .unwrap(),
            )
            .unwrap();
        }))
        .unwrap();
        assert_ne!(
            result
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap(),
            local
        );
        assert!(pool.delayed_sender.lock().unwrap().is_none());
    }
}
