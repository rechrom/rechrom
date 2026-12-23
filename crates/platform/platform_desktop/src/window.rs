//! Desktop event source. Drain each event on the UI sequence, before the
//! native loop proceeds to the next input or lifecycle transition.
use crate::{
    input::{InputState, Packet},
    native_drag, native_keyboard_modifiers,
};
use platform::host::{drag, output::OutputSize, window::*};
use std::{
    io,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::WindowEvent as NativeEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

/// The application owns its state. Only messages crossing into this loop
/// from other threads need to be Send.
pub struct WindowLoop<T: Send + 'static> {
    events: EventLoop<T>,
    create_timer: platform::TimerProvider,
}

impl<T: Send + 'static> WindowLoop<T> {
    pub fn new(create_timer: platform::TimerProvider) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self { events: EventLoop::with_user_event().build()?, create_timer })
    }
}

impl<T: Send + 'static> WindowEventLoop<T> for WindowLoop<T> {
    fn notifier(&self) -> Arc<dyn Fn(T) + Send + Sync> {
        let proxy = self.events.create_proxy();
        Arc::new(move |message| {
            let _ = proxy.send_event(message);
        })
    }

    fn run(
        self,
        options: WindowOptions,
        mut consume: impl FnMut(&dyn PlatformWindow, WindowEvent<T>),
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.events.run_app(&mut Desktop {
            create_timer: self.create_timer,
            options,
            consume: &mut consume,
            controls: Rc::default(),
            window: None,
            bound: false,
            input: InputState::default(),
            caption_press: false,
        })?;
        Ok(())
    }
}

struct Desktop<'a, T> {
    create_timer: platform::TimerProvider,
    options: WindowOptions,
    consume: &'a mut dyn FnMut(&dyn PlatformWindow, WindowEvent<T>),
    controls: Rc<WindowControls>,
    window: Option<Arc<Window>>,
    bound: bool,
    input: InputState,
    caption_press: bool,
}

struct ActiveWindow<'a> {
    events: &'a ActiveEventLoop,
    window: Option<&'a Window>,
    pointer_inside: bool,
}
impl PlatformWindow for ActiveWindow<'_> {
    fn exit(&self) {
        self.events.exit();
    }
    fn set_title(&self, title: &str) {
        if let Some(window) = self.window {
            window.set_title(title);
        }
    }
    fn set_cursor(&self, cursor: &interaction::output::Cursor) {
        // Reject late Page replies after a cursor exit or focus loss.
        if self.pointer_inside {
            if let Some(window) = self.window {
                if let Err(error) = crate::input::set_cursor(self.events, window, cursor) {
                    eprintln!("window-cursor-error {error}");
                }
            }
        }
    }
    fn set_ime_cursor_area(&self, rect: CaretRect) {
        if let Some(window) = self.window {
            window.set_ime_cursor_area(
                LogicalPosition::new(rect.x, rect.y),
                LogicalSize::new(rect.width, rect.height),
            );
        }
    }
    fn set_ime_text_state(&self, state: Option<interaction::queries::TextInputState>) {
        #[cfg(target_os = "macos")]
        if let Some(window) = self.window {
            use winit::platform::macos::{ImeTextState, WindowExtMacOS};
            window.set_ime_text_state(state.map(|state| ImeTextState {
                text: String::from_utf16_lossy(&state.text),
                selection: state.selection,
                composition: state.composition,
            }));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = state;
    }
    fn start_drag(&self, start: drag::Start) {
        native_drag::start(self.window, start);
    }
}

fn metrics(window: &Window) -> WindowMetrics {
    let size = window.inner_size();
    let scale = window.scale_factor();
    #[cfg(target_os = "macos")]
    let display = {
        use winit::platform::macos::MonitorHandleExtMacOS;
        window.current_monitor().map(|monitor| monitor.native_id())
    };
    #[cfg(not(target_os = "macos"))]
    let display = None;
    WindowMetrics {
        pixels: OutputSize {
            width: size.width,
            height: size.height,
            scale,
        },
        origin_dip: window.inner_position().ok().map(|p| {
            (
                (f64::from(p.x) / scale).round() as i32,
                (f64::from(p.y) / scale).round() as i32,
            )
        }),
        display,
    }
}

