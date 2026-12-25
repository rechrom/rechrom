//! Screen geometry and demand-driven display timing. See metal.rs for output.
use super::{Event, Handle, Scene, View};
use platform::{
    display::{ColorGamut, DisplayProvider, ScreenInfo, ScreenRect},
    host::{output::OutputSize, window::WindowMetrics},
    vsync::{VSyncCallback, VSyncProvider, VSyncTick},
};
use std::{
    cell::Cell,
    io,
    rc::Rc,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

extern "C" {
    fn rc_arm_link(view: View);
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
            // The UIKit content view has already been inset to the safe area.
            content_safe_area: Some(Default::default()),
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

pub(super) struct Link {
    state: Arc<Mutex<LinkState>>,
    handle: Arc<Handle>,
    callback: Mutex<Option<Weak<dyn Fn(VSyncTick) + Send + Sync>>>,
}
impl Link {
    pub(super) fn new(handle: Arc<Handle>) -> Self {
        Self {
            handle,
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
        let previous = std::mem::replace(&mut *self.state.lock().unwrap(), LinkState::Requested);
        if previous != LinkState::Paused {
            return;
        }
        self.handle.post(|scene| {
            if let Some(scene) = scene {
                unsafe { rc_arm_link(scene.window.0) }
            }
        });
    }
}

#[no_mangle]
extern "C" fn rc_tick(
    scene: &Scene,
    model_time: f64,
    media_now: f64,
    period: f64,
    input: bool,
) -> bool {
    let Ok(interval) = Duration::try_from_secs_f64(period) else {
        return true;
    };
    if interval.is_zero() {
        return true;
    }
    {
        let mut state = scene.link.state.lock().unwrap();
        // Keep the real source phase even when the first touch arrives while
        // idle. FrameDemand can issue this cycle once the input requests it.
        if *state != LinkState::Requested && !input {
            *state = LinkState::Paused;
            return false;
        }
        *state = LinkState::Running;
    }
    let callback = scene
        .link
        .callback
        .lock()
        .unwrap()
        .as_ref()
        .and_then(Weak::upgrade);
    if let Some(callback) = callback {
        let timestamp = scene.clock.at(model_time, media_now);
        callback(VSyncTick {
            timestamp,
            interval,
            display_time: timestamp.checked_add(interval),
            timer_fallback: false,
        });
    }
    true
}
