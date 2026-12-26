//! ExternalBeginFrameSource and delay-based fallback share frame numbering,
//! demand and delivery. An embedder connects one system clock to an enqueue-only
//! sink. No Window, Tab or platform event loop is required here.
//!
//! Chromium components/viz/common/frame_sinks/external_begin_frame_source_ios.mm
//! (155-185, 228-243) converts the system pulse into BeginFrameArgs. The
//! platform owns the native clock and converts its times to Instant.
use foundation::begin_frame::{BeginFrameArgs, BeginFrameSource};
use platform::vsync::{VSyncCallback, VSyncProvider, VSyncTick};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct BeginFrame {
    pub args: BeginFrameArgs,
    /// Whether the host dispatched a display animation step in this update.
    /// An input-only update can still render and submit a new image.
    pub animation_tick: bool,
    /// The display's estimated target display time, not a scanout confirmation.
    /// Timer fallback and synthetic callers have no source display target.
    pub display_time: Option<Instant>,
}

impl From<BeginFrameArgs> for BeginFrame {
    fn from(args: BeginFrameArgs) -> Self {
        Self {
            args,
            display_time: None,
            animation_tick: true,
        }
    }
}

impl std::ops::Deref for BeginFrame {
    type Target = BeginFrameArgs;
    fn deref(&self) -> &Self::Target {
        &self.args
    }
}

/// An infallible enqueue-only callback into the owner's command queue. It must
/// not execute Page, invoke client code, or block waiting for the owner thread.
/// This is CVDisplayLinkMac's PostTask-to-register-thread boundary.
pub type QueuedFrameNotify = Arc<dyn Fn(BeginFrame) + Send + Sync>;
static NEXT_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

struct BeginFrameArgsGenerator {
    next_sequence_number: u64,
    next_expected_frame_time: Option<Instant>,
}

impl Default for BeginFrameArgsGenerator {
    fn default() -> Self {
        Self {
            next_sequence_number: 1,
            next_expected_frame_time: None,
        }
    }
}

impl BeginFrameArgsGenerator {
    fn generate(
        &mut self,
        source_id: u64,
        frame_time: Instant,
        deadline: Instant,
        interval: Duration,
    ) -> BeginFrameArgs {
        // viz::BeginFrameSource::BeginFrameArgsGenerator counts elapsed ticks
        // even when demand was idle. Its 5% margin tolerates callback jitter.
        let skipped = self.next_expected_frame_time.map_or(0, |expected| {
            let adjusted = frame_time.checked_add(interval / 20).unwrap_or(frame_time);
            let elapsed = adjusted.saturating_duration_since(expected);
            u64::try_from(elapsed.as_nanos() / interval.as_nanos()).unwrap_or(u64::MAX)
        });
        let sequence_number = self.next_sequence_number.saturating_add(skipped);
        self.next_expected_frame_time = Some(deadline);
        self.next_sequence_number = sequence_number.saturating_add(1);
        BeginFrameArgs {
            source_id,
            sequence_number,
            frame_time,
            deadline,
            interval,
        }
    }
}

#[derive(Default)]
struct FrameDemand {
    generator: BeginFrameArgsGenerator,
    latest: Option<BeginFrame>,
    last_delivered: Option<u64>,
    requested: bool,
    switching_display: bool,
    paused: bool,
}

impl FrameDemand {
    fn request(&mut self, now: Instant) -> Option<BeginFrame> {
        self.requested = true;
        // ExternalBeginFrameSourceMac::GetMissedBeginFrameArgs offers the
        // current cycle on renewed demand instead of always waiting for vsync.
        let frame = self.latest?;
        if now >= frame.deadline || self.last_delivered == Some(frame.sequence_number) {
            return None;
        }
        self.deliver(frame)
    }

