use crate::window_surface::DisplayTarget;
use crate::{
    crash_report::{CrashReport, CrashReportSink, JsonCrashReportSink},
    engine::{self, Command, FatalError, Output, UserEvent, Viewport},
    options::Options,
};
use platform::host::window::{
    PlatformWindow, WindowBinding, WindowControls, WindowEvent, WindowMetrics, WindowOptions,
};
use std::{
    io,
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};

pub fn run(
    options: Options,
    context: Arc<browser::BrowserContext>,
    events: impl platform::host::window::WindowEventLoop<UserEvent>,
    show_devtools: fn(&str) -> io::Result<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let working_directory = std::env::current_dir()?;
    let current_location = options.address.clone();
    let crash_reports: Option<Box<dyn CrashReportSink>> = Some(Box::new(JsonCrashReportSink::new(
        working_directory.join("rechrom-crash-reports"),
    )));
    let devtools_url = crate::devtools_host::serve(
        options.devtools_port,
        &options.address,
        context.platform.presentation_thread.clone(),
    )?;
    let options_for_window = WindowOptions {
        title: "Rechrom".into(),
        size: (options.width, options.height),
        minimum_size: (320, 200),
    };
    let notify = events.notifier();
    let mailbox: engine::FrameMailbox = Arc::new(Mutex::new(None));
    crate::devtools_host::attach_screenshots(mailbox.clone());
    let mut app = App {
        context,
        show_devtools,
        devtools_url,
        options,
        working_directory,
        current_location,
        crash_reports,
        output: Output { mailbox, notify },
        viewport: None,
        commands: None,
        controls: None,
        error: None,
        presented: 0,
        drag_frame_sequence: 0,
        last_requested_display: None,
    };
    events.run(options_for_window, |window, event| app.event(window, event))?;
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
    show_devtools: fn(&str) -> io::Result<()>,
    context: Arc<browser::BrowserContext>,
    devtools_url: String,
    options: Options,
    working_directory: std::path::PathBuf,
    current_location: String,
    crash_reports: Option<Box<dyn CrashReportSink>>,
    output: Output,
    viewport: Option<Viewport>,
    commands: Option<mpsc::Sender<Command>>,
    controls: Option<Rc<WindowControls>>,
    error: Option<String>,
    presented: u64,
    drag_frame_sequence: u64,
    last_requested_display: Option<u32>,
}
impl App {
    fn open_devtools(&self) {
        if let Err(error) = (self.show_devtools)(&self.devtools_url) {
            eprintln!("DevTools: {error}");
        }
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
        window.exit();
    }
    fn update_metrics(&mut self, metrics: WindowMetrics, resized: bool) {
        let size = metrics.pixels;
        let viewport = Viewport {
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
        if let Some(display) = metrics.display {
            if self.last_requested_display.replace(display) != Some(display) {
                self.send(Command::VSyncDisplayChanged(display));
            }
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
                | Command::Forward
                | Command::FocusAddress
                | Command::SetActive(false)
        ) || matches!(&command, Command::Input(interaction::input_events::InputEvent::Mouse(event))
                if event.r#type == interaction::input_events::MouseEventType::kDown && event.position.y < crate::chrome::HEIGHT)
            || matches!(&command, Command::Input(interaction::input_events::InputEvent::Key(event)) if event.key == "Enter");
        if changes_chrome {
            if let Some(controls) = &self.controls {
                controls.clear_caption();
            }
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

    fn resume(&mut self, binding: WindowBinding) -> io::Result<()> {
        let metrics = binding.metrics;
        let size = metrics.pixels;
        let window = crate::browser_host::BrowserWindow {
            services: binding.services,
            viewport: Viewport {
                width: size.width,
                height: size.height,
                scale: size.scale,
            },
            output: self.output.clone(),
            target: DisplayTarget::Window(binding.output),
            frame_source: crate::begin_frame_source::OrderedBeginFrameSource::new(
                binding.connect_vsync,
            )?,
            config: presentation_config(std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some()),
        };
        let commands = crate::browser_host::spawn(
            self.context.clone(),
            window,
            self.options.address.clone(),
            self.options.prefers_reduced_motion,
        )?;
        crate::devtools_host::attach_commands(&commands);
        self.commands = Some(commands);
        self.controls = Some(binding.controls.clone());
        self.last_requested_display = metrics.display;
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
            UserEvent::OpenDevTools => self.open_devtools(),
            UserEvent::CloseWindow => {
                self.send(Command::Stop);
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
            UserEvent::CaretChanged(Some(rect)) => window.set_ime_cursor_area(rect),
            UserEvent::CaretChanged(None) => {}
            UserEvent::TextInputStateChanged(state) => window.set_ime_text_state(state),
            UserEvent::Message(message) => eprintln!("page: {message}"),
            UserEvent::PageError(error) => {
                devtools::report_page_error(error.json());
                error.emit_stderr();
            }
            UserEvent::Fatal(FatalError { source, message }) => self.fail(window, source, message),
        }
    }
}

impl App {
    fn event(&mut self, window: &dyn PlatformWindow, event: WindowEvent<UserEvent>) {
        match event {
            WindowEvent::Resumed(binding) => {
                if let Err(error) = self.resume(binding) {
                    self.fail(window, "app", error);
                }
            }
            WindowEvent::Suspended => {
                self.send(Command::Stop);
                self.commands = None;
                self.controls = None;
                self.viewport = None;
                self.drag_frame_sequence = 0;
            }
            WindowEvent::Moved(metrics) => self.update_metrics(metrics, false),
            WindowEvent::Resized(metrics) => self.update_metrics(metrics, true),
            WindowEvent::Focused(active) => self.send(Command::SetActive(active)),
            WindowEvent::Keyboard(key) => {
                if !key.can_accelerate() || !self.accelerator(&key.key) {
                    for event in key.into_events() {
                        self.send(Command::Input(event));
                    }
                }
            }
            WindowEvent::Input(input) => self.send(Command::Input(input)),
            WindowEvent::Wheel(sample) => self.send(Command::Wheel(sample)),
            WindowEvent::Drag(target) => self.send(Command::TargetDrag(target)),
            WindowEvent::Redraw => self.send(Command::Redraw),
            WindowEvent::OpenUrls(urls) => self.open_urls(urls),
            WindowEvent::Message(message) => self.user_event(window, message),
            WindowEvent::Error(error) => self.fail(window, "app", error),
            WindowEvent::CloseRequested | WindowEvent::Deadline => {
                self.send(Command::Stop);
                window.exit();
            }
            WindowEvent::Exiting => {
                self.send(Command::Stop);
                println!("window-closed\tpresents={}", self.presented);
            }
        }
    }

    fn accelerator(&self, event: &interaction::input_events::KeyEvent) -> bool {
        let key = event.key.as_str();
        let modifiers = event.modifiers;
        if key == "F12" {
            self.open_devtools();
            return true;
        }
        if let Some(command) = crate::input::accelerator(key, modifiers) {
            self.send(command);
            return true;
        }
        false
    }
}
