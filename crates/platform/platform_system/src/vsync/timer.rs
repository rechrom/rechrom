//! DelayBasedTimeSource with an on-demand worker shared by desktop fallback
//! and offscreen hosts.
use platform::vsync::{VSyncCallback, VSyncProvider, VSyncTick};
use platform::DeadlineTimer;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

fn finish_worker(worker: &mut Option<JoinHandle<()>>) {
    if let Some(worker) = worker.take() {
        // A notification may release its own source. In that case shutdown is
        // already signalled and the worker exits after this notification.
        if worker.thread().id() != thread::current().id() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
struct TimerDemand {
    interval: Duration,
    requested: bool,
    stopped: bool,
}

pub(super) struct TimerSource {
    shared: Arc<Mutex<TimerDemand>>,
    timer: Arc<dyn DeadlineTimer>,
    worker: Option<JoinHandle<()>>,
}

fn next_timer_frame_time(timebase: Instant, interval: Duration) -> Instant {
    let now = Instant::now();
    let remainder = now.duration_since(timebase).as_nanos() % interval.as_nanos();
    let elapsed_in_tick = Duration::new(
        (remainder / 1_000_000_000) as u64,
        (remainder % 1_000_000_000) as u32,
    );
    let mut delay = interval - elapsed_in_tick;
    // DelayBasedTimeSource skips a boundary that is less than 500us away so
    // callback jitter cannot produce two logical ticks in one display cycle.
    if delay <= Duration::from_micros(500) {
        delay += interval;
    }
    now + delay
}

fn deliver_timer_tick(frame_time: Instant, interval: Duration, notify: &VSyncCallback) {
    notify(VSyncTick {
        timestamp: frame_time,
        interval,
        display_time: None,
        animation_tick: true,
        timer_fallback: true,
    });
}

fn run_timer_worker(
    state: &Mutex<TimerDemand>,
    notify: VSyncCallback,
    timer: &dyn DeadlineTimer,
) -> io::Result<()> {
    let timebase = Instant::now();
    'schedule: loop {
        let demand = state.lock().unwrap();
        if demand.stopped {
            return Ok(());
        }
        if !demand.requested {
            drop(demand);
            timer.wait_until(None)?;
            continue;
        }
        let interval = demand.interval;
        drop(demand);

        // A wake can race the initial arm. Retain this frame's target
        // across early wakes and never emit a tick before its deadline.
        let frame_time = next_timer_frame_time(timebase, interval);
        loop {
            let mut demand = state.lock().unwrap();
            if demand.stopped {
                return Ok(());
            }
            if demand.interval != interval {
                // Keep the outstanding request, but retire the old deadline.
                continue 'schedule;
            }
            if Instant::now() >= frame_time {
                demand.requested = false;
                break;
            }
            drop(demand);
            timer.wait_until(Some(frame_time))?;
        }
        deliver_timer_tick(frame_time, interval, &notify);
    }
}

impl TimerSource {
    pub(super) fn create(
        notify: VSyncCallback,
        interval: Duration,
        timer: Arc<dyn DeadlineTimer>,
    ) -> io::Result<Box<dyn VSyncProvider>> {
        let shared = Arc::new(Mutex::new(TimerDemand {
            interval,
            ..Default::default()
        }));
        let state = shared.clone();
        let worker_timer = timer.clone();
        let worker = thread::Builder::new()
            .name("begin-frame-timer-fallback".into())
            .spawn(move || {
                // DelayBasedTimeSource runs on the compositor task runner in
                // Chromium. Keep the fallback pulse on the same scheduling
                // class as the workers that consume its frame deadline.
                crate::thread_priority::set_presentation_thread_priority();
                if let Err(error) = run_timer_worker(&state, notify, &*worker_timer) {
                    eprintln!("begin-frame-timer-fallback: {error}");
                }
            })?;
        Ok(Box::new(Self {
            shared,
            timer,
            worker: Some(worker),
        }))
    }
}

impl VSyncProvider for TimerSource {
    fn set_interval(&self, interval: Duration) {
        if super::validate_interval(interval).is_err() {
            return;
        }
        let mut demand = self.shared.lock().unwrap();
        if demand.interval != interval {
            demand.interval = interval;
            if demand.requested {
                drop(demand);
                self.timer.wake();
            }
        }
    }

    fn request_vsync(&self) {
        let mut demand = self.shared.lock().unwrap();
        if !demand.stopped && !demand.requested {
            demand.requested = true;
            drop(demand);
            self.timer.wake();
        }
    }
}

impl Drop for TimerSource {
    fn drop(&mut self) {
        self.shared.lock().unwrap().stopped = true;
        self.timer.wake();
        finish_worker(&mut self.worker);
    }
}
