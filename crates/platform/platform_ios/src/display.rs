//! Screen geometry and demand-driven display timing. See output.rs for output.
use super::{Event, Handle, Scene, View};
use platform::{
    display::{ColorGamut, DisplayProvider, ScreenInfo, ScreenRect},
    host::{output::OutputSize, window::WindowMetrics, SceneClock},
    vsync::{VSyncCallback, VSyncProvider, VSyncTick},
};
use std::{
    cell::Cell,
    io,
    rc::Rc,
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant},
};

extern "C" {
    fn rc_arm_link(view: View);
    fn CACurrentMediaTime() -> f64;
}

#[repr(C)]
pub struct Geometry {
    width: u32,
    height: u32,
    scale: f64,
    x: i32,
    y: i32,
    screen_width: i32,
    screen_height: i32,
    hz: u32,
    angle: u16,
    p3: bool,
    safe_top: u32,
    safe_bottom: u32,
}
impl Geometry {
    pub(super) fn screen(&self) -> ScreenInfo {
        let rect = ScreenRect::new(0, 0, self.screen_width, self.screen_height);
        let mut screen = ScreenInfo::new(rect, self.scale);
        screen.orientation_angle = self.angle;
        screen.refresh_rate_millihertz = self.hz.checked_mul(1000).filter(|v| *v > 0);
        if self.p3 {
            screen.gamut = ColorGamut::DisplayP3;
        }
        screen
    }
    pub(super) fn metrics(&self) -> WindowMetrics {
        WindowMetrics {
            pixels: OutputSize {
                width: self.width,
                height: self.height,
                scale: self.scale,
            },
            origin_dip: Some((self.x, self.y)),
            content_safe_area: Some(platform::display::SafeAreaInsets {
                top: self.safe_top,
                bottom: self.safe_bottom,
                ..Default::default()
            }),
        }
    }
}
#[derive(Clone)]
pub(super) struct Display(pub Rc<Cell<ScreenInfo>>);
impl DisplayProvider for Display {
    fn screen_info(&self) -> Option<ScreenInfo> {
        Some(self.0.get())
    }
}
#[no_mangle]
extern "C" fn rc_viewport_inset_bottom(scene: &Scene, pixels: u32) {
    scene.send(Event::ViewportInsetBottom(pixels));
}

#[no_mangle]
extern "C" fn rc_geometry(scene: &Scene, geometry: &Geometry, resume: bool) {
    scene.display.0.set(geometry.screen());
    let metrics = geometry.metrics();
    scene.send(if resume {
        Event::Resume(metrics)
    } else {
        Event::Resize(metrics)
    });
}

// external_begin_frame_source_ios.mm:109-120,228-243. While the display
// link is running, requesting another pulse needs no main queue round trip.
#[derive(Default, PartialEq)]
enum LinkState {
    #[default]
    Paused,
    Requested,
    Running,
}

impl LinkState {
    fn request(&mut self) -> bool {
        std::mem::replace(self, Self::Requested) == Self::Paused
    }

    fn consume(&mut self, input: bool) -> bool {
        // The first touch can offer its current cycle before browser demand
        // crosses the input queue. FrameDemand retains that opportunity.
        let deliver = *self == Self::Requested || input;
        *self = if deliver { Self::Running } else { Self::Paused };
        deliver
    }
}

// One scene, one current UI update. BeginFrame preserves the exact VSync
// timestamp. An older worker finishing after timeout cannot release a
// newer update, and a completion before wait is remembered.
#[derive(Default)]
enum FrameState {
    #[default]
    Cancelled,
    Pending(Instant),
    Finished(f64),
}

// Mirrors RCFrameWait. Native host seconds bracket the condition wait,
// excluding the layer assignment and the rest of the UIKit callback.
#[repr(C)]
#[derive(Default)]
struct FrameWait {
    start: f64,
    end: f64,
    signal: f64,
    calls: u32,
    timed_out: bool,
    expired: bool,
}

#[derive(Default)]
pub(super) struct FrameSignal {
    state: Mutex<FrameState>,
    wake: Condvar,
}

impl FrameSignal {
    fn arm(&self, tick: Instant) {
        *self.state.lock().unwrap() = FrameState::Pending(tick);
    }

    pub(super) fn finish(&self, tick: Instant) {
        let mut state = self.state.lock().unwrap();
        if matches!(*state, FrameState::Pending(time) if time == tick) {
            *state = FrameState::Finished(unsafe { CACurrentMediaTime() });
            self.wake.notify_one();
        }
    }

    pub(super) fn cancel(&self) {
        *self.state.lock().unwrap() = FrameState::Cancelled;
        self.wake.notify_one();
    }

