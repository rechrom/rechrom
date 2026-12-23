use crate::window_surface::{DisplayTarget, WindowSurface};
use crate::{
    crash_report::{CrashReport, CrashReportSink, JsonCrashReportSink},
    engine::{self, Command, FatalError, Output, UserEvent, Viewport},
    input::InputState,
    options::Options,
};
use std::{
    io,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

pub fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    // Headless must branch before constructing any native event loop, window,
    // or display handle. Its event pump and render target are entirely in memory.
    if options.headless {
        return crate::headless::run(options);
    }
    let working_directory = std::env::current_dir()?;
    let current_location = options.address.clone();
    let crash_reports: Option<Box<dyn CrashReportSink>> = Some(Box::new(JsonCrashReportSink::new(
        working_directory.join("rechrom-crash-reports"),
    )));
    let devtools_url = crate::devtools_host::serve(options.devtools_port, &options.address)?;
    // winit owns the native application's main thread (required on macOS).
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mailbox: engine::FrameMailbox = Arc::new(Mutex::new(None));
    crate::devtools_host::attach_screenshots(mailbox.clone());
    let output = Output {
        mailbox: mailbox.clone(),
        notify: Arc::new(move |event| {
            let _ = proxy.send_event(event);
        }),
    };
    let mut app = App {
        devtools_url,
        options,
        working_directory,
        current_location,
        crash_reports,
        output,
        window: None,
        commands: None,
        input: InputState::default(),
        deadline: None,
        error: None,
        presented: 0,
        drag_regions: Vec::new(),
        drag_frame_sequence: 0,
        caption_press: false,
        drag_geometry_valid: std::cell::Cell::new(false),
        last_requested_display: std::cell::Cell::new(None),
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.error {
        return Err(io::Error::other(error).into());
    }
    Ok(())
}

pub(crate) fn presentation_config(capture_frames: bool) -> crate::presentation_runtime::Config {
    crate::presentation_runtime::Config {
        // Placement is a host policy. Compositor and Display keep the same
        // message boundary whichever executor and render target are chosen.
        display_executor: if std::env::var_os("RUST_AI_DISPLAY_WITH_COMPOSITOR").is_some() {
            crate::presentation_runtime::DisplayExecutor::CompositorThread
        } else {
            crate::presentation_runtime::DisplayExecutor::DedicatedThread
        },
        capture_frames,
    }
}

struct App {
    devtools_url: String,
    options: Options,
    working_directory: std::path::PathBuf,
    current_location: String,
    crash_reports: Option<Box<dyn CrashReportSink>>,
    output: Output,
    window: Option<Arc<Window>>,
    commands: Option<mpsc::Sender<Command>>,
    input: InputState,
    deadline: Option<Instant>,
    error: Option<String>,
    presented: u64,
    drag_regions: Vec<crate::chrome::DragRegion>,
    drag_frame_sequence: u64,
    caption_press: bool,
    drag_geometry_valid: std::cell::Cell<bool>,
    last_requested_display: std::cell::Cell<Option<u32>>,
}
impl App {
    fn open_devtools(&self) {
        if let Err(error) = crate::devtools_window::show(&self.devtools_url) {
            eprintln!("DevTools: {error}");
        }
    }
    fn fail(
        &mut self,
        event_loop: &ActiveEventLoop,
        source: &'static str,
        error: impl std::fmt::Display,
    ) {
        let message = error.to_string();
        eprintln!(
            "rechrom-fatal\t{}",
            serde_json::json!({
                "source": source,
                "message": &message,
                "url": &self.current_location,
            })
        );
        if let Some(sink) = &self.crash_reports {
            match sink.write(CrashReport {
                source,
                message: &message,
                url: &self.current_location,
                working_directory: &self.working_directory,
            }) {
                Ok(stored) => {
                    eprintln!("rechrom-crash-report\t{}", stored.latest_path.display());
                    eprintln!("rechrom-crash-archive\t{}", stored.archived_path.display());
                }
                Err(report_error) => {
                    eprintln!("rechrom-crash-report-error\t{report_error}");
                }
            }
        }
        self.error = Some(format!("{source}: {message}"));
        event_loop.exit();
    }
    fn viewport(&self) -> Viewport {
        let window = self.window.as_ref().unwrap();
        let size = window.inner_size();
        Viewport {
            width: size.width,
            height: size.height,
            scale: window.scale_factor(),
        }
    }
    fn resize(&mut self) -> io::Result<()> {
        self.update_display_binding();
        let viewport = self.viewport();
        self.drag_geometry_valid.set(false);
        if viewport.valid() {
            self.send(Command::Resize(crate::engine::ResizeRequest::new(
                viewport,
                Instant::now(),
            )));
        }
        // The viewport update schedules its own full layout/paint/presentation.
        // Native exposure redraws are handled separately by RedrawRequested.
        Ok(())
    }
    fn current_display_id(&self) -> Option<u32> {
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::MonitorHandleExtMacOS;
            self.window
                .as_ref()
                .and_then(|window| window.current_monitor())
                .map(|monitor| monitor.native_id())
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
    fn update_display_binding(&self) {
        if let Some(window) = &self.window {
            if let Ok(origin) = window.inner_position() {
                let scale = window.scale_factor();
                self.send(Command::WidgetScreenOrigin {
                    x_dip: (origin.x as f64 / scale).round() as i32,
                    y_dip: (origin.y as f64 / scale).round() as i32,
                    scale,
                });
            }
        }
        if let Some(display_id) = self.current_display_id() {
            if self.last_requested_display.replace(Some(display_id)) != Some(display_id) {
                self.send(Command::VSyncDisplayChanged(display_id));
            }
        }
    }
    fn send(&self, command: Command) {
        let changes_chrome = matches!(
            &command,
            Command::NewTab
                | Command::CloseActiveTab
                | Command::CycleTab(_)
                | Command::Reload
                | Command::Back
                | Command::Forward
                | Command::FocusAddress
                | Command::SetActive(false)
        ) || matches!(&command, Command::Input(interaction::input_events::InputEvent::Mouse(event))
                if event.r#type == interaction::input_events::MouseEventType::kDown && event.position.y < crate::chrome::HEIGHT)
            || matches!(&command, Command::Input(interaction::input_events::InputEvent::Key(event)) if event.key == "Enter");
        if changes_chrome {
            self.drag_geometry_valid.set(false);
        }
        if let Some(sender) = &self.commands {
            let command = match command {
                Command::Input(input)
                    if std::env::var_os("BROWSER_APP_TRACE_INPUT").is_some()
                        || browser_tracing::profile_input()
                        || browser_tracing::enabled() =>
                {
                    Command::QueuedInput {
                        input,
                        queued_at: Instant::now(),
                        samples: 1,
                    }
                }
                command => command,
            };
            let _ = sender.send(command);
        }
    }
    fn target_drag(&self, event: &winit::event::NativeDragDropEvent, scale: f64) {
        match crate::native_drag::Target::from_native(event, scale) {
            Ok(target) => self.send(Command::TargetDrag(target)),
            Err(error) => {
                event
                    .operation
                    .store(0, std::sync::atomic::Ordering::Release);
                eprintln!("rechrom-native-drop-error {error}");
            }
        }
    }
    /// Route the Windows OLE drop-target packets queued on this UI thread
    /// since the previous callback. Called first in every callback that can
    /// follow an OLE dispatch, so packets precede later window events.
    #[cfg(target_os = "windows")]
    fn route_native_drops(&self) {
        let events = crate::native_drag::take_drop_events();
        if events.is_empty() {
            return;
        }
        let Some(window) = &self.window else {
            return;
        };
        let scale = window.scale_factor();
        for event in &events {
            self.target_drag(event, scale);
        }
    }
}
impl ApplicationHandler<UserEvent> for App {
    fn open_urls(&mut self, _: &ActiveEventLoop, urls: Vec<String>) {
        let mut opened = 0;
        for raw in urls {
            let address = match crate::options::normalize_address(&raw) {
                Ok(address) => address,
                Err(error) => {
                    eprintln!("open-url: {error}");
                    continue;
                }
            };
            if opened > 0 {
                self.send(Command::NewTab);
            }
            self.send(Command::Navigate(address));
            opened += 1;
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attributes = Window::default_attributes()
                .with_title("Rechrom")
                .with_inner_size(LogicalSize::new(self.options.width, self.options.height))
                .with_min_inner_size(LogicalSize::new(320, 200));
            #[cfg(target_os = "macos")]
            let attributes = {
                use winit::platform::macos::WindowAttributesExtMacOS;
                attributes
                    .with_fullsize_content_view(true)
                    .with_titlebar_transparent(true)
                    .with_title_hidden(true)
            };
            // The embedding registers its own OLE drop target on this window.
            #[cfg(target_os = "windows")]
            let attributes = {
                use winit::platform::windows::WindowAttributesExtWindows;
                attributes.with_drag_and_drop(false)
            };
            match event_loop.create_window(attributes) {
                Ok(window) => {
                    window.set_ime_allowed(true);
                    #[cfg(target_os = "windows")]
                    if let Err(error) = crate::native_drag::register_drop_target(&window) {
                        self.fail(event_loop, "app", error);
                        return;
                    }
                    self.window = Some(Arc::new(window));
                }
                Err(error) => {
                    self.fail(event_loop, "app", error);
                    return;
                }
            }
        }
        crate::native_keyboard_modifiers::update(None);
        if self.commands.is_none() {
            let window = self.window.as_ref().unwrap().clone();
            let surface = match WindowSurface::new(window.clone(), window) {
                Ok(surface) => surface,
                Err(error) => {
                    self.fail(event_loop, "app", error);
                    return;
                }
            };
            match engine::spawn(
                self.viewport(),
                self.options.address.clone(),
                self.output.clone(),
                DisplayTarget::Window(surface),
                self.window
                    .as_ref()
                    .and_then(|window| window.current_monitor())
                    .and_then(|monitor| monitor.refresh_rate_millihertz())
                    .map(|rate| Duration::from_secs_f64(1000.0 / f64::from(rate)))
                    .unwrap_or(Duration::from_secs_f64(1.0 / 60.0)),
                self.current_display_id(),
                presentation_config(std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some()),
                self.options.prefers_reduced_motion,
            ) {
                Ok(commands) => {
                    crate::devtools_host::attach_commands(&commands);
                    self.commands = Some(commands);
                    self.update_display_binding();
                    self.last_requested_display.set(self.current_display_id());
                }
                Err(error) => {
                    self.fail(event_loop, "app", error);
                    return;
                }
            }
            self.deadline = self
                .options
                .exit_after
                .map(|duration| Instant::now() + duration);
        }
        if let Err(error) = self.resize() {
            self.fail(event_loop, "app", error);
        }
    }
    fn suspended(&mut self, _: &ActiveEventLoop) {
        crate::native_drag::shutdown();
        self.send(Command::Stop);
        self.commands = None;
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        #[cfg(target_os = "windows")]
        self.route_native_drops();
        match event {
            UserEvent::StartSystemDrag(start) => {
                crate::native_drag::start(self.window.as_deref(), start)
            }
            UserEvent::OpenDevTools => self.open_devtools(),
            UserEvent::CloseWindow => {
                self.send(Command::Stop);
                event_loop.exit();
            }
            UserEvent::FrameReady => {} // Diagnostic mailbox path only.
            UserEvent::ChromeDragRegions {
                viewport,
                frame_sequence,
                regions,
            } => {
                // Geometry is emitted after replay/present and belongs to that
                // submitted frame, never a pending resize or layout prediction.
                if viewport == self.viewport() && frame_sequence > self.drag_frame_sequence {
                    self.drag_frame_sequence = frame_sequence;
                    self.drag_regions = regions;
                    self.drag_geometry_valid.set(true);
                }
            }
            UserEvent::FrameSwapCompleted(viewport) => {
                self.presented += 1;
                if self.presented == 1 {
                    println!(
                        "window-swap-completed\t{}x{}\tscale={}",
                        viewport.width, viewport.height, viewport.scale
                    );
                }
            }
            UserEvent::Location(address) => {
                browser_tracing::register_target(1, "Page", &address);
                self.current_location.clone_from(&address);
                if let Some(window) = &self.window {
                    window.set_title(&format!("Rechrom — {address}"));
                }
            }
            UserEvent::CursorChanged(cursor) => {
                // A delayed page reply must not restore a content cursor after
                // the pointer has left the view or the window lost activation.
                if let Some(window) = &self.window {
                    if !self.input.pointer_inside() {
                        return;
                    }
                    if let Err(error) = crate::input::set_cursor(event_loop, window, &cursor) {
                        eprintln!("window-cursor-error {error}");
                    }
                }
            }
            UserEvent::CaretChanged(rect) => {
                if let (Some(window), Some(rect)) = (&self.window, rect) {
                    window.set_ime_cursor_area(
                        LogicalPosition::new(rect.x, rect.y),
                        LogicalSize::new(rect.width, rect.height),
                    );
                }
            }
            UserEvent::TextInputStateChanged(state) => {
                #[cfg(target_os = "macos")]
                if let Some(window) = &self.window {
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
            UserEvent::Message(message) => eprintln!("page: {message}"),
            UserEvent::PageError(error) => {
                devtools::report_page_error(error.json());
                error.emit_stderr();
            }
            UserEvent::Fatal(FatalError { source, message }) => {
                self.fail(event_loop, source, message)
            }
        }
    }
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        #[cfg(target_os = "windows")]
        self.route_native_drops();
        let Some(window) = &self.window else {
            return;
        };
        if window.id() != window_id {
            return;
        }
        crate::native_keyboard_modifiers::update(Some(&event));
        if matches!(&event, WindowEvent::KeyboardInput { event, .. }
            if event.state == winit::event::ElementState::Pressed
            && event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::F12))
        {
            self.open_devtools();
            return;
        }
        // BridgedContentView::hitTest: (bridged_content_view.mm:287-329).
        // A caption press belongs to the native frame. Window dragging can
        // consume the release, so never start a toolbar press for that pair.
        if let WindowEvent::MouseInput {
            state,
            button: winit::event::MouseButton::Left,
            ..
        } = &event
        {
            if state.is_pressed() {
                let point = self.input.cursor_position();
                self.caption_press = self.input.pointer_inside()
                    && self.drag_geometry_valid.get()
                    && self.drag_regions.iter().any(|r| r.contains(point.x, point.y))
                    && window.drag_window().is_ok();
                if self.caption_press {
                    return;
                }
            } else if std::mem::take(&mut self.caption_press) {
                return;
            }
        }
        match &event {
            WindowEvent::NativeDragDrop(event) => self.target_drag(event, window.scale_factor()),
            WindowEvent::CloseRequested => {
                self.send(Command::Stop);
                event_loop.exit();
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Err(error) = self.resize() {
                    self.fail(event_loop, "app", error);
                }
            }
            WindowEvent::Moved(_) => self.update_display_binding(),
            WindowEvent::RedrawRequested => self.send(Command::Redraw),
            WindowEvent::Focused(active) => {
                for command in self.input.event(&event, window.scale_factor()) {
                    self.send(command);
                }
                if !active {
                    if let Err(error) = crate::input::set_cursor(
                        event_loop,
                        window,
                        &interaction::output::Cursor::default(),
                    ) {
                        eprintln!("window-cursor-error {error}");
                    }
                }
                self.send(Command::SetActive(*active));
            }
            WindowEvent::MouseWheel {
                delta,
                phase,
                native,
                ..
            } => {
                let (delta_x, delta_y) = match delta {
                    winit::event::MouseScrollDelta::LineDelta(x, y) => {
                        (f64::from(*x), f64::from(*y))
                    }
                    winit::event::MouseScrollDelta::PixelDelta(point) => (point.x, point.y),
                };
                browser_tracing::instant(
                    "input",
                    "WheelReceived",
                    &[
                        ("delta_x", delta_x),
                        ("delta_y", delta_y),
                        (
                            "phase",
                            native.as_ref().map_or(0.0, |event| event.phase as f64),
                        ),
                        (
                            "momentum_phase",
                            native
                                .as_ref()
                                .map_or(0.0, |event| event.momentum_phase as f64),
                        ),
                        (
                            "timestamp_seconds",
                            native.as_ref().map_or(0.0, |event| event.timestamp_seconds),
                        ),
                    ],
                );
                let sample =
                    self.input
                        .wheel_sample(*delta, *phase, *native, window.scale_factor());
                self.send(Command::Wheel(sample));
                browser_tracing::instant("input", "WheelHandled", &[]);
            }
            _ => {
                if matches!(&event, WindowEvent::CursorLeft { .. }) {
                    if let Err(error) = crate::input::set_cursor(
                        event_loop,
                        window,
                        &interaction::output::Cursor::default(),
                    ) {
                        eprintln!("window-cursor-error {error}");
                    }
                }
                let scale = window.scale_factor();
                for command in self.input.event(&event, scale) {
                    self.send(command);
                }
            }
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "windows")]
        self.route_native_drops();
        crate::native_keyboard_modifiers::update(None);
        let drag_deadline = crate::native_drag::poll();
        let now = Instant::now();
        if let Some(command) = self.input.take_due_wheel_end(now) {
            self.send(command);
        }
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.send(Command::Stop);
            event_loop.exit();
            return;
        }
        // Keep the existing app stop deadline while waking for the official
        // pending finger-end timeout even when no more native events arrive.
        let deadline = match (self.deadline, self.input.pending_wheel_end_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let deadline = match (deadline, drag_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(deadline) = deadline {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        crate::native_drag::shutdown();
        self.send(Command::Stop);
        println!("window-closed\tpresents={}", self.presented);
    }
}
