//! One window composition service. The host places Pages and owns the
//! lifetime of the service. Each producer receives only its own frame sink.
#![allow(non_snake_case)]
mod display;
mod layers;
mod output;
mod scene;
mod scheduler;
mod source;
mod tabs;

use browser::{FrameSignal, RasterFactory};
use display::Message;
use scheduler::Command;
use foundation::begin_frame::BeginFrameSource;
use interaction::input_events::{FrameSubscription, PendingInput};
use std::{
    collections::BTreeMap,
    io,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex, OnceLock, Weak},
};
use source::LogicalBeginFrameSource;

pub use layers::{Handle, Handles};
pub use output::{
    diagnostic_time_ns, memory_diagnostics_enabled, CONTENT_TRACE_TARGET, TOOLBAR_TRACE_TARGET,
    CapturedSurface, CopyOutputResult, CopyOutputTarget, DisplayClient, DisplayTarget, FrameMailbox,
    MemoryOutput, Screencast, WindowFrame,
};
pub use scene::*;
pub use source::{BeginFrame, OrderedBeginFrameSource, WindowFrameSources};
pub use viz::{adapter::SurfaceId, BeginFrameId, DisplaySchedulerEngine, FrameTiming, IDisplaySchedulerEngine, PendingSwapParams};
pub type WindowScheduler = Box<dyn IDisplaySchedulerEngine<BeginFrame> + Send>;
type Client = Arc<dyn DisplayClient>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayExecutor {
    #[default]
    DedicatedThread,
    CompositorThread,
}

#[derive(Clone, Copy, Debug)]
pub struct DisplayConfig {
    pub raster: RasterFactory,
    pub display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
    pub display_executor: DisplayExecutor,
    pub capture_frames: bool,
    pub max_saved_frames: usize,
}

impl DisplayConfig {
    pub fn new(
        target: &DisplayTarget,
        raster: RasterFactory,
        display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
        max_saved_frames: usize,
    ) -> Self {
        Self {
            display_executor: if std::env::var_os("RUST_AI_DISPLAY_WITH_COMPOSITOR").is_some() {
                DisplayExecutor::CompositorThread
            } else {
                DisplayExecutor::DedicatedThread
            },
            capture_frames: matches!(target, DisplayTarget::Offscreen(_))
                || std::env::var_os("RECHROM_CAPTURE_FRAMES").is_some(),
            display,
            raster,
            max_saved_frames,
        }
    }
}

#[cfg(test)]
impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            display_executor: DisplayExecutor::DedicatedThread,
            capture_frames: false,
            display: browser::DisplayEngines::new,
            raster: browser::default_raster,
            max_saved_frames: 0,
        }
    }
}

type Routes = Arc<Mutex<BTreeMap<Document, Weak<PageFrameSink>>>>;

pub struct WindowCompositor {
    sender: mpsc::Sender<Command>,
    source: Arc<LogicalBeginFrameSource>,
    routes: Routes,
}

impl WindowCompositor {
    pub fn new(
        initialize: platform::ThreadInitializer,
        fonts: platform::font::FontRenderSettings,
        raster: browser::MemoryAllocator,
        config: DisplayConfig,
        mut scheduler: WindowScheduler,
        target: DisplayTarget,
        client: Arc<dyn DisplayClient>,
        sources: WindowFrameSources,
    ) -> io::Result<Self> {
        let WindowFrameSources { compositor, display: source } = sources;
        let routes = Routes::default();
        let pages = routes.clone();
        compositor.SetClient(Arc::new(move |frame| {
            // Snapshot before posting. Every visible Page observes the same
            // pulse before the display scheduler computes pending surfaces.
            let visible: Vec<_> = pages.lock().unwrap().values().filter_map(Weak::upgrade)
                .filter(|sink| sink.visible()).collect();
            for sink in visible {
                sink.begin_frame(frame);
            }
        }))?;
        let (sender, receiver) = mpsc::channel();
        let ticks = sender.clone();
        source.SetClient(Arc::new(move |frame| {
            let _ = ticks.send(Command::Tick(frame));
        }))?;
        let reply = sender.clone();
        std::thread::Builder::new()
            .name("window-presentation".into())
            .stack_size(browser_renderer::stack::RENDER)
            .spawn(move || {
                initialize();
                let _scope = browser_tracing::scope(browser_tracing::Context {
                    target_id: CONTENT_TRACE_TARGET,
                    ..Default::default()
                });
                if let Err(error) = scheduler::run(
                    initialize, fonts, raster, config, scheduler.as_mut(),
                    target, client.clone(), source, receiver, reply,
                ) {
                    client.fatal("window-presentation", error);
                }
            })?;
        Ok(Self { sender, source: compositor, routes })
    }

