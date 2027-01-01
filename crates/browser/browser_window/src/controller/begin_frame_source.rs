//! The host orders the logical phases of one physical BeginFrame. Clock
//! selection belongs to the embedding, frame timing to the browser library.
pub use browser::begin_frame_source::BeginFrame;
use browser::begin_frame_source::{ExternalBeginFrameSource, QueuedFrameNotify};
use foundation::begin_frame::BeginFrameSource;
use platform::vsync::{VSyncCallback, VSyncProvider};
use std::io;
use std::sync::{Arc, Mutex};

const LOGICAL_FRAME_SOURCE_COUNT: usize = 3;

#[derive(Default)]
struct OrderedFrameDispatch {
    // Browser windows bind their command queue before registering clients.
    // Standalone sources without a host queue dispatch directly.
    input_queue: std::sync::OnceLock<QueuedFrameNotify>,
    clients: Mutex<[Option<QueuedFrameNotify>; LOGICAL_FRAME_SOURCE_COUNT]>,
}

impl OrderedFrameDispatch {
    fn issue(&self, frame: BeginFrame) {
        if let Some(post) = self.input_queue.get() {
            post(frame);
        } else {
            self.dispatch(frame);
        }
    }

    fn dispatch(&self, frame: BeginFrame) {
        // These logical clients are ordered phases of one browser frame, not
        // independent BeginFrameObservers. FrameDemand already gates the
        // physical source. Once it emits a pulse, input, compositor and display
        // must all observe that same identity in order. Gating the phases again
        // can consume Page demand in one phase while another keeps the source
        // active, leaving BeginMainFrame permanently outstanding.
        for index in 0..LOGICAL_FRAME_SOURCE_COUNT {
            let callback = self.clients.lock().unwrap()[index].clone();
            if let Some(callback) = callback {
                callback(frame);
            }
        }
    }

    fn set_client(&self, index: usize, client: QueuedFrameNotify) -> io::Result<()> {
        let mut clients = self.clients.lock().unwrap();
        let Some(slot) = clients.get_mut(index) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "begin-frame logical source index is out of range",
            ));
        };
        if slot.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "begin-frame logical source already has a client",
            ));
        }
        *slot = Some(client);
        Ok(())
    }
}

/// One physical VSync source with three ordered logical frame sources.
/// Logical sources share frame identity and demand; their index controls only
/// delivery order: input (0), compositor (1), display scheduler (2).
pub struct OrderedBeginFrameSource {
    source: Arc<ExternalBeginFrameSource>,
    dispatch: Arc<OrderedFrameDispatch>,
}

/// Both clients observe the same physical pulse, in compositor then display order.
pub(super) struct WindowFrameSources {
    pub compositor: Arc<LogicalBeginFrameSource>,
    pub display: Arc<LogicalBeginFrameSource>,
}

impl OrderedBeginFrameSource {
    pub fn new(
        connect: impl FnOnce(VSyncCallback) -> io::Result<Box<dyn VSyncProvider>>,
    ) -> io::Result<Self> {
        let dispatch = Arc::new(OrderedFrameDispatch::default());
        let output = dispatch.clone();
        let source =
            ExternalBeginFrameSource::new(connect, Arc::new(move |frame| output.issue(frame)))?;
        Ok(Self {
            source: Arc::new(source),
            dispatch,
        })
    }

    /// The clock posts to the input FIFO so a pulse cannot overtake a
    /// previously queued command. All phases run when the host dequeues it.
    pub(super) fn bind(self, post: QueuedFrameNotify) -> io::Result<WindowFrameSources> {
        self.dispatch
            .input_queue
            .set(post)
            .map_err(|_| io::Error::other("frame source already has an input queue"))?;
        // Input is already dispatched on receipt of its command.
        self.GetFrameSource(0)?.SetClient(Arc::new(|_| {}))?;
        Ok(WindowFrameSources {
            compositor: self.GetFrameSource(1)?,
            display: self.GetFrameSource(2)?,
        })
    }

    fn GetFrameSource(&self, index: usize) -> io::Result<Arc<LogicalBeginFrameSource>> {
        if index >= LOGICAL_FRAME_SOURCE_COUNT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "begin-frame logical source index is out of range",
            ));
        }
        Ok(Arc::new(LogicalBeginFrameSource {
            index,
            source: self.source.clone(),
            dispatch: self.dispatch.clone(),
        }))
    }
}

impl BeginFrameSource for OrderedBeginFrameSource {
    fn request_begin_frame(&self) {
        self.source.request_begin_frame();
    }

    fn set_display(&self, display_id: u32) {
        self.source.set_display(display_id);
    }
}

pub struct LogicalBeginFrameSource {
    index: usize,
    source: Arc<ExternalBeginFrameSource>,
    dispatch: Arc<OrderedFrameDispatch>,
}

impl LogicalBeginFrameSource {
    pub(crate) fn dispatch_queued(&self, frame: BeginFrame) {
        self.dispatch.dispatch(frame);
    }

    pub fn set_paused(&self, paused: bool) {
        self.source.set_paused(paused);
    }

    pub fn update_display(&self, screen: platform::display::ScreenInfo) {
        self.source
            .update_display(screen.display_id, screen.interval());
    }

