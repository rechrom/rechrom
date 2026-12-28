//! Choreographer provides one frame time per outstanding request. The browser
//! schedules BeginFrames. Surface destruction fences all NDK buffer access.
use super::{Event, Handle, Scene};
use platform::{
    display::{DisplayProvider, ScreenInfo, ScreenRect},
    host::{output::*, window::WindowMetrics},
    vsync::{VSyncCallback, VSyncProvider, VSyncTick},
};
use std::{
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
    last_posted: Option<SoftwareBuffer>,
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

impl OutputDevice for Surface {
    type Target = dyn PixelBuffer;

    fn invalidate_pending_presentations(&mut self) {
        let mut target = self.target.lock().unwrap();
        target.generation = target.generation.wrapping_add(1);
        target.last_posted = None;
    }
    fn acquire_frame(&mut self, request: FrameRequest) -> io::Result<SoftwareFrame> {
        // Keep the native window unlocked during raster. A staging allocation
        // preserves pixels even when Android rotates its native buffers.
        let (generation, previous) = {
            let mut target = self.target.lock().unwrap();
            (target.generation, target.last_posted.take())
        };
        let (frame, repair) = SoftwareBuffer::acquire(previous, &request, PixelFormat::Rgba8888)?;
        let size = request.size;
        let surface = self.clone();
        Ok(
            request.bind_software(frame, repair, move |frame, _, swap, feedback| {
                let start = Instant::now();
                let status = {
                    let mut target = surface.target.lock().unwrap();
                    let status = target
                        .window
                        .as_ref()
                        .filter(|_| target.generation == generation)
                        .map(|window| unsafe {
                            rc_present(window.0, frame.pixels().as_ptr(), size.width, size.height)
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
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) {
                        (surface.request_redraw)();
                    }
                }
                Ok(())
            }),
        )
    }
}
