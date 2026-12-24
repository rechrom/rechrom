//! UIKit owns the main queue. Renderer, input and browser threads exchange
//! values with it through the platform contracts. No native view crosses them.
#![cfg(target_os = "ios")]

mod display;
mod input;
mod services;

use display::{Display, Link, Surface};
use platform::host::{
    drag,
    window::{
        input_events::InputEvent, CaretRect, Cursor, KeyboardInput, PlatformWindow, TextInputState,
        WindowBinding, WindowEvent, WindowMetrics,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::{c_char, c_void, CStr},
    io,
    path::PathBuf,
    rc::Rc,
    sync::{mpsc, Arc},
};

type View = *mut c_void;
type Task = Box<dyn FnOnce(Option<&Scene>) + Send>;

extern "C" {
    fn rc_handle_create(view: View) -> *const c_void;
    fn rc_handle_release(handle: *const c_void);
    fn rc_post(handle: *const c_void, task: *mut c_void);
    fn rc_close(view: View);
    fn rc_title(view: View, bytes: *const u8, length: usize);
    fn rc_caret(view: View, x: f64, y: f64, w: f64, h: f64);
    fn rc_editable(
        view: View,
        text: *const u16,
        len: usize,
        start: usize,
        end: usize,
        marked: bool,
    );
}

// A retained, immutable ARC token with a weak view. rc_post resolves the
// weak reference only on the main queue. A disconnected scene runs pending
// completion tasks with None, including outstanding display swaps.
struct Handle(*const c_void);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { rc_handle_release(self.0) }
    }
}
impl Handle {
    fn post(&self, task: impl FnOnce(Option<&Scene>) + Send + 'static) {
        let task: Box<Task> = Box::new(Box::new(task));
        unsafe { rc_post(self.0, Box::into_raw(task).cast()) }
    }
}

#[no_mangle]
unsafe extern "C" fn rc_run_task(scene: *const Scene, task: *mut c_void) {
    let task = Box::from_raw(task.cast::<Task>());
    task(scene.as_ref());
}

/// One scene owns one window and one application. UIKit borrows the opaque
/// pointer on the main queue until rc_disconnect consumes its sole owner.
pub struct Scene {
    window: Window,
    display: Display,
    link: Arc<Link>,
    contacts: RefCell<input::Contacts>,
    consume: RefCell<Box<dyn FnMut(&Window, Event)>>,
    pending: RefCell<VecDeque<Event>>,
}
struct Window(View);

enum Event {
    Message,
    Resize(WindowMetrics),
    Resume(WindowMetrics),
    Suspend,
    Focus(bool),
    Input(InputEvent),
    Keyboard(KeyboardInput),
    Open(String),
    Exit,
}

impl Scene {
    fn send(&self, event: Event) {
        // Changing the first responder can synchronously lay out the view.
        // Finish the current event before delivering such nested callbacks.
        let Ok(mut consume) = self.consume.try_borrow_mut() else {
            self.pending.borrow_mut().push_back(event);
            return;
        };
        consume(&self.window, event);
        loop {
            let Some(event) = self.pending.borrow_mut().pop_front() else {
                break;
            };
            consume(&self.window, event);
        }
    }
}

#[repr(C)]
pub struct Configuration {
    pub profile: *const c_char,
    pub locale: *const c_char,
    pub zone: *const c_char,
    pub system_version: *const c_char,
    pub tablet: bool,
    pub geometry: display::Geometry,
}

/// # Safety
/// Called on UIKit's main queue with a live RCView, NUL-terminated strings
/// and geometry valid for this call. The view must disconnect before dealloc.
pub unsafe fn attach<T: Send + 'static, F>(
    view: View,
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
    let profile = PathBuf::from(
        CStr::from_ptr(config.profile)
            .to_str()
            .map_err(io::Error::other)?,
    );
    std::fs::create_dir_all(&profile)?;
    services::configure(&mut services, config);
    let handle = Arc::new(Handle(rc_handle_create(view)));
    let (sender, receiver) = mpsc::channel();
    let wake = handle.clone();
    let mut app = create(
        services,
        profile,
        Arc::new(move |event| {
            if sender.send(event).is_ok() {
                wake.post(|scene| {
                    if let Some(scene) = scene {
                        scene.send(Event::Message);
                    }
                });
            }
        }),
    )?;
    let display = Display(Rc::new(Cell::new(config.geometry.screen())));
    let link = Arc::new(Link::new(handle.clone()));
    let source = link.clone();
    let binding = WindowBinding {
        metrics: config.geometry.metrics(),
        display: Box::new(display.clone()),
        controls: Rc::default(),
        services: services::window_services(config),
        output: Box::new(Surface::new(handle)),
        connect_vsync: Box::new(move |_, callback| source.connect(callback)),
    };
    let window = Window(view);
    app(&window, WindowEvent::Attached(binding));
    let consume = move |window: &Window, event| {
        let event = match event {
            Event::Message => {
                let Ok(value) = receiver.try_recv() else {
                    return;
                };
                WindowEvent::Message(value)
            }
            Event::Resize(metrics) => WindowEvent::Resized(metrics),
            Event::Resume(metrics) => WindowEvent::Resumed(metrics),
            Event::Suspend => WindowEvent::Suspended,
            Event::Focus(active) => WindowEvent::Focused(active),
            Event::Input(input) => WindowEvent::Input(input),
            Event::Keyboard(key) => WindowEvent::Keyboard(key),
            Event::Open(url) => WindowEvent::OpenUrls(vec![url]),
            Event::Exit => WindowEvent::Exiting,
        };
        app(window, event);
    };
    Ok(Box::into_raw(Box::new(Scene {
        window,
        display,
        link,
        contacts: RefCell::default(),
        consume: RefCell::new(Box::new(consume)),
        pending: RefCell::default(),
    })))
}

#[no_mangle]
unsafe extern "C" fn rc_disconnect(scene: *mut Scene) {
    let scene = Box::from_raw(scene);
    scene.send(Event::Exit);
}
#[no_mangle]
extern "C" fn rc_suspend(scene: &Scene) {
    input::cancel(scene);
    scene.send(Event::Suspend);
}
#[no_mangle]
extern "C" fn rc_focus(scene: &Scene, focused: bool) {
    scene.send(Event::Focus(focused));
}
#[no_mangle]
unsafe extern "C" fn rc_open(scene: &Scene, url: *const c_char) {
    scene.send(Event::Open(
        CStr::from_ptr(url).to_string_lossy().into_owned(),
    ));
}
impl PlatformWindow for Window {
    fn exit(&self) {
        unsafe { rc_close(self.0) }
    }
    fn set_title(&self, title: &str) {
        unsafe { rc_title(self.0, title.as_ptr(), title.len()) }
    }
    fn set_cursor(&self, _: &Cursor) {}
    fn set_ime_cursor_area(&self, r: CaretRect) {
        unsafe { rc_caret(self.0, r.x, r.y, r.width, r.height) }
    }
    fn set_ime_text_state(&self, state: Option<TextInputState>) {
        unsafe {
            match state {
                Some(s) => rc_editable(
                    self.0,
                    s.text.as_ptr(),
                    s.text.len(),
                    s.selection.start,
                    s.selection.end,
                    s.composition.is_some(),
                ),
                None => rc_editable(self.0, std::ptr::null(), 0, 0, 0, false),
            }
        }
    }
    fn start_drag(&self, _: drag::Start) {} // No external drag source is advertised.
}
