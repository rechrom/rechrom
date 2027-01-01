//! Bind a DevTools session to one live tab. Inputs, navigation and readback
//! return through the window's queue. Document work runs on the Page owner.
#![allow(non_snake_case)]

mod capture;
mod input;
mod page;
mod tracing;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(not(target_arch = "wasm32"))]
use devtools_backend as inspection;
#[cfg(target_arch = "wasm32")]
use web::{self as inspection, document, network, runtime};
#[cfg(not(target_arch = "wasm32"))]
mod document;
#[cfg(not(target_arch = "wasm32"))]
mod network;
#[cfg(not(target_arch = "wasm32"))]
mod runtime;

#[cfg(target_arch = "wasm32")]
use browser_inspection::capture::Frame;
#[cfg(not(target_arch = "wasm32"))]
pub use inspection::capture_frame;
pub use inspection::dom::{Highlight, Pick, Picker};
use inspection::TargetAction;
#[cfg(not(target_arch = "wasm32"))]
pub use inspection::{CDPBackend, CDPBackend as InspectionHost, SamplingProfilerHandler};
pub use inspection::{
    CdpChannel, CdpError, CdpEvent, CdpTarget, FileInputFiles, FrameInfo, Inspector, TargetInfo,
};
#[cfg(not(target_arch = "wasm32"))]
use inspection::{Frame, Target};
pub use page::{console, resource_observer, DocumentTools, Inspection};
#[cfg(target_arch = "wasm32")]
pub use web::InspectionHost;

use std::{
    sync::{mpsc, Arc, Mutex, Weak},
    time::Instant,
};
use window_compositor::{
    CopyOutputResult, CopyOutputTarget, FrameMailbox, Viewport, CONTENT_TRACE_TARGET,
    TOOLBAR_TRACE_TARGET,
};

type Reply<T> = mpsc::Sender<Result<T, String>>;
type Post = Arc<dyn Fn(u64, Command) -> Result<(), &'static str> + Send + Sync>;

/// The tab ID travels separately so the window can reject stale commands
/// before dispatching them through its normal input and navigation paths.
pub enum Command {
    Navigate(String),
    Reload,
    Resize(Viewport, Instant),
    Pick(Weak<Picker>),
    Highlight(Option<Highlight>),
    Input(interaction::input_events::InputEvent, Instant),
    Wheel(platform::host::wheel::WheelSample),
    Inspect(Inspection),
    CopyOutput {
        expected_viewport: Viewport,
        target: CopyOutputTarget,
        reply: Reply<CopyOutputResult>,
    },
}

struct ActiveTarget {
    factory: Option<fn() -> InspectionHost>,
    info: Arc<TargetInfo>,
    inspector: std::sync::Weak<Inspector>,
}

/// A window-scoped attachment point. Does not own window shutdown or a socket.
#[derive(Clone)]
pub struct InspectedWindow {
    post: Post,
    target: Arc<Mutex<ActiveTarget>>,
    viewport: Arc<Mutex<Viewport>>,
    mailbox: Option<FrameMailbox>,
    #[cfg(not(target_arch = "wasm32"))]
    profiler: Option<SamplingProfilerHandler>,
}

