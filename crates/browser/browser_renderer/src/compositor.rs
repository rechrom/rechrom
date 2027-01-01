//! One widget's compositor sequence. The embedding supplies its mailbox
//! vocabulary. The renderer owns task priority, deadlines and worker wakeups.
//! Source: NonMainThreadSchedulerHelper and CompositorThreadEventQueue.
use crate::{Executor, ExecutorTask, TaskRunner};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Stop,
    InputBlocking,
    Input,
    Frame,
    Barrier,
    Pump,
    Delayed(Instant),
    Normal,
}

/// The renderer never needs the Page, its input events or its proxy types.
pub trait CompositorCommand: Sized + Send + 'static {
    const STOP: Self;
    fn kind(&self) -> TaskKind;
    fn pump() -> Self;
    fn task(due: Option<Instant>, task: ExecutorTask) -> Self;

    fn coalesce(&mut self, _newer: &Self) -> bool {
        false
    }
}

/// Each completion requests a poll. While a poll runs, keep the request
/// latched until its caller has published the current outputs.
struct Wake<C> {
    sender: TaskRunner<C>,
    state: AtomicU8,
}

impl<C: CompositorCommand> Wake<C> {
    const REQUESTED: u8 = 1;
    const POLLING: u8 = 2;

    fn request(&self) {
        if self.state.fetch_or(Self::REQUESTED, Ordering::AcqRel) == 0 {
            self.post();
        }
    }

    fn post(&self) {
        if self.sender.send(C::pump()).is_err() {
            self.state.store(0, Ordering::Release);
        }
    }

    fn poll<R>(&self, turn: impl FnOnce() -> R) -> R {
        self.state.swap(Self::POLLING, Ordering::AcqRel);
        let result = turn();
        if self.state.fetch_and(!Self::POLLING, Ordering::AcqRel) & Self::REQUESTED != 0 {
            self.post();
        }
        result
    }
}

struct Worker<C> {
    wake: Arc<Wake<C>>,
    raster: Option<Arc<dyn Executor>>,
}

impl<C: CompositorCommand> Worker<C> {
    fn wrap(&self, task: ExecutorTask) -> ExecutorTask {
        let wake = self.wake.clone();
        let name = if self.raster.is_some() {
            "RasterExecutor.Task"
        } else {
            "CompositorExecutor.Task"
        };
        let context = browser_tracing::context();
        Box::new(move || {
            use browser_tracing::timeline as tl;
            let _context = browser_tracing::scope(context);
            let _span = tl::span(tl::DETAIL, "RunTask", &|| tl::json!({"src_func":name}));
            task();
            wake.request();
        })
    }

    // cc::Scheduler posts its own BeginImplFrame deadline. Keep even a
    // zero-delay post on this sequence, without an intermediate pool hop.
    fn post(&self, due: Option<Instant>, task: ExecutorTask) -> io::Result<()> {
        self.wake
            .sender
            .send(C::task(due, task))
            .map_err(|_| io::Error::other("compositor thread stopped"))
    }
}

impl<C: CompositorCommand> Executor for Worker<C> {
    fn execute(&self, task: ExecutorTask) -> io::Result<()> {
        let task = self.wrap(task);
        match &self.raster {
            Some(worker) => worker.execute(task),
            None => self.post(None, task),
        }
    }

    fn execute_after(&self, delay: Duration, task: ExecutorTask) -> io::Result<()> {
        let task = self.wrap(task);
        match &self.raster {
            Some(worker) => worker.execute_after(delay, task),
            None => self.post((!delay.is_zero()).then(|| Instant::now() + delay), task),
        }
    }
}

pub struct CompositorQueue<C> {
    receiver: mpsc::Receiver<C>,
    wake: Arc<Wake<C>>,
    ready: VecDeque<C>,
    blocking: VecDeque<C>,
    delayed: BTreeMap<Instant, Vec<C>>,
    frame_due: bool,
}

impl<C: CompositorCommand> CompositorQueue<C> {
    pub fn new(receiver: mpsc::Receiver<C>, sender: TaskRunner<C>) -> Self {
        Self {
            receiver,
            wake: Arc::new(Wake {
                sender,
                state: AtomicU8::new(0),
            }),
            ready: VecDeque::new(),
            blocking: VecDeque::new(),
            delayed: BTreeMap::new(),
            frame_due: false,
        }
    }