    fn wait(&self, tick: Instant, deadline: Instant) -> FrameWait {
        let mut result = FrameWait::default();
        let mut state = self.state.lock().unwrap();
        while matches!(*state, FrameState::Pending(time) if time == tick) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                *state = FrameState::Cancelled;
                result.expired = true;
                break;
            }
            if result.calls == 0 {
                result.start = unsafe { CACurrentMediaTime() };
            }
            let (guard, status) = self.wake.wait_timeout(state, remaining).unwrap();
            result.end = unsafe { CACurrentMediaTime() };
            result.calls += 1;
            result.timed_out |= status.timed_out();
            state = guard;
        }
        if let FrameState::Finished(signal) = *state {
            result.signal = signal;
        }
        result
    }
}

pub(super) struct Link {
    pub(super) frame: Arc<FrameSignal>,
    state: Arc<Mutex<LinkState>>,
    handle: Arc<Handle>,
    callback: Mutex<Option<Weak<dyn Fn(VSyncTick) + Send + Sync>>>,
}
impl Link {
    pub(super) fn new(handle: Arc<Handle>) -> Self {
        Self {
            handle,
            frame: Arc::default(),
            callback: Mutex::default(),
            state: Arc::default(),
        }
    }
    pub(super) fn connect(&self, callback: VSyncCallback) -> io::Result<Box<dyn VSyncProvider>> {
        *self.callback.lock().unwrap() = Some(Arc::downgrade(&callback));
        Ok(Box::new(Subscription {
            handle: self.handle.clone(),
            _callback: callback,
            state: self.state.clone(),
        }))
    }
}
struct Subscription {
    state: Arc<Mutex<LinkState>>,
    handle: Arc<Handle>,
    _callback: VSyncCallback,
}
impl VSyncProvider for Subscription {
    fn request_vsync(&self) {
        if !self.state.lock().unwrap().request() {
            return;
        }
        self.handle.post(|scene| {
            if let Some(scene) = scene {
                unsafe { rc_arm_link(scene.window.0) }
            }
        });
    }
}

fn display_tick(
    clock: &SceneClock,
    model: f64,
    now: f64,
    interval: Duration,
    target: f64,
) -> VSyncTick {
    let timestamp = clock.at(model, now);
    // UIKit's estimate can be more than one interval ahead. Only the
    // drawable's presented handler provides actual presentation feedback.
    let display_time = if target.is_finite() && target > model {
        Some(clock.at(target, now))
    } else {
        timestamp.checked_add(interval)
    };
    VSyncTick {
        timestamp,
        interval,
        display_time,
        animation_tick: true,
        timer_fallback: false,
    }
}

#[no_mangle]
extern "C" fn rc_tick(
    scene: &Scene,
    model_time: f64,
    media_now: f64,
    period: f64,
    estimated_presentation: f64,
    input: bool,
    wait_for_output: bool,
    animation_tick: bool,
) -> bool {
    let Ok(interval) = Duration::try_from_secs_f64(period) else {
        return true;
    };
    if interval.is_zero() {
        return true;
    }
    if !scene.link.state.lock().unwrap().consume(input) {
        return false;
    }
    let callback = scene
        .link
        .callback
        .lock()
        .unwrap()
        .as_ref()
        .and_then(Weak::upgrade);
    if let Some(callback) = callback {
        let mut tick = display_tick(
            &scene.clock,
            model_time,
            media_now,
            interval,
            estimated_presentation,
        );
        tick.animation_tick = animation_tick;
        if wait_for_output {
            scene.link.frame.arm(tick.timestamp);
        }
        callback(tick);
    }
    true
}

// Called only from the UIKit pre-commit phase, outside the source callback.
#[no_mangle]
extern "C" fn rc_wait_frame(scene: &Scene, model: f64, deadline: f64, now: f64) -> FrameWait {
    let tick = scene.clock.at(model, now);
    scene.link.frame.wait(tick, scene.clock.at(deadline, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demand_coalesces_and_input_can_wake_an_idle_update() {
        let mut state = LinkState::default();
        assert!(!state.consume(false));
        assert!(state.request());
        assert!(!state.request());
        assert!(state.consume(false));
        assert!(!state.request());
        assert!(state.consume(false));
        assert!(!state.consume(false));
        assert!(state.consume(true));
        assert!(!state.consume(false));
        assert!(state.request());
    }

    #[test]
    fn model_time_period_and_presentation_estimate_stay_independent() {
        let clock = SceneClock::default();
        let origin = clock.at(42., 42.);
        let interval = Duration::from_secs_f64(1. / 120.);
        let tick = display_tick(&clock, 42.0009, 42., interval, 42.017);
        assert_eq!(tick.timestamp - origin, Duration::from_micros(900));
        assert_eq!(tick.interval, interval);
        assert_eq!(
            tick.display_time.unwrap() - origin,
            Duration::from_millis(17)
        );
        let next = display_tick(&clock, 42.0259, 42.028, interval, 0.);
        assert_eq!(next.timestamp - tick.timestamp, Duration::from_millis(25));
        assert_eq!(next.display_time, Some(next.timestamp + interval));
    }
}
