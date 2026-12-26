//! Choreographer provides one frame time per outstanding request. The browser
//! schedules BeginFrames. Surface destruction fences all NDK buffer access.
use super::{Event, Handle, Scene};
use platform::{
    display::{DisplayProvider, ScreenInfo, ScreenRect},
    host::{output::*, window::WindowMetrics},
    vsync::{VSyncCallback, VSyncProvider, VSyncTick},
};
use std::{
    any::Any,
    cell::Cell,
    ffi::c_void,
    io,
    rc::Rc,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

extern "C" {
    fn rc_request_vsync(handle: *mut c_void);
    fn rc_present(window: *mut c_void, pixels: *const u32, width: u32, height: u32) -> i32;
    fn ANativeWindow_release(window: *mut c_void);
}

#[repr(C)]
pub(super) struct Geometry {
    width: u32,
    height: u32,
    scale: f64,
    x: i32,
    y: i32,
    screen_width: i32,
    screen_height: i32,
    refresh_millihertz: u32,
    angle: u16,
}
impl Geometry {
    pub(super) fn screen(&self) -> ScreenInfo {
        let mut info = ScreenInfo::new(
            ScreenRect::new(0, 0, self.screen_width, self.screen_height),
            self.scale,
        );
        info.orientation_angle = self.angle;
        info.refresh_rate_millihertz = Some(self.refresh_millihertz).filter(|hz| *hz > 0);
        info
    }
    pub(super) fn metrics(&self) -> WindowMetrics {
        WindowMetrics {
            pixels: OutputSize {
                width: self.width,
                height: self.height,
                scale: self.scale,
            },
            origin_dip: Some((self.x, self.y)),
            // Android has already inset the SurfaceView for system bars and IME.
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
unsafe extern "C" fn rc_android_surface(
    scene: &Scene,
    window: *mut c_void,
    geometry: &Geometry,
    resume: bool,
) {
    scene.surface.replace(window);
    scene.display.0.set(geometry.screen());
    let metrics = geometry.metrics();
    if resume {
        scene.send(Event::Resume(metrics));
    } else {
        scene.send(Event::Resize(metrics));
    }
    scene.send(Event::Redraw);
}
#[no_mangle]
unsafe extern "C" fn rc_android_suspend(scene: &Scene) {
    scene.surface.replace(std::ptr::null_mut());
    super::input::cancel(scene);
    scene.clock.reset();
    scene.send(Event::Suspend);
}

pub(super) struct Link {
    handle: Arc<Handle>,
    callback: Mutex<Option<Weak<dyn Fn(VSyncTick) + Send + Sync>>>,
}
impl Link {
    pub(super) fn new(handle: Arc<Handle>) -> Self {
        Self {
            handle,
            callback: Mutex::default(),
        }
    }
    pub(super) fn connect(&self, callback: VSyncCallback) -> io::Result<Box<dyn VSyncProvider>> {
        *self.callback.lock().unwrap() = Some(Arc::downgrade(&callback));
        Ok(Box::new(Subscription {
            handle: self.handle.clone(),
            _callback: callback,
        }))
    }
}
struct Subscription {
    handle: Arc<Handle>,
    _callback: VSyncCallback,
}
impl VSyncProvider for Subscription {
    fn request_vsync(&self) {
        unsafe { rc_request_vsync(self.handle.0) }
    }
}
#[no_mangle]
extern "C" fn rc_android_tick(
    scene: &Scene,
    time_ns: u64,
    now_ns: u64,
    interval_ns: u64,
    until_display_ns: u64,
) {
    let callback = scene
        .link
        .callback
        .lock()
        .unwrap()
        .as_ref()
        .and_then(Weak::upgrade);
    if let Some(callback) = callback {
        if interval_ns == 0 {
            return;
        }
        let timestamp = scene.clock.at(time_ns as f64 / 1e9, now_ns as f64 / 1e9);
        let interval = Duration::from_nanos(interval_ns);
        callback(VSyncTick {
            timestamp,
            interval,
            display_time: timestamp.checked_add(Duration::from_nanos(until_display_ns)),
            animation_tick: true,
            timer_fallback: false,
        });
    }
}

// ANativeWindow_fromSurface transfers one reference. Access to the window
// and unlockAndPost is serialized with surfaceDestroyed on the UI thread.
struct NativeWindow(*mut c_void);
unsafe impl Send for NativeWindow {}
impl Drop for NativeWindow {
    fn drop(&mut self) {
        unsafe { ANativeWindow_release(self.0) }
    }
}
#[derive(Default)]
struct Target {
    window: Option<NativeWindow>,
    last_posted: Option<Box<Frame>>,
    generation: u64,
}
#[derive(Clone)]
pub(super) struct Surface {
    target: Arc<Mutex<Target>>,
    request_redraw: Arc<dyn Fn() + Send + Sync>,
}
impl Surface {
    pub(super) fn new(request_redraw: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            target: Arc::default(),
            request_redraw: Arc::new(request_redraw),
        }
    }
    pub(super) unsafe fn replace(&self, window: *mut c_void) {
        let mut target = self.target.lock().unwrap();
        target.generation = target.generation.wrapping_add(1);
        target.last_posted = None;
        target.window = (!window.is_null()).then(|| NativeWindow(window));
    }
}

// A staging buffer keeps the native window unlocked during raster and
// permits a stale frame to be discarded without posting it to a new surface.
struct Frame {
    pixels: Vec<u32>,
    sequence: u64,
    retained: bool,
    width: u32,
    height: u32,
    generation: u64,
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
        PixelFormat::Rgba8888
    }
    fn retained(&self) -> bool {
        self.retained
    }
}
impl OutputDevice for Surface {
    fn invalidate_pending_presentations(&mut self) {
        let mut target = self.target.lock().unwrap();
        target.generation = target.generation.wrapping_add(1);
        target.last_posted = None;
    }
    fn prepare_render_target(
        &mut self,
        size: OutputSize,
        sequence: u64,
        _: &[Rect],
    ) -> io::Result<Box<dyn OutputBuffer>> {
        // The staging allocation belongs to us, so it can preserve pixels
        // outside Viz damage even though Android rotates its native buffers.
        // A skipped swap, resize or surface replacement requires a full draw.
        let (generation, previous) = {
            let mut target = self.target.lock().unwrap();
            (target.generation, target.last_posted.take())
        };
        if let Some(mut frame) = previous {
            if frame.width == size.width && frame.height == size.height {
                frame.retained = frame.sequence.checked_add(1) == Some(sequence);
                frame.sequence = sequence;
                return Ok(frame);
            }
        }
        let len = size.width as usize * size.height as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).map_err(io::Error::other)?;
        pixels.resize(len, 0);
        Ok(Box::new(Frame {
            pixels,
            sequence,
            retained: false,
            width: size.width,
            height: size.height,
            generation,
        }))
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
            .map_err(|_| io::Error::other("foreign Android buffer"))?;
        let start = Instant::now();
        let status = {
            let mut target = self.target.lock().unwrap();
            let status = target
                .window
                .as_ref()
                .filter(|_| target.generation == frame.generation)
                .map(|window| unsafe {
                    rc_present(window.0, frame.pixels.as_ptr(), frame.width, frame.height)
                });
            if status == Some(0) {
                target.last_posted = Some(frame);
            }
            status
        };
        swap(start, Instant::now());
        feedback(PresentationOutcome::Unavailable(if status == Some(0) {
            PresentationUnavailableReason::BackendHasNoTimestamp
        } else {
            PresentationUnavailableReason::DiscardedBeforePresentation
        }));
        // Surface::lock propagates dequeueBuffer's negative status. Only
        // transient backpressure needs another scheduled draw. Replaced or
        // disconnected windows must wait for SurfaceHolder callbacks.
        if let Some(code) = status.filter(|&code| code < 0) {
            if matches!(
                io::Error::from_raw_os_error(code.saturating_neg()).kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
            ) {
                (self.request_redraw)();
            }
        }
        Ok(())
    }
}