    pub fn executor(&self) -> Arc<dyn Executor> {
        Arc::new(Worker {
            wake: self.wake.clone(),
            raster: None,
        })
    }

    pub fn raster_executor(&self, worker: Arc<dyn Executor>) -> Arc<dyn Executor> {
        Arc::new(Worker {
            wake: self.wake.clone(),
            raster: Some(worker),
        })
    }

    pub fn request_poll(&self) {
        self.wake.request();
    }

    pub fn poll<R>(&self, turn: impl FnOnce() -> R) -> R {
        self.wake.poll(turn)
    }

    /// Take a snapshot before selecting work. A frame released by the input
    /// deadline precedes new mail. Delayed tasks join the tail in due order.
    pub fn receive(&mut self, resumed: Option<C>) -> Instant {
        if let Some(frame) = resumed {
            self.ready.push_front(frame);
        }
        let first_new = self.ready.len();
        self.ready.extend(self.receiver.try_iter());
        let now = Instant::now();
        // A post already due at the snapshot keeps its position in the
        // mailbox. Only future work moves to the delayed queue.
        let mut index = first_new;
        while index < self.ready.len() {
            if let TaskKind::Delayed(at) = self.ready[index].kind() {
                if at > now {
                    self.delayed
                        .entry(at)
                        .or_default()
                        .push(self.ready.remove(index).unwrap());
                    continue;
                }
            }
            index += 1;
        }
        self.release_due(now);
        now
    }

    fn release_due(&mut self, now: Instant) {
        while self.deadline().is_some_and(|at| at <= now) {
            self.ready.extend(self.delayed.pop_first().unwrap().1);
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.delayed.first_key_value().map(|(&at, _)| at)
    }

    pub fn is_idle(&self) -> bool {
        self.ready.is_empty() && self.blocking.is_empty()
    }

    pub fn has_frame(&self) -> bool {
        self.ready.iter().any(|c| c.kind() == TaskKind::Frame)
    }

    /// Stop outranks the input-blocking FIFO. A document or proxy boundary
    /// fences ordinary input. Once input overtakes a pending frame, the
    /// next batch cannot keep overtaking it. A skipped frame still owes Viz
    /// a response, which the caller sends using its original payload.
    pub fn select(&mut self, mut skipped: impl FnMut(C)) -> Option<C> {
        use TaskKind::*;
        let last_frame = self.ready.iter().rposition(|c| c.kind() == Frame);
        let mut pump = false;
        let mut input = None;
        let mut frame = None;
        let mut stop = None;
        let mut fenced = false;
        let mut position = 0;
        for index in 0..self.ready.len() {
            let command = self.ready.pop_front().unwrap();
            match command.kind() {
                InputBlocking => {
                    self.blocking.push_back(command);
                    continue;
                }
                Frame if Some(index) != last_frame => {
                    skipped(command);
                    continue;
                }
                Pump if pump => continue,
                Pump => pump = true,
                Stop => {
                    stop.get_or_insert(position);
                }
                Barrier => fenced = true,
                Frame if !fenced => frame = Some(position),
                Input => {
                    if position > 0 && self.ready.back_mut().unwrap().coalesce(&command) {
                        continue;
                    }
                    if !fenced {
                        input.get_or_insert(position);
                    }
                }
                _ => {}
            }
            self.ready.push_back(command);
            position += 1;
        }
        if let Some(index) = stop {
            return self.ready.remove(index);
        }
        if let Some(command) = self.blocking.pop_front() {
            return Some(command);
        }
        let next = if self.frame_due {
            frame.or(input)
        } else {
            input
        };
        let command = self.ready.remove(next.unwrap_or(0))?;
        match command.kind() {
            Frame => self.frame_due = false,
            Input if frame.is_some() => self.frame_due = true,
            _ => {}
        }
        Some(command)
    }
}

#[cfg(test)]
mod tests {
    use super::{TaskKind::*, *};

    struct Job(TaskKind, u8, Option<ExecutorTask>);

