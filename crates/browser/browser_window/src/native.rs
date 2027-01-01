//! One native surface and its UI-sequence state. Input, geometry and IME
//! callbacks never outlive the window that received the platform binding.
use crate::{
    controller::{
        Command, DisplayProperties, DisplayTarget, FatalError, OrderedBeginFrameSource, Output,
        ResizeRequest, Surface, UserEvent as Event, Viewport,
    },
    layout::BrowserLayout,
    BrowserWindow, WindowTarget,
};
use interaction::input_events::{EventModifiers, InputEvent, KeyEvent, MouseEventType};
use platform::host::window::{
    PlatformWindow, WindowBinding, WindowControls, WindowEvent, WindowMetrics,
};
use std::{
    io,
    rc::Rc,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

/// Opaque wakeup. Return it on the UI sequence as WindowEvent::Message.
pub struct UserEvent(Event);

#[cfg(feature = "memory-panel")]
impl UserEvent {
    pub fn browser_message(message: crate::BrowserMessage) -> Self {
        Self(Event::BrowserMessage(message))
    }
}

/// Only application-level effects leave the window.
pub enum WindowAction {
    None,
    Close,
    Location(String),
    Message(crate::BrowserMessage),
    Fatal {
        source: &'static str,
        message: String,
    },
}

pub struct Native {
    viewport: Viewport,
    text_input: Box<dyn platform::text_input::TextInputProvider>,
    editor: Option<([u64; 2], u64)>,
    controls: Rc<WindowControls>,
    display: Box<dyn platform::display::DisplayProvider>,
    properties: DisplayProperties,
    presented: u64,
    suspended: bool,
    focused: bool,
    drag_frame_sequence: u64,
}

impl WindowTarget<Native> {
    pub fn native(
        binding: WindowBinding,
        layout: Option<BrowserLayout>,
        notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
        exit_after: Option<Duration>,
    ) -> io::Result<Self> {
        let WindowBinding {
            metrics,
            display,
            text_input,
            controls,
            services,
            output,
            connect_vsync,
        } = binding;
        let size = metrics.pixels;
        let viewport = Viewport {
            toolbar_height: layout.map_or(0, BrowserLayout::controls_height),
            toolbar_at_bottom: layout.is_some_and(|layout| layout.navigation.at_bottom),
            width: size.width,
            height: size.height,
            scale: size.scale,
        };
        let screen = display
            .screen_info()
            .filter(|info| info.valid())
            .unwrap_or_else(|| viewport.virtual_display().screen);
        let properties = DisplayProperties {
            screen,
            safe_area: metrics.content_safe_area,
        };
        let host = Native {
            viewport,
            text_input,
            editor: None,
            controls,
            display,
            properties,
            presented: 0,
            suspended: false,
            focused: true,
            drag_frame_sequence: 0,
        };
        Ok(Self {
            bind: Box::new(move |controller| {
                BrowserWindow { controller, host }.connect(metrics, exit_after)
            }),
            surface: Surface {
                services,
                layout,
                viewport,
                display: properties,
                output: Output::new(move |event| notify(UserEvent(event))),
                target: DisplayTarget::Window(output),
                frame_source: OrderedBeginFrameSource::new(|notify| connect_vsync(screen, notify))?,
            },
        })
    }
}

impl BrowserWindow<Native> {
    fn connect(mut self, metrics: WindowMetrics, exit_after: Option<Duration>) -> io::Result<Self> {
        // The IME can retain its callback after teardown. It must not keep
        // the controller alive or deliver to a replacement window.
        let target = self.controller.weak_commands();
        self.host
            .text_input
            .commands()
            .connect(move |command, sequence| {
                if let Some(sender) = target.upgrade() {
                    Self::enqueue(&sender, Command::Input(command.into_input(sequence)));
                }
            })?;
        self.update_metrics(metrics, true);
        self.host
            .controls
            .set_deadline(exit_after.map(|duration| Instant::now() + duration));
        Ok(self)
    }

    pub fn presented_frames(&self) -> u64 {
        self.host.presented
    }

    pub fn send_browser_message(&self, message: crate::BrowserMessage) -> io::Result<()> {
        self.controller
            .commands()
            .send(Command::BrowserMessage(message))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "window closed"))
    }

    #[cfg(feature = "devtools-panel")]
    pub fn set_devtools_client(&self, html: String) -> Result<(), crate::CdpError> {
        self.controller
            .commands()
            .send(Command::DevToolsClient(Arc::from(html)))
            .map_err(|_| crate::CdpError::Closed)
    }

    fn refresh_display(&mut self, insets: Option<platform::display::SafeAreaInsets>) {
        let previous = self.host.properties;
        let screen = self
            .host
            .display
            .screen_info()
            .filter(|info| info.valid())
            .unwrap_or(previous.screen);
        let next = DisplayProperties {
            screen,
            safe_area: insets,
        };
        if next != previous {
            self.host.properties = next;
            self.send(Command::DisplayChanged(next));
        }
    }

    fn update_metrics(&mut self, metrics: WindowMetrics, resized: bool) {
        let size = metrics.pixels;
        let viewport = Viewport {
            width: size.width,
            height: size.height,
            scale: size.scale,
            ..self.host.viewport
        };
        if let Some((x_dip, y_dip)) = metrics.origin_dip {
            self.send(Command::WidgetScreenOrigin {
                x_dip,
                y_dip,
                scale: size.scale,
            });
        }
        if resized {
            self.host.viewport = viewport;
            self.host.controls.clear_caption();
            if viewport.valid() {
                self.send(Command::Resize(ResizeRequest::new(
                    viewport,
                    Instant::now(),
                )));
            }
        }
    }

    fn send(&self, command: Command) {
        let changes_browser_ui = matches!(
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
        ) || matches!(&command, Command::Input(InputEvent::Mouse(event))
        if event.r#type == MouseEventType::kDown && {
            let v = self.host.viewport;
            let y = event.position.y - f64::from(v.toolbar_top()) / v.scale;
            y >= 0. && y < v.toolbar_dip()
        }) || matches!(&command, Command::Input(InputEvent::Key(event)) if event.key == "Enter");
        if changes_browser_ui {
            self.host.controls.clear_caption();
        }
        Self::enqueue(self.controller.commands(), command);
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
            let address = match crate::normalize_address(&raw) {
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

    fn user_event(&mut self, window: &dyn PlatformWindow, event: Event) -> WindowAction {
        match event {
            Event::StartSystemDrag(start) => window.start_drag(start),
            Event::CloseWindow => return WindowAction::Close,
            Event::FrameReady => {}
            Event::WindowDragRegions {
                viewport,
                frame_sequence,
                regions,
            } => {
                // Hit regions describe a presented frame at the current geometry.
                if viewport == self.host.viewport && frame_sequence > self.host.drag_frame_sequence
                {
                    self.host.drag_frame_sequence = frame_sequence;
                    self.host.controls.set_caption_regions(regions);
                }
            }
            Event::FrameSwapCompleted(viewport) => {
                self.host.presented += 1;
                if self.host.presented == 1 {
                    println!(
                        "window-swap-completed\t{}x{}\tscale={}",
                        viewport.width, viewport.height, viewport.scale
                    );
                }
            }
            Event::Location(address) => {
                browser_tracing::register_target(1, "Page", &address);
                window.set_title(&format!("Rechrom — {address}"));
                return WindowAction::Location(address);
            }
            Event::CursorChanged(cursor) => window.set_cursor(&cursor),
            Event::TouchTextInput { request, target } => {
                self.host.text_input.prepare_touch(request, target);
            }
            Event::TextInputChanged { state, caret } => {
                let provider = &self.host.text_input;
                let editor = state.as_ref().map(|s| (s.document_token, s.node_id));
                if self.host.editor.is_some() && self.host.editor != editor {
                    provider.cancel_composition();
                }
                self.host.editor = editor;
                // Installing a new editor may synchronously query its caret.
                provider.update_geometry(caret);
                provider.update_state(state);
            }
            Event::BrowserMessage(message) => return WindowAction::Message(message),
            Event::Message(message) => eprintln!("page: {message}"),
            Event::PageError(error) => {
                #[cfg(feature = "cdp")]
                self.controller.report_page_error(&error);
                error.emit_stderr();
            }
            Event::Fatal(FatalError { source, message }) => {
                return WindowAction::Fatal { source, message };
            }
        }
        WindowAction::None
    }

    /// Dispatch on the native UI sequence, preserving input and geometry order.
    pub fn handle_event(
        &mut self,
        window: &dyn PlatformWindow,
        event: WindowEvent<UserEvent>,
    ) -> WindowAction {
        match event {
            WindowEvent::Attached(_) => {
                return WindowAction::Fatal {
                    source: "app",
                    message: "window already attached".into(),
                }
            }
            WindowEvent::Suspended => {
                if !self.host.suspended {
                    self.host.suspended = true;
                    self.send(Command::SetVisible(false));
                    self.send(Command::SetActive(false));
                }
            }
            WindowEvent::Resumed(metrics) => {
                self.update_metrics(metrics, true);
                self.refresh_display(metrics.content_safe_area);
                if self.host.suspended {
                    self.host.suspended = false;
                    self.send(Command::SetVisible(true));
                    self.send(Command::SetActive(self.host.focused));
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
                self.host.focused = active;
                if self.host.suspended {
                    return WindowAction::None;
                }
                if active {
                    self.refresh_display(self.host.properties.safe_area);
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
            WindowEvent::Message(message) => return self.user_event(window, message.0),
            WindowEvent::Error(error) => {
                return WindowAction::Fatal {
                    source: "app",
                    message: error.to_string(),
                }
            }
            WindowEvent::CloseRequested | WindowEvent::Deadline | WindowEvent::Exiting => {
                return WindowAction::Close;
            }
        }
        WindowAction::None
    }

    fn accelerator(&self, event: &KeyEvent) -> bool {
        let key = event.key.as_str();
        let modifiers = event.modifiers;
        #[cfg(feature = "devtools-panel")]
        if key == "F12" {
            if !event.repeat {
                self.send(Command::ToggleDevTools);
            }
            return true;
        }
        if let Some(command) = accelerator(key, modifiers) {
            self.send(command);
            return true;
        }
        false
    }
}

fn accelerator(key: &str, modifiers: EventModifiers) -> Option<Command> {
    let command = modifiers.control || modifiers.meta;
    if command && key.eq_ignore_ascii_case("l") {
        Some(Command::FocusAddress)
    } else if command && key.eq_ignore_ascii_case("r") {
        Some(Command::Reload)
    } else if command && key.eq_ignore_ascii_case("t") {
        Some(Command::NewTab)
    } else if command && key.eq_ignore_ascii_case("w") {
        Some(Command::CloseActiveTab)
    } else if modifiers.control && key == "Tab" {
        Some(Command::CycleTab(if modifiers.shift { -1 } else { 1 }))
    } else if modifiers.alt && key == "ArrowLeft" {
        Some(Command::Back)
    } else if modifiers.alt && key == "ArrowRight" {
        Some(Command::Forward)
    } else {
        None
    }
}