impl<T> Desktop<'_, T> {
    fn send(&mut self, events: &ActiveEventLoop, event: WindowEvent<T>) {
        (self.consume)(
            &ActiveWindow {
                events,
                window: self.window.as_deref(),
                pointer_inside: self.input.pointer_inside(),
            },
            event,
        );
    }

    fn bind(&mut self, events: &ActiveEventLoop) -> io::Result<WindowBinding> {
        if self.window.is_none() {
            let (width, height) = self.options.size;
            let (min_width, min_height) = self.options.minimum_size;
            let attributes = Window::default_attributes()
                .with_title(&self.options.title)
                .with_inner_size(LogicalSize::new(width, height))
                .with_min_inner_size(LogicalSize::new(min_width, min_height));
            #[cfg(target_os = "macos")]
            let attributes = {
                use winit::platform::macos::WindowAttributesExtMacOS;
                attributes
                    .with_fullsize_content_view(true)
                    .with_titlebar_transparent(true)
                    .with_title_hidden(true)
            };
            #[cfg(target_os = "windows")]
            let attributes = {
                use winit::platform::windows::WindowAttributesExtWindows;
                attributes.with_drag_and_drop(false)
            };
            let window = events.create_window(attributes).map_err(io::Error::other)?;
            window.set_ime_allowed(true);
            #[cfg(target_os = "windows")]
            native_drag::register_drop_target(&window)?;
            self.window = Some(Arc::new(window));
        }
        native_keyboard_modifiers::update(None);
        let window = self.window.as_ref().unwrap().clone();
        let metrics = metrics(&window);
        let display_id = metrics.display;
        let interval = window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .filter(|rate| *rate != 0)
            .map(|rate| Duration::from_secs_f64(1000.0 / f64::from(rate)))
            .unwrap_or(Duration::from_secs_f64(1.0 / 60.0));
        let create_timer = self.create_timer.clone();
        Ok(WindowBinding {
            metrics,
            controls: self.controls.clone(),
            services: crate::window_services(Some(window.clone())),
            output: Box::new(crate::window_surface::WindowSurface::new(
                window.clone(),
                window,
            )?),
            connect_vsync: Box::new(move |notify| {
                platform_system::vsync::display(display_id, interval, &create_timer, notify)
            }),
        })
    }

    fn target_drag(
        &mut self,
        events: &ActiveEventLoop,
        event: &winit::event::NativeDragDropEvent,
        scale: f64,
    ) {
        match native_drag::from_native(event, scale) {
            Ok(target) => self.send(events, WindowEvent::Drag(target)),
            Err(error) => {
                event
                    .operation
                    .store(0, std::sync::atomic::Ordering::Release);
                eprintln!("rechrom-native-drop-error {error}");
            }
        }
    }

    // OLE packets queued on this UI thread precede the following native event.
    #[cfg(target_os = "windows")]
    fn route_native_drops(&mut self, events: &ActiveEventLoop) {
        let Some(window) = &self.window else { return };
        let scale = window.scale_factor();
        for event in native_drag::take_drop_events() {
            self.target_drag(events, &event, scale);
        }
    }
}

impl<T: 'static> ApplicationHandler<T> for Desktop<'_, T> {
    fn open_urls(&mut self, events: &ActiveEventLoop, urls: Vec<String>) {
        self.send(events, WindowEvent::OpenUrls(urls));
    }
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.bound {
            if let Some(window) = &self.window {
                self.send(events, WindowEvent::Resized(metrics(window)));
            }
            return;
        }
        match self.bind(events) {
            Ok(binding) => {
                self.bound = true;
                self.send(events, WindowEvent::Resumed(binding));
            }
            Err(error) => self.send(events, WindowEvent::Error(error)),
        }
    }
    fn suspended(&mut self, events: &ActiveEventLoop) {
        native_drag::shutdown();
        self.bound = false;
        self.controls = Rc::default();
        self.caption_press = false;
        self.input = InputState::default();
        self.send(events, WindowEvent::Suspended);
    }
    fn user_event(&mut self, events: &ActiveEventLoop, message: T) {
        #[cfg(target_os = "windows")]
        self.route_native_drops(events);
        self.send(events, WindowEvent::Message(message));
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: NativeEvent) {
        #[cfg(target_os = "windows")]
        self.route_native_drops(events);
        let Some(window) = self.window.as_ref().filter(|w| w.id() == id) else {
            return;
        };
        native_keyboard_modifiers::update(Some(&event));
        // BridgedContentView::hitTest (bridged_content_view.mm:287-329).
        // A native drag can consume the release. Keep the pair together.
        if let NativeEvent::MouseInput {
            state,
            button: winit::event::MouseButton::Left,
            ..
        } = &event
        {
            if state.is_pressed() {
                self.caption_press = self.input.pointer_inside()
                    && self.controls.is_caption(self.input.cursor_position())
                    && window.drag_window().is_ok();
                if self.caption_press {
                    return;
                }
            } else if std::mem::take(&mut self.caption_press) {
                return;
            }
        }
        match &event {
            NativeEvent::NativeDragDrop(drop) => {
                self.target_drag(events, drop, window.scale_factor())
            }
            NativeEvent::CloseRequested => self.send(events, WindowEvent::CloseRequested),
            NativeEvent::Resized(_) | NativeEvent::ScaleFactorChanged { .. } => {
                self.send(events, WindowEvent::Resized(metrics(window)))
            }
            NativeEvent::Moved(_) => self.send(events, WindowEvent::Moved(metrics(window))),
            NativeEvent::RedrawRequested => self.send(events, WindowEvent::Redraw),
            _ => {
                if matches!(
                    event,
                    NativeEvent::CursorLeft { .. } | NativeEvent::Focused(false)
                ) {
                    if let Err(error) = crate::input::set_cursor(
                        events,
                        window,
                        &interaction::output::Cursor::default(),
                    ) {
                        eprintln!("window-cursor-error {error}");
                    }
                }
                let packets = self.input.event(&event, window.scale_factor());
                for packet in packets {
                    match packet {
                        Packet::Keyboard(key) => self.send(events, WindowEvent::Keyboard(key)),
                        Packet::Input(input) => self.send(events, WindowEvent::Input(input)),
                        Packet::Wheel(sample) => {
                            self.send(events, WindowEvent::Wheel(sample));
                            browser_tracing::instant("input", "WheelHandled", &[]);
                        }
                    }
                }
                if let NativeEvent::Focused(active) = event {
                    self.send(events, WindowEvent::Focused(active));
                }
            }
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        #[cfg(target_os = "windows")]
        self.route_native_drops(events);
        native_keyboard_modifiers::update(None);
        let drag_deadline = native_drag::poll();
        let deadline = self.controls.deadline();
        if deadline.is_some_and(|at| Instant::now() >= at) {
            self.controls.set_deadline(None);
            self.send(events, WindowEvent::Deadline);
            return;
        }
        let deadline = deadline.into_iter().chain(drag_deadline).min();
        events.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn exiting(&mut self, events: &ActiveEventLoop) {
        native_drag::shutdown();
        self.send(events, WindowEvent::Exiting);
    }
}
