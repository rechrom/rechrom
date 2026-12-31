use crate::window_surface::DisplayTarget;
use crate::{
    browser_window::{BrowserWindow, BrowserWindowParams, WindowHandle},
    renderer_runtime::RendererRuntime,
    crash_report::{CrashReport, CrashReportSink, JsonCrashReportSink},
    engine::{self, Command, FatalError, Output, UserEvent, Viewport},
    options::Options,
};
use platform::host::window::{
    PlatformWindow, WindowBinding, WindowControls, WindowEvent, WindowMetrics, WindowOptions,
};
use platform::text_input::TextInputProvider;
use std::{
    io,
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};

/// Convenience entry for hosts that own a blocking window event loop.
pub fn run(
    options: Options,
    context_options: platform::ContextOptions,
    events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
) -> Result<(), Box<dyn std::error::Error>> {
    run_inner(options, context_options, events, #[cfg(feature = "cdp")] None)
}

#[cfg(feature = "cdp")]
type OnReady = Box<dyn FnOnce(crate::CdpEndpoint) -> io::Result<()>>;

#[cfg(feature = "cdp")]
pub fn run_with_cdp(
    options: Options,
    context_options: platform::ContextOptions,
    events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
    ready: impl FnOnce(crate::CdpEndpoint) -> io::Result<()> + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    run_inner(options, context_options, events, Some(Box::new(ready)))
}

fn run_inner(
    options: Options,
    context_options: platform::ContextOptions,
    events: impl platform::host::window::WindowEventLoop<crate::UserEvent>,
    #[cfg(feature = "cdp")] ready: Option<OnReady>,
) -> Result<(), Box<dyn std::error::Error>> {
    let window = WindowOptions {
        title: "Rechrom".into(),
        size: (options.width, options.height),
        minimum_size: (320, 200),
    };
    let mut app = Application::new(options, context_options, events.notifier())?;
    #[cfg(feature = "cdp")]
    {
        app.on_cdp_ready = ready;
    }
    events.run(window, |window, event| app.handle_event(window, event))?;
    app.finish()?;
    Ok(())
}

pub(crate) fn presentation_config(capture_frames: bool, options: &crate::Options) -> crate::presentation_runtime::Config {
    crate::presentation_runtime::Config {
        // Placement is a host policy. Compositor and Display keep the same
        // message boundary whichever executor and render target are chosen.
        display_executor: if std::env::var_os("RUST_AI_DISPLAY_WITH_COMPOSITOR").is_some() {
            crate::presentation_runtime::DisplayExecutor::CompositorThread
        } else {
            crate::presentation_runtime::DisplayExecutor::DedicatedThread
        },
        capture_frames,
        display: Some(options.display),
        compositor: options.compositor,
        max_saved_frames: options.max_saved_frames,
    }
}

/// Owned by the UI sequence. Hosts with their own run loop retain this value
/// and call handle_event for the lifetime of the bound window.
pub struct Application {
    _profile: crate::profile::Profile,
    context: Arc<browser::BrowserContext>,
    renderer: RendererRuntime,
    #[cfg(feature = "cdp")]
    on_cdp_ready: Option<OnReady>,
    browser_message: Option<Box<dyn Fn(&Application, crate::BrowserMessage)>>,
    options: Options,
    current_location: String,
    crash_reports: Option<Box<dyn CrashReportSink>>,
    output: Output,
    viewport: Option<Viewport>,
    window: Option<WindowHandle>,
    text_input: Option<Box<dyn TextInputProvider>>,
    editor: Option<([u64; 2], u64)>,
    controls: Option<Rc<WindowControls>>,
    error: Option<String>,
    presented: u64,
    suspended: bool,
    focused: bool,
    drag_frame_sequence: u64,
    display: Option<Box<dyn platform::display::DisplayProvider>>,
    display_properties: Option<engine::DisplayProperties>,
}
impl Application {
    /// Sample this browser's allocation tree, including its live Pages.
    pub fn memory_stats(&self) -> Option<browser::MemoryStats> {
        self.context.memory_allocator.stats()
    }

    /// This application's branch and a separate sample from its host.
    pub fn memory_report(&self) -> browser::MemoryReport {
        self.context.memory_report()
    }

    /// The notifier must enqueue the supplied message on the owning UI
    /// sequence. It may be called on any browser thread.
    pub fn new(
        options: Options,
        context_options: platform::ContextOptions,
        notify: Arc<dyn Fn(crate::UserEvent) + Send + Sync>,
    ) -> io::Result<Self> {
        options.validate_layout()?;
        let profile = crate::profile::Profile::open(options.user_data_dir.as_deref());
        let context = crate::browser_context::create(context_options, &options, false, &profile)?;
        let renderer = RendererRuntime::new(&context, options.main_thread_policy)?;
        let current_location = options.address.clone();
        let crash_reports = options.working_directory.as_ref().map(|path| {
            Box::new(JsonCrashReportSink::new(path.join("rechrom-crash-reports")))
                as Box<dyn CrashReportSink>
        });
        let mailbox = Arc::new(Mutex::new(None));
        Ok(Self {
            _profile: profile,
            renderer,
            context,
            #[cfg(feature = "cdp")]
            on_cdp_ready: None,
            browser_message: None,
            options,
            current_location,
            crash_reports,
            output: Output {
                mailbox,
                notify: Arc::new(move |event| notify(crate::UserEvent(event))),
            },
            viewport: None,
            window: None,
            text_input: None,
            editor: None,
            controls: None,
            error: None,
            presented: 0,
            suspended: false,
            focused: true,
            drag_frame_sequence: 0,
            display: None,
            display_properties: None,
        })
    }

    /// Finish after the event loop exits and report any fatal host error.
    pub fn finish(mut self) -> io::Result<()> {
        self.error.take().map_or(Ok(()), |error| Err(io::Error::other(error)))
    }

    fn stop(&mut self) {
        self.window = None;
        self.text_input = None;
        self.editor = None;
    }

    #[cfg(feature = "cdp")]
    /// Set the per-attachment backend factory after binding the window.
    /// None prevents new connections while an embedder loads the backend.
    pub fn set_cdp_backend(
        &self,
        factory: Option<fn() -> crate::InspectionHost>,
    ) -> Result<(), crate::CdpError> {
        self.window.as_ref().and_then(|w| w.cdp.as_ref())
            .ok_or(crate::CdpError::NotReady)?.set_cdp_backend(factory);
        Ok(())
    }

    #[cfg(feature = "cdp")]
    /// Attach to this window after it has been bound. Commands are queued
    /// locally. The callback receives protocol messages on the session thread.
    pub fn get_cdp(
        &self,
        target: crate::CdpTarget,
        on_event: impl FnMut(crate::CdpEvent) + Send + 'static,
    ) -> Result<crate::CdpChannel, crate::CdpError> {
        self.window
            .as_ref()
            .and_then(|w| w.cdp.as_ref())
            .ok_or(crate::CdpError::NotReady)?
            .get_cdp(target, on_event)
    }

    /// Subscribe on the owning UI sequence. The callback may reply through
    /// this Application directly or arrange an asynchronous reply.
    pub fn on_browser_message(&mut self, listener: impl Fn(&Self, crate::BrowserMessage) + 'static) {
        self.browser_message = Some(Box::new(listener));
    }

    /// Mount a trusted host-supplied memory client independently of a tab or CDP.
    /// Echo the session so late responses cannot reach a replacement document.
    #[cfg(feature = "memory-panel")]
    pub fn mount_memory_panel(&self, html: String, session: u32) -> io::Result<crate::MountedPage> {
        let send = |kind: &'static str| {
            let notify = self.output.notify.clone();
            move || notify(UserEvent::BrowserMessage(crate::BrowserMessage {
                kind: kind.into(),
                payload: session.to_string(),
            }))
        };
        let close = send("memory.close");
        let sample = send("memory.sample");
        let mut options = crate::PageOptions::new(html).with_title("Memory panel").on_action(move |action| {
            if action == "close" {
                close();
            }
        });
        options.host = Some(Arc::new(move |message| {
            if message == "sample" {
                sample();
            }
        }));
        let panel = self.mount(options)?;
        panel.show_in("sidebar")?;
        Ok(panel)
    }

    /// Deliver to the attached browser controls, never the selected tab.
    pub fn send_browser_message(&self, message: crate::BrowserMessage) -> io::Result<()> {
        self.page_commands()?
            .send(Command::BrowserMessage(message))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "window closed"))
    }

    pub(crate) fn page_commands(&self) -> io::Result<&mpsc::Sender<Command>> {
        self.window.as_ref().filter(|_| self.options.layout.is_some())
            .map(WindowHandle::commands)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "browser UI is not attached"))
    }

    #[cfg(feature = "devtools-panel")]
    fn open_devtools(&self) {
        self.send(Command::ToggleDevTools);
    }

    #[cfg(feature = "devtools-ui")]
    pub(crate) fn tools_endpoint(&self) -> Result<crate::CdpEndpoint, crate::CdpError> {
        if self.options.layout.is_none() {
            return Err(crate::CdpError::NotReady);
        }
        self.window
            .as_ref()
            .and_then(|window| window.cdp.clone())
            .ok_or(crate::CdpError::NotReady)
    }

    fn fail(
        &mut self,
        window: &dyn PlatformWindow,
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
        if let (Some(sink), Some(path)) = (&self.crash_reports, &self.options.working_directory) {
            match sink.write(CrashReport {
                source,
                message: &message,
                url: &self.current_location,
                working_directory: path,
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
        window.exit();
    }
    fn refresh_display(&mut self, insets: Option<platform::display::SafeAreaInsets>) {
        let Some(previous) = self.display_properties else { return };
        let screen = self.display.as_ref()
            .and_then(|display| display.screen_info())
            .filter(|info| info.valid())
            .unwrap_or(previous.screen);
        let next = engine::DisplayProperties { screen, safe_area: insets };
        if next != previous {
            self.display_properties = Some(next);
            self.send(Command::DisplayChanged(next));
        }
    }

    fn update_metrics(&mut self, metrics: WindowMetrics, resized: bool) {
        let size = metrics.pixels;
        let viewport = Viewport {
            toolbar_height: self.options.chrome_height(),
            toolbar_at_bottom: self.options.bottom_navigation(),
            width: size.width,
            height: size.height,
            scale: size.scale,
        };
        if let Some((x_dip, y_dip)) = metrics.origin_dip {
            self.send(Command::WidgetScreenOrigin {
                x_dip,
                y_dip,
                scale: size.scale,
            });
        }
        if resized {
            self.viewport = Some(viewport);
            if let Some(controls) = &self.controls {
                controls.clear_caption();
            }
            if viewport.valid() {
                self.send(Command::Resize(engine::ResizeRequest::new(
                    viewport,
                    Instant::now(),
                )));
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
                | Command::SystemBack
                | Command::Forward
                | Command::FocusAddress
                | Command::SetActive(false)
        ) || matches!(&command, Command::Input(interaction::input_events::InputEvent::Mouse(event))
                if event.r#type == interaction::input_events::MouseEventType::kDown && self.viewport.is_some_and(|v| {
                    let y = event.position.y - f64::from(v.toolbar_top()) / v.scale;
                    y >= 0. && y < v.toolbar_dip()
                }))
            || matches!(&command, Command::Input(interaction::input_events::InputEvent::Key(event)) if event.key == "Enter");
        if changes_chrome {
            if let Some(controls) = &self.controls {
                controls.clear_caption();
            }
        }
        if let Some(window) = &self.window {
            Self::enqueue(window.commands(), command);
        }
    }

    fn enqueue(sender: &mpsc::Sender<Command>, command: Command) {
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
    fn open_urls(&mut self, urls: Vec<String>) {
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

    fn attach(&mut self, binding: WindowBinding) -> io::Result<()> {
        if self.window.is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "window already attached"));
        }
        let metrics = binding.metrics;
        let size = metrics.pixels;
        let viewport = Viewport {
            toolbar_height: self.options.chrome_height(),
            toolbar_at_bottom: self.options.bottom_navigation(),
            width: size.width,
            height: size.height,
            scale: size.scale,
        };
        let screen = binding.display.screen_info().filter(|info| info.valid())
            .unwrap_or_else(|| viewport.virtual_display().screen);
        let display = engine::DisplayProperties { screen, safe_area: metrics.content_safe_area };
        let params = BrowserWindowParams {
            layout: self.options.layout,
            services: binding.services,
            display,
            viewport,
            output: self.output.clone(),
            target: DisplayTarget::Window(binding.output),
            frame_source: crate::begin_frame_source::OrderedBeginFrameSource::new(
                |notify| (binding.connect_vsync)(screen, notify),
            )?,
            scheduler: self.options.take_display_scheduler(),
            config: presentation_config(
                std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some(),
                &self.options,
            ),
        };
        let window = BrowserWindow::spawn(
            self.context.clone(),
            self.renderer.clone(),
            params,
            self.options.address.clone(),
            self.options.page_preferences()?,
        )?;
        #[cfg(feature = "cdp")]
        if let Some(ready) = self.on_cdp_ready.take() {
            ready(window.cdp.as_ref().unwrap().clone())?;
        }
        // Native callbacks are ordered by the UI loop, just like key events.
        // A callback retained beyond shutdown must not keep the host alive.
        let target = window.weak_commands();
        binding.text_input.commands().connect(move |command, sequence| {
            if let Some(sender) = target.upgrade() {
                Self::enqueue(&sender, Command::Input(command.into_input(sequence)));
            }
        })?;
        self.window = Some(window);
        self.text_input = Some(binding.text_input);
        self.controls = Some(binding.controls.clone());
        self.display = Some(binding.display);
        self.display_properties = Some(display);
        self.update_metrics(metrics, true);
        binding.controls.set_deadline(
            self.options
                .exit_after
                .map(|duration| Instant::now() + duration),
        );
        Ok(())
    }

    fn user_event(&mut self, window: &dyn PlatformWindow, event: UserEvent) {
        match event {
            UserEvent::StartSystemDrag(start) => window.start_drag(start),
            UserEvent::CloseWindow => {
                self.stop();
                window.exit();
            }
            UserEvent::FrameReady => {} // Diagnostic mailbox path only.
            UserEvent::ChromeDragRegions {
                viewport,
                frame_sequence,
                regions,
            } => {
                // Geometry is emitted after replay/present and belongs to that
                // submitted frame, never a pending resize or layout prediction.
                if Some(viewport) == self.viewport && frame_sequence > self.drag_frame_sequence {
                    self.drag_frame_sequence = frame_sequence;
                    if let Some(controls) = &self.controls {
                        controls.set_caption_regions(regions);
                    }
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
                window.set_title(&format!("Rechrom — {address}"));
            }
            UserEvent::CursorChanged(cursor) => window.set_cursor(&cursor),
            UserEvent::TouchTextInput { request, target } => {
                if let Some(provider) = &self.text_input {
                    provider.prepare_touch(request, target);
                }
            }
            UserEvent::TextInputChanged { state, caret } => {
                if let Some(provider) = &self.text_input {
                    let editor = state.as_ref().map(|s| (s.document_token, s.node_id));
                    if self.editor.is_some() && self.editor != editor {
                        provider.cancel_composition();
                    }
                    self.editor = editor;
                    // Installing a new editor may synchronously query its caret.
                    provider.update_geometry(caret);
                    provider.update_state(state);
                }
            }
            UserEvent::BrowserMessage(message) => {
                if let Some(listener) = &self.browser_message {
                    listener(self, message);
                }
            }
            UserEvent::Message(message) => eprintln!("page: {message}"),
            UserEvent::PageError(error) => {
                #[cfg(feature = "cdp")]
                if let Some(cdp) = self.window.as_ref().and_then(|w| w.cdp.as_ref()) {
                    cdp.page_error(error.json());
                }
                error.emit_stderr();
            }
            UserEvent::Fatal(FatalError { source, message }) => self.fail(window, source, message),
        }
    }
}

impl Application {
    pub fn handle_event(
        &mut self,
        window: &dyn PlatformWindow,
        event: WindowEvent<crate::UserEvent>,
    ) {
        match event {
            WindowEvent::Attached(binding) => {
                if let Err(error) = self.attach(binding) {
                    self.fail(window, "app", error);
                }
            }
            WindowEvent::Suspended => {
                if !self.suspended && self.window.is_some() {
                    self.suspended = true;
                    self.send(Command::SetVisible(false));
                    self.send(Command::SetActive(false));
                }
            }
            WindowEvent::Resumed(metrics) => {
                self.update_metrics(metrics, true);
                self.refresh_display(metrics.content_safe_area);
                if self.suspended {
                    self.suspended = false;
                    self.send(Command::SetVisible(true));
                    self.send(Command::SetActive(self.focused));
                }
            }
            WindowEvent::Moved(metrics) | WindowEvent::DisplayChanged(metrics) => {
                self.refresh_display(metrics.content_safe_area);
                self.update_metrics(metrics, false);
            }
            WindowEvent::ViewportInsetBottom(px) => self.send(Command::ViewportInsetBottom(px)),
            WindowEvent::Resized(metrics) => {
                // Invalidate the old embedding size before the new safe area
                // can be applied to a tab from the previous orientation.
                self.update_metrics(metrics, true);
                self.refresh_display(metrics.content_safe_area);
            }
            WindowEvent::Focused(active) => {
                self.focused = active;
                if self.suspended {
                    return;
                }
                if active {
                    self.refresh_display(self.display_properties.and_then(|p| p.safe_area));
                }
                self.send(Command::SetActive(active));
            }
            WindowEvent::Keyboard(key) => {
                if !key.can_accelerate() || !self.accelerator(&key.key) {
                    for event in key.into_events() {
                        self.send(Command::Input(event));
                    }
                }
            }
            WindowEvent::Input(input) => self.send(Command::Input(input)),
            WindowEvent::TouchArbitrationChanged(change) => {
                self.send(Command::TouchArbitrationChanged(change))
            }
            WindowEvent::Wheel(sample) => self.send(Command::Wheel(sample)),
            WindowEvent::Drag(target) => self.send(Command::TargetDrag(target)),
            WindowEvent::BackRequested => self.send(Command::SystemBack),
            WindowEvent::Redraw => self.send(Command::Redraw),
            WindowEvent::OpenUrls(urls) => self.open_urls(urls),
            WindowEvent::Message(message) => self.user_event(window, message.0),
            WindowEvent::Error(error) => self.fail(window, "app", error),
            WindowEvent::CloseRequested | WindowEvent::Deadline => {
                self.stop();
                window.exit();
            }
            WindowEvent::Exiting => {
                self.stop();
                println!("window-closed\tpresents={}", self.presented);
            }
        }
    }

    fn accelerator(&self, event: &interaction::input_events::KeyEvent) -> bool {
        let key = event.key.as_str();
        let modifiers = event.modifiers;
        #[cfg(feature = "devtools-panel")]
        if key == "F12" {
            if !event.repeat {
                self.open_devtools();
            }
            return true;
        }
        if let Some(command) = crate::input::accelerator(key, modifiers) {
            self.send(command);
            return true;
        }
        false
    }
}

impl Drop for Application {
    fn drop(&mut self) {
        self.stop();
    }
}