    /// A new Page stays hidden until the host publishes its placement.
    pub fn attach(&self, document: Document, deliver: impl Fn(BeginFrame) + Send + Sync + 'static) -> Arc<PageFrameSink> {
        let sink = Arc::new(PageFrameSink {
            document,
            deliver: Box::new(deliver),
            sender: self.sender.clone(),
            source: self.source.clone(),
            routes: self.routes.clone(),
            visible: AtomicBool::new(false),
            subscription: Arc::default(),
            animate: OnceLock::new(),
        });
        self.routes.lock().unwrap().insert(document, Arc::downgrade(&sink));
        sink
    }

    pub fn dispatch_queued(&self, frame: BeginFrame) {
        self.source.dispatch_queued(frame);
    }

    pub fn update_display(&self, screen: platform::display::ScreenInfo) {
        self.source.update_display(screen);
    }

    pub fn set_scene(&self, scene: Scene) {
        let _ = self.sender.send(Command::Display(Message::Scene(scene)));
    }

    pub fn set_visible(&self, visible: bool) {
        if !visible {
            self.source.set_paused(true);
        }
        let _ = self.sender.send(Command::Display(Message::Visibility(visible)));
        if visible {
            self.source.set_paused(false);
        }
    }

    pub fn redraw(&self) {
        let _ = self.sender.send(Command::Display(Message::Redraw));
    }

    /// Register the copy before the caller advances its Page producers.
    pub fn copy_output(
        &self,
        expected_viewport: Viewport,
        target: CopyOutputTarget,
        fresh_documents: Vec<Document>,
        reply: mpsc::Sender<Result<CopyOutputResult, String>>,
    ) -> io::Result<()> {
        self.sender.send(Command::Display(Message::CopyOutput {
            expected_viewport, target, fresh_documents, reply,
        })).map_err(|_| io::Error::other("Display stopped"))
    }
}

impl Drop for WindowCompositor {
    fn drop(&mut self) {
        // A producer can outlive the window while finishing a document turn.
        let _ = self.sender.send(Command::Stop);
    }
}

pub struct PageFrameSink {
    document: Document,
    visible: AtomicBool,
    subscription: Arc<FrameSubscription>,
    deliver: Box<dyn Fn(BeginFrame) + Send + Sync>,
    source: Arc<LogicalBeginFrameSource>,
    routes: Routes,
    animate: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    sender: mpsc::Sender<Command>,
}

impl PageFrameSink {
    pub fn document(&self) -> Document {
        self.document
    }

    pub fn visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    pub fn set_visible(&self, visible: bool) -> bool {
        self.visible.swap(visible, Ordering::AcqRel) != visible
    }

    pub fn detach(&self) {
        self.visible.store(false, Ordering::Release);
        let mut routes = self.routes.lock().unwrap();
        if routes.get(&self.document).is_some_and(|sink| std::ptr::eq(sink.as_ptr(), self)) {
            routes.remove(&self.document);
        }
    }

    pub fn bind_animation(&self, animate: Option<Arc<dyn Fn() + Send + Sync>>) {
        if let Some(animate) = animate {
            assert!(self.animate.set(animate).is_ok(), "Page animator already bound");
        }
    }

    pub fn admit_input(&self) -> PendingInput {
        self.subscription.admit()
    }

    pub fn subscribe(&self, active: bool) {
        self.subscription.subscribe(active);
    }

    pub fn request_impl_frame(&self) {
        self.source.request_begin_frame();
    }

    fn begin_frame(&self, frame: BeginFrame) {
        // CompositorFrameSinkSupport::OnBeginFrame records expected damage
        // before the widget can submit or acknowledge this pulse.
        if self.subscription.expected() {
            let _ = self.sender.send(Command::SurfaceDamageExpected {
                document: self.document,
                frame_id: BeginFrameId { source_id: frame.source_id, sequence_number: frame.sequence_number },
            });
        }
        (self.deliver)(frame);
    }

    pub fn signal(&self, signal: FrameSignal) {
        let _ = self.sender.send(Command::Signal { document: self.document, signal });
    }

    pub fn submit(&self, submitted: PageFrame) -> io::Result<()> {
        if submitted.provenance.document != self.document {
            submitted.ReclaimAll();
            return Err(io::Error::other("frame belongs to another Page"));
        }
        if let Err(mpsc::SendError(Command::Display(Message::Prepare { submitted }))) =
            self.sender.send(Command::Display(Message::Prepare { submitted }))
        {
            submitted.ReclaimAll();
            return Err(io::Error::other("window display stopped"));
        }
        Ok(())
    }
}

// ProxyMain::SetNeedsAnimate (proxy_main.cc:715-723) after attachment.
// Impl-only input requests the physical source without scheduling Blink.
impl BeginFrameSource for PageFrameSink {
    fn request_begin_frame(&self) {
        match self.animate.get() {
            Some(animate) => animate(),
            None => self.request_impl_frame(),
        }
    }

    fn set_display(&self, id: u32) {
        self.source.set_display(id);
    }
}