    fn on_tick(&mut self, source_id: u64, tick: VSyncTick) -> Option<BeginFrame> {
        let VSyncTick {
            timestamp,
            interval,
            display_time,
            timer_fallback,
            animation_tick,
        } = tick;
        if interval.is_zero() {
            return None;
        }
        let deadline = timestamp.checked_add(interval)?;
        let args = self
            .generator
            .generate(source_id, timestamp, deadline, interval);
        let frame = BeginFrame { args, display_time, animation_tick };
        trace_vsync(frame, timer_fallback, self.requested);
        // Keep actual source phase even while idle; never synthesize a new tick.
        self.latest = Some(frame);
        if self.requested {
            self.deliver(frame)
        } else {
            None
        }
    }

    fn deliver(&mut self, frame: BeginFrame) -> Option<BeginFrame> {
        self.requested = false;
        self.last_delivered = Some(frame.sequence_number);
        Some(frame)
    }
}

// Record source pulses independently of Page demand and owner-thread delays.
fn trace_vsync(frame: BeginFrame, timer_fallback: bool, requested: bool) {
    if !browser_tracing::enabled() {
        return;
    }
    let args = frame.args;
    let delivery_lateness = Instant::now().saturating_duration_since(args.frame_time);
    let _scope = browser_tracing::scope(browser_tracing::Context {
        target_id: 1,
        source_id: args.source_id,
        frame_id: args.sequence_number,
        ..Default::default()
    });
    browser_tracing::instant_at(
        "frame",
        "VSync",
        args.frame_time,
        &[
            ("interval_ms", args.interval.as_secs_f64() * 1000.0),
            ("timer_fallback", if timer_fallback { 1.0 } else { 0.0 }),
            ("requested", if requested { 1.0 } else { 0.0 }),
            (
                "delivery_lateness_ms",
                delivery_lateness.as_secs_f64() * 1000.0,
            ),
            (
                "display_target_offset_ms",
                frame.display_time.map_or(f64::NAN, |t| {
                    t.saturating_duration_since(args.frame_time).as_secs_f64() * 1000.0
                }),
            ),
        ],
    );
}

/// The source owns the provider. Its callback holds only the timing state
/// and sink so the last source handle can shut down the native subscription.
pub struct ExternalBeginFrameSource {
    provider: Box<dyn VSyncProvider>,
    demand: Arc<Mutex<FrameDemand>>,
    enqueue: QueuedFrameNotify,
    display_change: Mutex<()>,
}

impl ExternalBeginFrameSource {
    /// Connect on the embedder's owning sequence. A provider may start
    /// sampling immediately, even before the first request.
    pub fn new(
        connect: impl FnOnce(VSyncCallback) -> io::Result<Box<dyn VSyncProvider>>,
        enqueue: QueuedFrameNotify,
    ) -> io::Result<Self> {
        let source_id = NEXT_SOURCE_ID.fetch_add(1, Ordering::Relaxed);
        let demand = Arc::new(Mutex::new(FrameDemand::default()));
        let frames = demand.clone();
        let output = enqueue.clone();
        let provider = connect(Arc::new(move |tick| {
            let mut frames = frames.lock().unwrap();
            if frames.paused || frames.switching_display {
                return;
            }
            if let Some(frame) = frames.on_tick(source_id, tick) {
                // Serialize this with missed-frame delivery. The sink only
                // posts work and never calls the source or a Page inline.
                output(frame);
            }
        }))?;
        Ok(Self {
            provider,
            demand,
            enqueue,
            display_change: Mutex::new(()),
        })
    }
}

impl BeginFrameSource for ExternalBeginFrameSource {
    fn request_begin_frame(&self) {
        let mut frames = self.demand.lock().unwrap();
        if frames.requested {
            return;
        }
        if let Some(frame) = frames.request(Instant::now()) {
            (self.enqueue)(frame);
        } else if !frames.paused && !frames.switching_display {
            drop(frames);
            self.provider.request_vsync();
        }
    }

    fn set_display(&self, display_id: u32) {
        self.update_display(Some(display_id), None);
    }
}