    impl CompositorCommand for Job {
        const STOP: Self = Self(Stop, 0, None);
        fn kind(&self) -> TaskKind {
            self.0
        }
        fn pump() -> Self {
            Self(Pump, 0, None)
        }
        fn task(due: Option<Instant>, task: ExecutorTask) -> Self {
            Self(due.map_or(Normal, Delayed), 0, Some(task))
        }
        fn coalesce(&mut self, newer: &Self) -> bool {
            if self.0 != Input {
                return false;
            }
            self.1 += newer.1;
            true
        }
    }

    fn mailbox() -> (TaskRunner<Job>, CompositorQueue<Job>) {
        let (sender, receiver) = TaskRunner::test_channel();
        (sender.clone(), CompositorQueue::new(receiver, sender))
    }

    #[test]
    fn input_may_overtake_one_frame_but_cannot_starve_it_or_cross_a_proxy() {
        let (sender, mut queue) = mailbox();
        for (kind, id) in [(Normal, 1), (Frame, 2), (Input, 3), (Input, 4)] {
            sender.send(Job(kind, id, None)).unwrap();
        }
        queue.receive(None);
        assert_eq!(queue.select(drop).unwrap().1, 7);
        sender.send(Job(Input, 5, None)).unwrap();
        queue.receive(None);
        assert_eq!(queue.select(drop).unwrap().1, 2);
        assert_eq!(queue.select(drop).unwrap().1, 5);
        sender.send(Job(Barrier, 6, None)).unwrap();
        sender.send(Job(Input, 8, None)).unwrap();
        queue.receive(None);
        for id in [1, 6, 8] {
            assert_eq!(queue.select(drop).unwrap().1, id);
        }
        assert!(queue.is_idle());
    }

    #[test]
    fn shutdown_precedes_blocking_fifo_and_superseded_pulses_are_reported_once() {
        let (sender, mut queue) = mailbox();
        for (kind, id) in [
            (Frame, 1),
            (InputBlocking, 2),
            (Pump, 3),
            (Stop, 4),
            (InputBlocking, 5),
            (Frame, 6),
            (Pump, 7),
        ] {
            sender.send(Job(kind, id, None)).unwrap();
        }
        queue.receive(Some(Job(Frame, 0, None)));
        let mut skipped = Vec::new();
        for id in [4, 2, 5, 3, 6] {
            assert_eq!(queue.select(|job| skipped.push(job.1)).unwrap().1, id);
        }
        assert_eq!(skipped, [0, 1]);
        assert!(queue.is_idle());
    }

    #[test]
    fn delayed_posts_use_deadline_then_fifo_order() {
        let (sender, mut queue) = mailbox();
        let first = Instant::now() + Duration::from_secs(60);
        let last = first + Duration::from_millis(1);
        for (deadline, id) in [(last, 1), (first, 2), (first, 3)] {
            sender.send(Job(Delayed(deadline), id, None)).unwrap();
        }
        queue.receive(None);
        assert!(queue.is_idle());
        assert_eq!(queue.deadline(), Some(first));
        queue.release_due(first);
        assert_eq!(queue.deadline(), Some(last));
        queue.release_due(last);
        assert_eq!(queue.deadline(), None);
        for id in [2, 3, 1] {
            assert_eq!(queue.select(drop).unwrap().1, id);
        }
    }

    #[test]
    fn raster_completions_during_publication_request_one_followup_poll() {
        let (_, mut queue) = mailbox();
        let raster = queue.raster_executor(executor::inline());
        queue.executor().execute(Box::new(|| {})).unwrap();
        queue.receive(None);
        queue.select(drop).unwrap().2.unwrap()();
        queue.request_poll();
        queue.receive(None);
        assert_eq!(queue.select(drop).unwrap().kind(), Pump);
        assert!(queue.is_idle());
        queue.poll(|| {
            raster.execute(Box::new(|| {})).unwrap();
            raster.execute(Box::new(|| {})).unwrap();
            assert!(queue.receiver.try_recv().is_err());
        });
        assert_eq!(queue.receiver.try_recv().unwrap().kind(), Pump);
        assert!(queue.receiver.try_recv().is_err());
    }
}
