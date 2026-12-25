//! Display geometry, demand-driven CADisplayLink callbacks and the software surface.
//! Browser frame demand and Viz presentation scheduling stay above this layer.
mod frame_queue;

use self::frame_queue::{Frame, FrameQueue};
use super::{Event, Handle, Scene, View};
use platform::{
    display::{ColorGamut, DisplayProvider, ScreenInfo, ScreenRect},
    host::{output::*, window::WindowMetrics},
    vsync::{VSyncCallback, VSyncProvider, VSyncTick},
};
use std::{
    any::Any,
    cell::Cell,
    ffi::c_void,
    io,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant},
};

extern "C" {
    fn rc_arm_link(view: View);
    // Consumes the allocation on every path, even if the scene has resized.
    fn rc_present(
        view: View,
        owner: *mut c_void,
        pixels: *const u32,
        width: u32,
        height: u32,
    ) -> bool;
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
extern "C" fn rc_tick(scene: &Scene, age: f64, period: f64) -> bool {
    let Ok(interval) = Duration::try_from_secs_f64(period) else {
        return true;
    };
    if interval.is_zero() {
        return true;
    }
    {
        let mut state = scene.link.state.lock().unwrap();
        if *state != LinkState::Requested {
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
        let timestamp = super::input::timestamp(age);
        callback(VSyncTick {
            timestamp,
            interval,
            display_time: timestamp.checked_add(interval),
            timer_fallback: false,
        });
    }
    true
}

impl HostPixelStorage for Frame {
    fn pixels(&self) -> &[u32] {
        &self.pixels
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
impl OutputBuffer for Frame {
    fn row_stride(&self) -> usize {
        self.width as usize
    }
    fn format(&self) -> PixelFormat {
        PixelFormat::Bgra8888
    }
    fn retained(&self) -> bool {
        // A recycled buffer may be several frames old. Require full damage.
        false
    }
}

#[no_mangle]
unsafe extern "C" fn rc_release_frame(owner: *mut c_void) {
    // Matches the one Arc handed to the provider in present_prepared.
    drop(Arc::from_raw(owner.cast::<Frame>()));
}

pub(super) struct Surface {
    frames: FrameQueue,
    handle: Arc<Handle>,
    generation: Arc<AtomicU64>,
}
impl Surface {
    pub(super) fn new(handle: Arc<Handle>) -> Self {
        Self {
            handle,
            generation: Arc::default(),
            frames: FrameQueue::default(),
        }
    }
}
impl OutputDevice for Surface {
    fn invalidate_pending_presentations(&mut self) {
        self.generation.fetch_add(1, Ordering::Release);
        self.frames.discard();
    }
    fn prepare_render_target(
        &mut self,
        size: OutputSize,
        _: u64,
        _: &[Rect],
    ) -> io::Result<Box<dyn OutputBuffer>> {
        Ok(self.frames.acquire(size.width, size.height)?)
    }
    fn present_prepared(
        &mut self,
        buffer: Box<dyn OutputBuffer>,
        _: u64,
        swap: SwapAck,
        feedback: Presentation,
    ) -> io::Result<()> {
        let frame = buffer
            .into_any()
            .downcast::<Frame>()
            .map_err(|_| io::Error::other("foreign iOS buffer"))?;
        let frame = self.frames.submit(frame);
        let generation = self.generation.clone();
        let submitted = generation.load(Ordering::Acquire);
        let start = Instant::now();
        self.handle.post(move |scene| {
            let accepted = scene.is_some_and(|scene| {
                if submitted != generation.load(Ordering::Acquire) {
                    return false;
                }
                let (width, height, pixels) = (frame.width, frame.height, frame.pixels.as_ptr());
                unsafe {
                    rc_present(
                        scene.window.0,
                        Arc::into_raw(frame).cast_mut().cast(),
                        pixels,
                        width,
                        height,
                    )
                }
            });
            swap(start, Instant::now());
            // CALayer contents has no presentation timestamp. CADisplayLink
            // predicts a future refresh and cannot acknowledge this frame.
            feedback(PresentationOutcome::Unavailable(if accepted {
                PresentationUnavailableReason::BackendHasNoTimestamp
            } else {
                PresentationUnavailableReason::DiscardedBeforePresentation
            }));
        });
        Ok(())
    }
}
