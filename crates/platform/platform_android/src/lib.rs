//! The Android main Looper owns each Scene. Render and document workers only
//! use a retained Java handle for thread-safe service calls and posted wakes.
#![cfg(target_os = "android")]

mod display;
mod input;
mod services;

use display::{Display, Link, Surface};
use platform::host::{
    drag,
    window::{
        input_events::InputEvent, CaretRect, Cursor, KeyboardInput, PlatformWindow, TextInputState,
        WindowBinding, WindowControls, WindowEvent, WindowMetrics,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::{c_char, c_void, CStr, CString},
    io,
    path::PathBuf,
    rc::Rc,
    sync::{mpsc, Arc},
    time::Instant,
};

extern "C" {
    fn rc_release(handle: *mut c_void);
    fn rc_wake(handle: *mut c_void);
    fn rc_finish(handle: *mut c_void);
    fn rc_set_title(handle: *mut c_void, text: *const u16, len: usize);
    fn rc_caret(handle: *mut c_void, x: f64, y: f64, w: f64, h: f64);
    fn rc_editable(
        handle: *mut c_void,
        text: *const u16,
        len: usize,
        start: usize,
        end: usize,
        marked_start: i32,
        marked_end: i32,
    );
    fn rc_deadline(handle: *mut c_void, millis: i64);
    fn rc_error(message: *const c_char);
}

pub fn report_error(error: &io::Error) {
    if let Ok(message) = CString::new(error.to_string()) {
        unsafe { rc_error(message.as_ptr()) }
    }
}

// The handle contains an immutable JavaVM and a GlobalRef. JNI obtains a
// thread-local JNIEnv for each call. UI mutations run on the main Looper.
struct Handle(*mut c_void);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { rc_release(self.0) }
    }
}

struct Window {
    handle: Arc<Handle>,
}
impl PlatformWindow for Window {
    fn exit(&self) {
        unsafe { rc_finish(self.handle.0) }
    }
    fn set_title(&self, title: &str) {
        let text: Vec<_> = title.encode_utf16().collect();
        unsafe { rc_set_title(self.handle.0, text.as_ptr(), text.len()) }
    }
    fn set_cursor(&self, _: &Cursor) {}
    fn set_ime_cursor_area(&self, r: CaretRect) {
        unsafe { rc_caret(self.handle.0, r.x, r.y, r.width, r.height) }
    }
    fn set_ime_text_state(&self, state: Option<TextInputState>) {
        unsafe {
            match state {
                Some(s) => {
                    let (start, end) = s
                        .composition
                        .map_or((-1, -1), |r| (r.start as i32, r.end as i32));
                    rc_editable(
                        self.handle.0,
                        s.text.as_ptr(),
                        s.text.len(),
                        s.selection.start,
                        s.selection.end,
                        start,
                        end,
                    )
                }
                None => rc_editable(self.handle.0, std::ptr::null(), 0, 0, 0, -1, -1),
            }
        }
    }
    fn start_drag(&self, _: drag::Start) {}
}

#[repr(C)]
pub struct Configuration {
    profile: *const c_char,
    locale: *const c_char,
    zone: *const c_char,
    version: *const c_char,
    tablet: bool,
    touch_points: i32,
    geometry: display::Geometry,
}

pub struct Scene {
    window: Window,
    controls: Rc<WindowControls>,
    scheduled: Cell<Option<Instant>>,
    display: Display,
    link: Arc<Link>,
    surface: Surface,
    contacts: RefCell<input::Contacts>,
    devices: Arc<services::Devices>,
    deliver: RefCell<Box<dyn FnMut(&Window, Event)>>,
    deferred: RefCell<VecDeque<Event>>,
}

enum Event {
    Message,
    Resize(WindowMetrics),
    Resume(WindowMetrics),
    Suspend,
    Focus(bool),
    Input(InputEvent),
    Keyboard(KeyboardInput),
    Redraw,
    Open(String),
    Back,
    Deadline,
    Exit,
}

enum Notification<T> {
    Message(T),
    Redraw,
}

impl Scene {
    // Focus/IME operations can synchronously reenter the view. Finish the
    // current window event before consuming any such nested events.
    fn send(&self, event: Event) {
        let Ok(mut deliver) = self.deliver.try_borrow_mut() else {
            self.deferred.borrow_mut().push_back(event);
            return;
        };
        deliver(&self.window, event);
        loop {
            let Some(next) = self.deferred.borrow_mut().pop_front() else {
                break;
            };
            deliver(&self.window, next);
        }
        self.update_deadline();
    }
    fn update_deadline(&self) {
        let deadline = self.controls.deadline();
        if self.scheduled.replace(deadline) == deadline {
            return;
        }
        let ms = deadline.map_or(-1, |time| {
            let delay = time.saturating_duration_since(Instant::now());
            delay.as_millis().min(i64::MAX as u128 - 1) as i64
                + i64::from(delay.subsec_nanos() % 1_000_000 != 0)
        });
        unsafe { rc_deadline(self.window.handle.0, ms) }
    }
}

