//! Window commands, Page events and output. The inbox preserves input,
//! display and document ordering across independent producers.
use super::{page, page_presentation::Document};
use crate::controller::begin_frame_source::BeginFrame;
use interaction::input_events::{InputEvent, TouchArbitrationChange};
use std::{
    io,
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};

use super::viewport::{ResizeRequest, Viewport};
use platform::display::DisplayProperties;

pub(crate) fn memory_diagnostics_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RECHROM_MEMORY_DIAGNOSTICS").is_some())
}
pub(crate) fn diagnostic_time_ns() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}
/// Immutable RGBA readback used by screenshots and diagnostics. Presentation
/// has already completed before this value is created; it carries no renderer,
/// raster-engine or drawing-library capability.
pub struct CapturedSurface {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CapturedSurface {
    pub fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> io::Result<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|length| length.checked_mul(4))
            .ok_or_else(|| io::Error::other("captured surface dimensions overflow"))?;
        if pixels.len() != expected {
            return Err(io::Error::other(
                "captured surface pixels do not match its dimensions",
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

pub struct WindowFrame {
    pub(crate) provenance: Option<crate::controller::page_presentation::FrameProvenance>,
    pub viewport: Viewport,
    pub toolbar: CapturedSurface,
    pub content: CapturedSurface,
}
pub type FrameMailbox = Arc<Mutex<Option<WindowFrame>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOutputTarget {
    Page,
    Toolbar,
    /// The completed BrowserView display root, including browser-owned
    /// backdrops and every embedded child Surface.
    Root,
}

#[derive(Debug)]
pub struct CopyOutputResult {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
    pub(crate) provenance: Option<crate::controller::page_presentation::FrameProvenance>,
}
#[derive(Debug)]
pub struct FatalError {
    pub source: &'static str,
    pub message: String,
}
impl FatalError {
    pub fn new(source: &'static str, error: impl std::fmt::Display) -> Self {
        Self {
            source,
            message: error.to_string(),
        }
    }
}
#[derive(Debug)]
pub enum UserEvent {
    StartSystemDrag(platform::host::drag::Start),
    CloseWindow,
    FrameReady,
    WindowDragRegions {
        viewport: Viewport,
        frame_sequence: u64,
        regions: Vec<crate::controller::browser_ui::DragRegion>,
    },
    /// Native swap completion. This acknowledges ownership transfer to the
    /// platform compositor; it is not physical display feedback.
    FrameSwapCompleted(Viewport),
    Location(String),
    Message(String),
    BrowserMessage(crate::BrowserMessage),
    Fatal(FatalError),
    PageError(crate::controller::page_error::PageError),
    CursorChanged(interaction::output::Cursor),
    TouchTextInput {
        request: u32,
        target: platform::text_input::TextInputTarget,
    },
    TextInputChanged {
        caret: Option<platform::text_input::CaretRect>,
        state: Option<platform::text_input::TextInputState>,
    },
}

#[derive(Clone)]
pub enum Command {
    #[cfg(feature = "devtools-panel")]
    ToggleDevTools,
    #[cfg(feature = "devtools-panel")]
    DevToolsClient(Arc<str>),
    BrowserMessage(crate::BrowserMessage),
    Page(crate::mount::Request),
    #[cfg(feature = "cdp")]
    ForTab(u64, Box<Command>),
    Navigate(String),
    Resize(ResizeRequest),
    DisplayChanged(DisplayProperties),
    ViewportInsetBottom(u32),
    WidgetScreenOrigin {
        x_dip: i32,
        y_dip: i32,
        scale: f64,
    },
    Redraw,
    TargetDrag(platform::host::drag::Target),
    Input(InputEvent),
    TouchArbitrationChanged(TouchArbitrationChange),
    Wheel(platform::host::wheel::WheelSample),
    QueuedInput {
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    },
    FocusAddress,
    SetActive(bool),
    SetVisible(bool),
    Reload,
    #[cfg(feature = "cdp")]
    Pick(std::sync::Weak<crate::inspection::dom::Picker>),
    #[cfg(feature = "cdp")]
    Highlight(Option<crate::inspection::dom::Highlight>),
    #[cfg(feature = "cdp")]
    Inspect {
        command: crate::inspection::DocumentCommand,
        reply: mpsc::Sender<Result<crate::controller::devtools_host::DocumentReply, String>>,
    },
    /// DevTools Page.addScriptToEvaluateOnNewDocument runImmediately: run
    /// `source` in every frame of the active Page.
    EvaluateInAllFrames {
        source: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// DevTools DOM.setFileInputFiles on the active Page.
    #[cfg(feature = "cdp")]
    SetFileInputFiles {
        request: crate::inspection::FileInputFiles,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Viz CopyOutputRequest equivalent for the last completed display frame.
    /// The browser host only routes the request; Display owns the render target
    /// and performs the RGBA readback on its presentation sequence.
    CopyOutput {
        expected_viewport: Viewport,
        target: CopyOutputTarget,
        reply: mpsc::Sender<Result<CopyOutputResult, String>>,
    },
    NewTab,
    CloseActiveTab,
    CycleTab(isize),
    Back,
    SystemBack,
    Forward,
    Stop,
    BeginFrame(BeginFrame),
}

pub(super) enum Message {
    Window(Command),
    Page(Document, page::Event),
}

/// One ordered stream for window commands and Page events. A resize can
/// consume the next message only when that message is another compatible
/// resize. The first other message stays ahead of timers and later arrivals.
pub(super) struct Inbox {
    receiver: mpsc::Receiver<Message>,
    pending: Option<Message>,
}

impl Inbox {
    fn new(receiver: mpsc::Receiver<Message>) -> Self {
        Self {
            receiver,
            pending: None,
        }
    }

    pub fn connect(
        commands: mpsc::Receiver<Command>,
        initialize: platform::ThreadInitializer,
    ) -> io::Result<(Self, page::EventSink)> {
        let (messages, inbox) = mpsc::channel();
        let pages = messages.clone();
        let events = Arc::new(move |document, event| {
            let _ = pages.send(Message::Page(document, event));
        });
        // Chromium starts the IO thread at kPresentation because its IPCs
        // gate display work (browser_task_executor.cc:300-303).
        std::thread::Builder::new()
            .name("browser-host-input".into())
            .spawn(move || {
                initialize();
                while let Ok(command) = commands.recv() {
                    let stop = matches!(command, Command::Stop);
                    if messages.send(Message::Window(command)).is_err() || stop {
                        break;
                    }
                }
            })?;
        Ok((Self::new(inbox), events))
    }

    pub fn recv(&mut self, deadline: Option<Instant>) -> Result<Message, mpsc::RecvTimeoutError> {
        let first = match (self.pending.take(), deadline) {
            (Some(message), _) => message,
            (None, Some(deadline)) => self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))?,
            (None, None) => self.receiver.recv()?,
        };
        let Message::Window(Command::Resize(mut resize)) = first else {
            return Ok(first);
        };
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Window(Command::Resize(next))
                    if !resize.viewport.valid() || next.viewport.valid() =>
                {
                    resize.merge(next);
                }
                other => {
                    self.pending = Some(other);
                    break;
                }
            }
        }
        Ok(Message::Window(Command::Resize(resize)))
    }
}

pub(super) fn trace_resize(
    resize: &ResizeRequest,
) -> (browser_tracing::ScopeGuard, browser_tracing::Span) {
    let scope = browser_tracing::scope(browser_tracing::Context {
        target_id: super::page::CONTENT_TRACE_TARGET,
        task_id: resize.trace_id(),
        ..Default::default()
    });
    browser_tracing::interval(
        "resize",
        "ResizeHostQueue",
        resize.queued_at,
        Instant::now(),
        &[("samples", resize.samples as f64)],
    );
    let mut trace = browser_tracing::span("resize", "Host.Resize");
    trace.set("samples", resize.samples as f64);
    trace.set("width", resize.viewport.width as f64);
    trace.set("height", resize.viewport.height as f64);
    trace.set("device_scale", resize.viewport.scale);
    (scope, trace)
}

/// Keep the platform observation time and identity through normalization
/// and dispatch, including replay into the frame-aligned input queue.
pub(super) fn trace_wheel(
    sample: &platform::host::wheel::WheelSample,
) -> Option<browser_tracing::ScopeGuard> {
    if !browser_tracing::enabled() {
        return None;
    }
    let scope = browser_tracing::scope(browser_tracing::Context {
        target_id: super::page::CONTENT_TRACE_TARGET,
        input_id: browser_tracing::instant_id(sample.observed_at),
        ..Default::default()
    });
    let native = sample.native.as_ref();
    let dx = ("delta_x", sample.delta.x);
    let dy = ("delta_y", sample.delta.y);
    let phase = ("phase", native.map_or(0.0, |event| event.phase as f64));
    let momentum = (
        "momentum_phase",
        native.map_or(0.0, |event| event.momentum_phase as f64),
    );
    browser_tracing::instant_at(
        "input",
        "WheelSample",
        sample.observed_at,
        &[
            dx,
            dy,
            phase,
            momentum,
            ("position_x", sample.position.x),
            ("position_y", sample.position.y),
            ("scale_factor", sample.scale),
            ("precise", sample.precise as u8 as f64),
        ],
    );
    browser_tracing::instant("input", "WheelDispatched", &[dx, dy, phase, momentum]);
    Some(scope)
}

#[derive(Clone)]
pub struct Output {
    pub mailbox: FrameMailbox,
    pub notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
}
impl Output {
    pub(crate) fn new(notify: impl Fn(UserEvent) + Send + Sync + 'static) -> Self {
        Self {
            mailbox: Arc::default(),
            notify: Arc::new(notify),
        }
    }

    pub(crate) fn publish(&self, frame: WindowFrame) {
        let mut trace = browser_tracing::span("present", "Display.PublishReadback");
        let waiting = Instant::now();
        let mut mailbox = self.mailbox.lock().unwrap();
        trace.set("lock_wait_ms", waiting.elapsed().as_secs_f64() * 1000.0);
        let wake = mailbox.is_none();
        *mailbox = Some(frame);
        drop(mailbox);
        if wake {
            (self.notify)(UserEvent::FrameReady);
        }
    }
    pub(super) fn message(&self, error: impl std::fmt::Display) {
        (self.notify)(UserEvent::Message(error.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, Inbox, Message, ResizeRequest, Viewport};
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn host_coalesces_only_adjacent_resize_samples() {
        let (sender, receiver) = mpsc::channel();
        let mut inbox = Inbox::new(receiver);
        let queued_at = Instant::now();
        let request = |width, offset| {
            ResizeRequest::new(
                Viewport {
                    toolbar_height: 0,
                    toolbar_at_bottom: false,
                    width,
                    height: 700,
                    scale: 1.0,
                },
                queued_at + Duration::from_millis(offset),
            )
        };
        sender
            .send(Message::Window(Command::Resize(request(900, 0))))
            .unwrap();
        sender
            .send(Message::Window(Command::Resize(request(901, 1))))
            .unwrap();
        sender
            .send(Message::Window(Command::Resize(request(902, 2))))
            .unwrap();
        sender.send(Message::Window(Command::Redraw)).unwrap();
        sender
            .send(Message::Window(Command::Resize(request(903, 3))))
            .unwrap();

        let merged = inbox.recv(None).unwrap();
        let Message::Window(Command::Resize(merged)) = merged else {
            panic!("resize must remain a resize");
        };
        assert_eq!(merged.viewport.width, 902);
        assert_eq!(merged.root_viewport.width, 902);
        assert_eq!(merged.queued_at, queued_at);
        assert_eq!(merged.samples, 3);
        assert!(matches!(
            inbox.recv(Some(Instant::now())).unwrap(),
            Message::Window(Command::Redraw)
        ));

        // The resize after Redraw remains queued.  Coalescing cannot move a
        // visual-properties update across an observable host message.
        let Message::Window(Command::Resize(next)) = inbox.recv(None).unwrap() else {
            panic!("resize after ordering boundary must remain queued");
        };
        assert_eq!(next.viewport.width, 903);
        assert_eq!(next.samples, 1);
    }

    #[test]
    fn display_binding_remains_an_ordering_boundary_for_duplicate_resize() {
        let (sender, receiver) = mpsc::channel();
        let mut inbox = Inbox::new(receiver);
        let viewport = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 900,
            height: 700,
            scale: 2.0,
        };
        let request = ResizeRequest::new(viewport, Instant::now());
        sender
            .send(Message::Window(Command::Resize(request)))
            .unwrap();
        sender
            .send(Message::Window(Command::DisplayChanged(
                viewport.virtual_display(),
            )))
            .unwrap();
        sender
            .send(Message::Window(Command::Resize(request)))
            .unwrap();

        let resize = inbox.recv(None).unwrap();
        assert!(matches!(resize, Message::Window(Command::Resize(_))));
        assert!(matches!(
            inbox.recv(None).unwrap(),
            Message::Window(Command::DisplayChanged(_))
        ));
        assert!(matches!(
            inbox.recv(None).unwrap(),
            Message::Window(Command::Resize(_))
        ));
    }
}