impl InspectedWindow {
    pub fn new(
        post: impl Fn(u64, Command) -> Result<(), &'static str> + Send + Sync + 'static,
        viewport: Viewport,
        mailbox: Option<FrameMailbox>,
        info: TargetInfo,
        inspector: &Arc<Inspector>,
        toolbar: bool,
    ) -> Self {
        browser_tracing::register_target(CONTENT_TRACE_TARGET, "Page", &info.url);
        if toolbar {
            browser_tracing::register_target(
                TOOLBAR_TRACE_TARGET,
                "Browser toolbar",
                "browser://toolbar",
            );
        }
        Self {
            post: Arc::new(post),
            mailbox,
            viewport: Arc::new(Mutex::new(viewport)),
            #[cfg(not(target_arch = "wasm32"))]
            profiler: None,
            target: Arc::new(Mutex::new(ActiveTarget {
                #[cfg(not(target_arch = "wasm32"))]
                factory: Some(InspectionHost::default),
                #[cfg(target_arch = "wasm32")]
                factory: None,
                info: Arc::new(info),
                inspector: Arc::downgrade(inspector),
            })),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_sampling_profiler(mut self, handler: SamplingProfilerHandler) -> Self {
        self.profiler = Some(handler);
        self
    }

    pub fn update(&self, id: u64, title: &str, url: &str, inspector: &Arc<Inspector>) {
        let mut target = self.target.lock().unwrap();
        if target.info.id != id {
            Arc::make_mut(&mut target.info).id = id;
            target.inspector = Arc::downgrade(inspector);
        }
        if target.info.title != title {
            title.clone_into(&mut Arc::make_mut(&mut target.info).title);
        }
        if target.info.url != url {
            url.clone_into(&mut Arc::make_mut(&mut target.info).url);
        }
    }

    pub fn page_error(&self, error: serde_json::Value) {
        if let Some(inspector) = self.target.lock().unwrap().inspector.upgrade() {
            inspector.report_page_error(error);
        }
    }

    pub fn active_target(&self) -> Result<TargetInfo, CdpError> {
        let target = self.target.lock().unwrap();
        if target.inspector.strong_count() == 0 {
            return Err(CdpError::Closed);
        }
        Ok(target.info.as_ref().clone())
    }

    /// Change the factory for future connections. Live sessions keep their
    /// own operations and target. Never call a factory under the window lock.
    pub fn set_cdp_backend(&self, factory: Option<fn() -> InspectionHost>) {
        self.target.lock().unwrap().factory = factory;
    }

    pub fn has_cdp_backend(&self) -> bool {
        self.target.lock().unwrap().factory.is_some()
    }

    pub fn get_cdp(
        &self,
        target: CdpTarget,
        on_event: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError> {
        let (page, inspector, factory) = {
            let active = self.target.lock().unwrap();
            if active.inspector.strong_count() == 0 {
                return Err(CdpError::Closed);
            }
            (
                active.info.clone(),
                active.inspector.clone(),
                active.factory.ok_or(CdpError::NotReady)?,
            )
        };
        let target = match target {
            CdpTarget::ActiveTab => CdpTarget::Id(page.id),
            CdpTarget::Id(id) if id != page.id => return Err(CdpError::UnknownTarget),
            target => target,
        };
        let commands = TabTarget {
            window: self.clone(),
            tab: page.id,
        };
        let backend = factory();
        #[cfg(not(target_arch = "wasm32"))]
        let backend = backend.with_target(commands);
        let active = self.target.clone();
        backend.attach(
            #[cfg(target_arch = "wasm32")]
            commands,
            target,
            inspector,
            move || {
                let current = active.lock().unwrap();
                (current.info.id == page.id).then(|| current.info.clone())
            },
            on_event,
        )
    }
}

/// Bound to the tab at attachment. The window checks the ID again when dequeuing.
struct TabTarget {
    window: InspectedWindow,
    tab: u64,
}

impl TabTarget {
    fn parse_origin(&self, url: &str) -> Option<String> {
        url::Url::parse(url)
            .ok()
            .map(|u| u.origin().ascii_serialization())
    }

    fn dispatch(&self, action: TargetAction) -> Result<(), String> {
        use TargetAction::*;
        let command = match action {
            Reload => Command::Reload,
            Navigate(url) => Command::Navigate(url),
            Pick(picker) => Command::Pick(picker),
            Highlight(overlay) => Command::Highlight(overlay),
            Device(metrics) => {
                let mut viewport = self.window.viewport.lock().unwrap();
                let mut next = Viewport::for_content(
                    metrics.width,
                    metrics.height,
                    metrics.device_scale_factor,
                    viewport.toolbar_height,
                );
                next.toolbar_at_bottom = viewport.toolbar_at_bottom;
                if !next.valid() {
                    return Err("device viewport exceeds render target limits".into());
                }
                self.send(Command::Resize(next, Instant::now()))?;
                *viewport = next;
                return Ok(());
            }
            Wheel(v) => return self.wheel(v),
            Mouse(v) => return self.mouse(v),
            Touch(v) => return self.touch(v),
            Key(v) => return self.key(v),
            Text(v) => return self.text(v),
            Composition(v) => return self.composition(v),
            AllFrames(source) => return self.evaluate(source),
            Files(files) => return self.files(files),
        };
        self.send(command).map_err(str::to_owned)
    }

    fn send(&self, command: Command) -> Result<(), &'static str> {
        if self.window.target.lock().unwrap().info.id != self.tab {
            return Err("Target is not active");
        }
        (self.window.post)(self.tab, command)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Target for TabTarget {
    fn apply(&self, action: TargetAction) -> Result<(), String> {
        self.dispatch(action)
    }

    fn origin(&self, url: &str) -> Option<String> {
        self.parse_origin(url)
    }

    fn inspect(&self, command: inspection::DocumentCommand) -> Result<serde_json::Value, String> {
        self.document(command)
    }

    fn readback(&self, surface: inspection::ScreenshotTarget) -> Result<inspection::Screenshot, String> {
        self.read_frame(surface).map(inspection::Screenshot::Frame)
    }

    fn tracing(&self) -> Option<Arc<dyn inspection::TraceBackend>> {
        Some(Arc::new(tracing::Tracing(CONTENT_TRACE_TARGET)))
    }

    #[cfg(feature = "cdp-diagnostics")]
    fn reports(&self) -> Option<inspection::ReportHandler> {
        Some(tracing::report)
    }

    fn profiler(&self) -> Option<SamplingProfilerHandler> {
        self.window.profiler.clone()
    }

    fn supports_screencast(&self) -> bool {
        self.window.mailbox.is_none()
    }
}