/// # Safety
/// The caller transfers one live JNI handle and supplies valid NUL-terminated
/// configuration strings for this call. All Scene entry points stay on the
/// UI sequence, until rc_android_destroy consumes the pointer exactly once.
pub unsafe fn attach<T: Send + 'static, F>(
    handle: *mut c_void,
    config: &Configuration,
    mut services: platform::PlatformServices,
    create: impl FnOnce(
        platform::PlatformServices,
        PathBuf,
        Arc<dyn Fn(T) + Send + Sync>,
    ) -> io::Result<F>,
) -> io::Result<*mut Scene>
where
    F: FnMut(&dyn PlatformWindow, WindowEvent<T>) + 'static,
{
    let handle = Arc::new(Handle(handle));
    let profile = PathBuf::from(
        CStr::from_ptr(config.profile)
            .to_str()
            .map_err(io::Error::other)?,
    );
    std::fs::create_dir_all(&profile)?;
    services::configure(&mut services, config);
    let (tx, rx) = mpsc::channel();
    let wake = handle.clone();
    let post = move |notification| {
        if tx.send(notification).is_ok() {
            rc_wake(wake.0)
        }
    };
    let notify = post.clone();
    let mut app = create(
        services,
        profile,
        Arc::new(move |value| notify(Notification::Message(value))),
    )?;
    let display = Display(Rc::new(Cell::new(config.geometry.screen())));
    let link = Arc::new(Link::new(handle.clone()));
    let source = link.clone();
    let controls = Rc::new(WindowControls::default());
    let devices = Arc::new(services::Devices::default());
    let surface = Surface::new(move || post(Notification::Redraw));
    let binding = WindowBinding {
        metrics: config.geometry.metrics(),
        display: Box::new(display.clone()),
        controls: controls.clone(),
        services: services::window_services(config, handle.clone(), devices.clone()),
        output: Box::new(surface.clone()),
        connect_vsync: Box::new(move |_, callback| source.connect(callback)),
    };
    let window = Window { handle };
    app(&window, WindowEvent::Attached(binding));
    let deliver = move |window: &Window, event| {
        let event = match event {
            Event::Message => match rx.try_recv() {
                Ok(Notification::Message(value)) => WindowEvent::Message(value),
                Ok(Notification::Redraw) => WindowEvent::Redraw,
                Err(_) => return,
            },
            Event::Resize(metrics) => WindowEvent::Resized(metrics),
            Event::Resume(metrics) => WindowEvent::Resumed(metrics),
            Event::Suspend => WindowEvent::Suspended,
            Event::Focus(active) => WindowEvent::Focused(active),
            Event::Input(input) => WindowEvent::Input(input),
            Event::Keyboard(key) => WindowEvent::Keyboard(key),
            Event::Redraw => WindowEvent::Redraw,
            Event::Open(url) => WindowEvent::OpenUrls(vec![url]),
            Event::Back => WindowEvent::BackRequested,
            Event::Deadline => WindowEvent::Deadline,
            Event::Exit => WindowEvent::Exiting,
        };
        app(window, event);
    };
    let scene = Box::new(Scene {
        window,
        controls,
        scheduled: Cell::new(None),
        display,
        link,
        surface,
        devices,
        contacts: RefCell::default(),
        deliver: RefCell::new(Box::new(deliver)),
        deferred: RefCell::default(),
    });
    scene.update_deadline();
    Ok(Box::into_raw(scene))
}

#[no_mangle]
unsafe extern "C" fn rc_android_destroy(scene: *mut Scene) {
    let scene = Box::from_raw(scene);
    scene.surface.replace(std::ptr::null_mut());
    scene.send(Event::Exit);
}
#[no_mangle]
extern "C" fn rc_android_pump(scene: &Scene) {
    scene.send(Event::Message);
}
#[no_mangle]
extern "C" fn rc_android_deadline(scene: &Scene) {
    scene.send(Event::Deadline);
}
#[no_mangle]
extern "C" fn rc_android_focus(scene: &Scene, focus: bool) {
    scene.send(Event::Focus(focus));
}
#[no_mangle]
extern "C" fn rc_android_redraw(scene: &Scene) {
    scene.send(Event::Redraw);
}
#[no_mangle]
unsafe extern "C" fn rc_android_open(scene: &Scene, url: *const u16, len: usize) {
    let url = String::from_utf16_lossy(std::slice::from_raw_parts(url, len));
    scene.send(Event::Open(url));
}
#[no_mangle]
extern "C" fn rc_android_back(scene: &Scene) {
    scene.send(Event::Back);
}