    pub fn SetClient(&self, client: QueuedFrameNotify) -> io::Result<()> {
        self.dispatch.set_client(self.index, client)
    }
}

impl BeginFrameSource for LogicalBeginFrameSource {
    fn request_begin_frame(&self) {
        self.source.request_begin_frame();
    }

    fn set_display(&self, display_id: u32) {
        self.source.set_display(display_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platform::vsync::VSyncTick;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    struct ManualClock {
        requests: Arc<AtomicUsize>,
        tick: VSyncCallback,
    }

    impl VSyncProvider for ManualClock {
        fn request_vsync(&self) {
            self.requests.fetch_add(1, Ordering::Relaxed);
        }

        fn set_display(&self, _: u32) -> io::Result<()> {
            // A final callback from the previous monitor while Stop waits.
            (self.tick)(pulse(Instant::now(), Duration::from_millis(16)));
            Ok(())
        }
    }

    fn pulse(timestamp: Instant, interval: Duration) -> VSyncTick {
        VSyncTick {
            timestamp,
            interval,
            display_time: Some(timestamp + interval),
            animation_tick: true,
            timer_fallback: false,
        }
    }

    #[test]
    fn suspended_clock_retains_demand_and_rejects_stale_pulses() {
        let requests = Arc::new(AtomicUsize::new(0));
        let mut clock = None;
        let physical = OrderedBeginFrameSource::new(|tick| {
            clock = Some(tick.clone());
            Ok(Box::new(ManualClock {
                requests: requests.clone(),
                tick,
            }))
        })
        .unwrap();
        let source = physical.GetFrameSource(1).unwrap();
        let tick = clock.unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        source
            .SetClient(Arc::new(move |frame| tx.send(frame).unwrap()))
            .unwrap();
        let start = Instant::now();
        let interval = Duration::from_millis(16);
        source.request_begin_frame();
        source.set_paused(true);
        tick(pulse(start, interval));
        source.set_display(7);
        source.request_begin_frame();
        assert!(rx.try_recv().is_err());
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        source.set_paused(false);
        source.set_paused(false);
        assert_eq!(requests.load(Ordering::Relaxed), 2);
        assert!(rx.try_recv().is_err());
        tick(pulse(start + interval, interval));
        assert_eq!(rx.try_recv().unwrap().frame_time, start + interval);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn queued_pulse_cannot_overtake_host_input_or_issue_viz_early() {
        let mut clock = None;
        let source = OrderedBeginFrameSource::new(|tick| {
            clock = Some(tick.clone());
            Ok(Box::new(ManualClock {
                requests: Arc::default(),
                tick,
            }))
        })
        .unwrap();
        let (post, queue) = std::sync::mpsc::channel();
        let host = post.clone();
        let sources = source
            .bind(Arc::new(move |f| host.send(Some(f)).unwrap()))
            .unwrap();
        let observed = Arc::new(Mutex::new(Vec::new()));
        for (i, source) in [(2, &sources.display), (1, &sources.compositor)] {
            let log = observed.clone();
            source
                .SetClient(Arc::new(move |_| log.lock().unwrap().push(i)))
                .unwrap();
        }
        post.send(None).unwrap(); // Same sender as the touch batch.
        sources.compositor.request_begin_frame();
        clock.unwrap()(pulse(Instant::now(), Duration::from_millis(8)));
        assert!(queue.recv().unwrap().is_none());
        assert!(observed.lock().unwrap().is_empty());
        sources
            .compositor
            .dispatch_queued(queue.recv().unwrap().unwrap());
        assert_eq!(*observed.lock().unwrap(), [1, 2]);
    }

    #[test]
    fn logical_sources_dispatch_one_frame_in_index_order() {
        let requests = Arc::new(AtomicUsize::new(0));
        let mut clock = None;
        let source = OrderedBeginFrameSource::new(|tick| {
            clock = Some(tick.clone());
            Ok(Box::new(ManualClock {
                requests: requests.clone(),
                tick,
            }))
        })
        .unwrap();
        let tick = clock.unwrap();
        let observed = Arc::new(Mutex::new(Vec::new()));
        for index in [2usize, 0, 1] {
            let output = observed.clone();
            source
                .GetFrameSource(index)
                .unwrap()
                .SetClient(Arc::new(move |frame| {
                    output.lock().unwrap().push((index, frame));
                }))
                .unwrap();
        }
        // Both phases request the same physical frame.
        source.GetFrameSource(1).unwrap().request_begin_frame();
        source.GetFrameSource(2).unwrap().request_begin_frame();
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        source.set_display(42);
        assert!(observed.lock().unwrap().is_empty());
        let now = Instant::now();
        let interval = Duration::from_millis(8);
        tick(pulse(now, Duration::ZERO));
        tick(pulse(now, interval));
        let frames = observed.lock().unwrap();
        assert_eq!(frames.len(), 3);
        for (index, (phase, frame)) in frames.iter().enumerate() {
            assert_eq!(*phase, index);
            assert_eq!(frame.source_id, frames[0].1.source_id);
            assert_eq!(frame.sequence_number, 1);
            assert_eq!(frame.frame_time, now);
            assert_eq!(frame.interval, interval);
            assert_eq!(frame.display_time, Some(now + interval));
        }
    }
}