impl ExternalBeginFrameSource {
    /// Pause delivery without consuming outstanding demand. The first tick
    /// after resume must come from the live clock, never a cached missed frame.
    pub fn set_paused(&self, paused: bool) {
        let _change = self.display_change.lock().unwrap();
        let mut frames = self.demand.lock().unwrap();
        if frames.paused == paused {
            return;
        }
        frames.paused = paused;
        frames.latest = None;
        if !paused && frames.requested {
            drop(frames);
            self.provider.request_vsync();
        }
    }

    pub fn update_display(&self, display_id: Option<u32>, interval: Option<std::time::Duration>) {
        let _change = self.display_change.lock().unwrap();
        {
            let mut frames = self.demand.lock().unwrap();
            frames.switching_display = true;
            frames.latest = None;
        }
        // Stopping the old link can wait for a callback. Never hold the
        // demand lock across a platform call. Keep requests made mid-switch.
        if let Some(id) = display_id {
            if let Err(error) = self.provider.set_display(id) {
                eprintln!("begin_frame_source: display {id} binding failed; retaining previous display: {error}");
            }
        }
        if let Some(interval) = interval {
            self.provider.set_interval(interval);
        }
        let mut frames = self.demand.lock().unwrap();
        frames.switching_display = false;
        if frames.requested && !frames.paused {
            drop(frames);
            self.provider.request_vsync();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_frame_generator_counts_elapsed_ticks_with_jitter() {
        let mut generator = BeginFrameArgsGenerator::default();
        let base = Instant::now();
        let interval = Duration::from_millis(10);
        let first = generator.generate(7, base, base + interval, interval);
        assert_eq!(first.sequence_number, 1);
        let after_idle = base + interval * 3;
        let fourth = generator.generate(7, after_idle, after_idle + interval, interval);
        assert_eq!(fourth.sequence_number, 4);
        // A callback slightly before its nominal tick must not lose a tick.
        let jittered = base + interval * 4 - Duration::from_micros(400);
        let fifth = generator.generate(7, jittered, jittered + interval, interval);
        assert_eq!(fifth.sequence_number, 5);
        assert_eq!(fifth.frame_time, jittered);
        assert_eq!(fifth.deadline, jittered + interval);
        let source: BeginFrame = fifth.into();
        assert_eq!(source.sequence_number, 5);
        assert_eq!(source.display_time, None);
    }

    #[test]
    fn current_display_cycle_is_delivered_once_or_waits_for_next_tick() {
        let base = Instant::now();
        let interval = Duration::from_millis(10);
        let tick = |n| {
            let timestamp = base + interval * n;
            VSyncTick {
                timestamp,
                interval,
                display_time: Some(timestamp + interval),
                animation_tick: true,
                timer_fallback: false,
            }
        };
        let mut frames = FrameDemand::default();
        assert!(frames.request(base).is_none());
        assert_eq!(frames.on_tick(7, tick(0)).unwrap().sequence_number, 1);
        // Already consumed: repeated requests coalesce into the next tick.
        assert!(frames.request(base + interval / 2).is_none());
        assert!(frames.request(base + interval / 2).is_none());
        assert_eq!(frames.on_tick(7, tick(1)).unwrap().sequence_number, 2);
        // Idle tick: renewed demand receives that unconsumed source cycle.
        assert!(frames.on_tick(7, tick(2)).is_none());
        let current = frames.request(base + interval * 2 + interval / 2).unwrap();
        assert_eq!(current.sequence_number, 3);
        assert_eq!(current.frame_time, base + interval * 2);
        assert_eq!(current.display_time, Some(base + interval * 3));
        assert!(frames.request(base + interval * 2 + interval / 2).is_none());
        assert_eq!(frames.on_tick(7, tick(3)).unwrap().sequence_number, 4);
        // At or after deadline, the stale unconsumed cycle is never delivered.
        assert!(frames.on_tick(7, tick(4)).is_none());
        assert!(frames.request(base + interval * 5).is_none());
        assert_eq!(frames.on_tick(7, tick(5)).unwrap().sequence_number, 6);
    }
}
