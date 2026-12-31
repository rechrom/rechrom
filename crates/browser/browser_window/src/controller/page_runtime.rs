//! One independent Page domain. Document tasks and Page rendering execute only
//! on its document owner. Frame delivery merely enqueues rendering opportunities;
//! move-only CompositorFrames cross into the window-owned Viz domain.
use foundation::StableSort;
use browser_renderer::{BrowserRenderer, Next, TaskRunner};
use ::web_contents::{HistoryEntry, PageStatus};
use crate::controller::{
    begin_frame_source::BeginFrame,
    chrome::web_contents,
    engine::{PageInsets, ResizeRequest, Viewport},
    page_dom::{control_id, find_id},
    page_error::{error_kind, panic_error, ConsoleMessage, PageError},
    page_presentation::{
        ContentFrameProvenance, Document, FrameProvenance, PageFrame, ResizeProvenance,
    },
    window_runtime,
};
use browser::page::{
    FindScrollTargetRequest, CompositorWheelResult, PageChildCompositorFrame,
    PageReturnedResource,
};
use browser::page::{Page, WebViewClient, WebLocalFrameClient};
#[cfg(feature = "cdp")]
use crate::controller::devtools_host::document::DocumentTools;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use foundation::begin_frame::BeginFrameSource;
use interaction::input_events::web::GestureTouchActionFilterHandle;
use interaction::input_events::{
    router::{
        FlingControllerOutput, GeneratedFlingEvent, DebounceEffect, ForwardedGesture,
        GestureEventAck, GestureEventQueue,
    },
    web::{WebMouseWheelEvent, InputEventResultSource, InputEventResultState},
};
use interaction::input_events::*;
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    io,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

// The trace context of ordinary WebContents, independent of a tab's PageId.
pub(crate) const CONTENT_TRACE_TARGET: u64 = 1;

pub(crate) type FrameRoutes = Arc<Mutex<BTreeMap<Document, Arc<FrameRoute>>>>;

mod input_frame;
use input_frame::{lift_time, FrameSubscription, FrameWait, HostPanFrame, PendingInput};

pub(crate) struct FrameRoute {
    sender: TaskRunner<ImplCommand>,
    visible: Arc<AtomicBool>,
    document: Document,
    /// CompositorFrameSinkSupport::client_needs_begin_frame_: the impl
    /// LayerTreeFrameSink's SetNeedsBeginFrame, written by the Page's impl
    /// thread after each turn.
    subscription: Arc<FrameSubscription>,
    /// The window-owned Viz sequence (SurfaceManager / DisplayDamageTracker).
    frames: mpsc::Sender<window_runtime::Command>,
}

impl FrameRoute {
    pub(crate) fn visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    /// CVDisplayLinkMac posts the frame directly to the compositor task
    /// runner. The impl mailbox is that runner's sequenced ingress here; an
    /// extra hop through cc's worker executor introduces a second queue and can
    /// leave a requested BeginMainFrame behind self-posted deadline work.
    ///
    /// This is also CompositorFrameSinkSupport::OnBeginFrame: a client that
    /// needs BeginFrames gets the frame and Viz records that its surface now
    /// owes damage or an ack for it (SurfaceManager::SurfaceDamageExpected ->
    /// DisplayDamageTracker::OnSurfaceDamageExpected,
    /// display_damage_tracker.cc:249-271). The compositor phase of the
    /// ordered source runs before the display phase, so Viz learns the
    /// expectation before its DisplayScheduler::OnBeginFrame computes
    /// HasPendingSurfaces for the same BeginFrame.
    pub(crate) fn begin_frame(&self, frame: BeginFrame) {
        if self.subscription.expected() {
            let _ = self
                .frames
                .send(window_runtime::Command::SurfaceDamageExpected {
                    document: self.document,
                    frame_id: viz::BeginFrameId {
                        source_id: frame.source_id,
                        sequence_number: frame.sequence_number,
                    },
                });
        }
        let _ = self.sender.send(ImplCommand::Tick(frame));
    }
}
#[derive(Clone)]
pub(crate) enum Event {
    SurfaceChanged(crate::controller::page_presentation::SurfaceUpdate),
    Selection(crate::controller::touch_selection::Handles),
    TopFixedColor(Option<u32>),
    Favicon(Option<image_resource::ImmutableImageBitmap>),
    LoadProgress(u8),
    Status {
        url: String,
        title: String,
        loading: bool,
    },
    HistoryCommitted {
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    },
    ChildHistoryCommitted {
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    },
    HistoryStateUpdated(Arc<navigation_history::HistoryItemSnapshot>),
    NavigationPrepared {
        token: u64,
    },
    HistoryNavigation(i32),
    Navigate(browser::page::NavigationRequest),
    AuxiliaryNavigationTarget(browser::page::AuxiliaryNavigationTargetRequest),
    DropNavigate(browser::page::DropNavigationRequest),
    StartSystemDrag(platform::host::drag::Start),
    Chrome(crate::controller::chrome::controls::Action),
    WebContents(Document, web_contents::Command),
    BrowserMessage(crate::BrowserMessage),
    #[cfg(feature = "devtools-panel")]
    DevToolsReply { request: u64, ready: bool },
    ValidationMessage(browser::page::ValidationMessageUpdate),
    ValidationMessageVisibility(browser::page::ValidationMessageVisibility),
    /// WebViewImpl::OpenPagePopup for an InternalPopupMenu: the host shows
    /// the select's popup Page.
    OpenPopupMenu(Arc<interaction::embedder::popup::PopupMenuRequest>),
    /// WebViewImpl::ClosePagePopup / CancelPagePopup from the content Page.
    ClosePopupMenu {
        document: u128,
        select: u64,
    },
    ValidationBubbleSize {
        width: f64,
        height: f64,
    },
    CursorChanged(interaction::output::Cursor),
    ControlActivated {
        target: Option<String>,
    },
    EventHandlerChrome(browser::page::EventHandlerChromeEffect),
    CaptureMouseEventsToWidget(bool),
    Autoscroll(interaction::embedder::event_handler::AutoscrollHostEffect),
    TouchDisposition {
        unique_touch_event_id: u32,
        consumed: bool,
    },
    FlingDisposition {
        gesture: WebGestureEvent,
        result: InputEventResultState,
    },
    GestureDisposition {
        gesture: WebGestureEvent,
        source: InputEventResultSource,
        result: InputEventResultState,
    },
    TouchTextInput {
        request: u32,
        target: interaction::queries::TextInputTarget,
    },
    Feedback {
        caret: Option<browser::page::CaretRect>,
        text_input: Option<interaction::queries::TextInputState>,
    },
    BrowserLayout {
        viewport: Viewport,
        content: Option<web_contents::Geometry>,
        mounts: Vec<web_contents::MountLayout>,
        regions: crate::controller::chrome::controls::InputRegions,
        resize: Option<ResizeRequest>,
    },
    Error(PageError),
}
#[derive(Clone)]
pub(crate) enum Patch {
    /// The preceding patches retired a subtree in a long-lived document.
    SubtreeRetired,
    InstallHost(crate::mount::Action),
    Panel(Arc<crate::controller::views::Panel>),
    WebContents {
        target: web_contents::Target,
        binding: Option<(Document, viz::adapter::SurfaceId)>,
    },
    MountedSurface {
        element: &'static str,
        page_id: crate::PageId,
        surface: Option<viz::adapter::SurfaceId>,
    },
    Embed {
        id: String,
        surface: Option<viz::adapter::SurfaceId>,
    },
    Image {
        id: String,
        source: String,
        bitmap: image_resource::ImmutableImageBitmap,
    },
    Attribute {
        id: String,
        name: String,
        value: Option<String>,
    },
    AppendHtml {
        id: String,
        value: String,
    },
    AppendChild {
        id: String,
        child: String,
    },
    Html {
        id: String,
        value: String,
    },
    Text {
        id: String,
        value: String,
    },
    Omnibox(crate::controller::chrome::omnibox::Presentation),
    FocusAddress,
    BlurAddress,
    Focus {
        id: String,
    },
}
pub(crate) enum Command {
    SelectionHandle(interaction::mutation::SelectionEdit),
    PrepareNavigation { token: u64 },
    CompleteAuxiliaryNavigationTarget {
        request_id: u64,
        accepted: bool,
    },
    DirectoryFilesChosen(browser::page::DirectoryEnumerationResult),
    /// FileChooser::DidChooseFiles: the host's file dialog for the shown
    /// FileChooser closed (`crate::controller::file_chooser::run`).
    FileChooserCompleted(browser::page::FileChooserCompletion),
    /// The host's color chooser picked a color or closed
    /// (WebContentsImpl::DidChooseColorInColorChooser / DidEndColorChooser;
    /// `crate::controller::color_chooser::run`).
    ColorChooserReplied(browser::page::ColorChooserCompletion),
    /// DevTools DOM.setFileInputFiles (InspectorDOMAgent::setFileInputFiles).
    #[cfg(feature = "cdp")]
    SetFileInputFiles {
        request: crate::inspection::FileInputFiles,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// FileChooser::EnumerateChosenDirectory's reply for a webkitdirectory
    /// input DOM.setFileInputFiles named.
    FileInputDirectoryFiles {
        frame: Option<u64>,
        input: u64,
        result: Option<interaction::embedder::file_chooser::FileChooserResult>,
    },
    /// The host's select popup Page closed (WebPagePopupImpl's
    /// PagePopupClient: InternalPopupMenu::SetValueAndClosePopup or
    /// CancelPopup).
    PopupMenuDidClose {
        document: u128,
        select: u64,
        close: interaction::embedder::popup::PopupMenuClose,
    },
    SystemDragTarget {
        target: platform::host::drag::Target,
        action: interaction::mutation::DragTargetAction,
    },
    SystemDragEnded(platform::host::drag::Completion),
    BindCompositorPresentationClock(browser::page::PageCompositorClockMapping),
    EventTimingDidSwap {
        requests: Vec<u64>,
        frame_token: u32,
        swap_time: Instant,
    },
    EventTimingDidNotSwap {
        requests: Vec<u64>,
        swap_time: Instant,
    },
    EventTimingDidPresent(browser::page::PageFramePresentationFeedback),
    RestoreEvictedSurface,
    Visibility {
        visible: bool,
        changed_at: Instant,
    },
    Input {
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    },
    ExternalWheel {
        document_generation: u64,
        wheel: WheelEvent,
        queued_at: Instant,
        samples: usize,
        effects: Vec<FindScrollTargetRequest>,
    },
    ExternalCanonicalWheel {
        document_generation: u64,
        event: WebMouseWheelEvent,
        wheel: WheelEvent,
        queued_at: Instant,
        effects: Vec<FindScrollTargetRequest>,
    },
    ExternalTouch {
        touch: TouchEvent,
        packet: OwnedInputPacket,
        ack: TouchDisposition,
        queued_at: Instant,
        samples: usize,
    },
    ExternalGesture { document_generation: u64, dispatch_id: u64, gesture: WebGestureEvent },
    CompositorEffects {
        effects: Vec<FindScrollTargetRequest>,
    },
    Main(MainThreadEvent),
    /// A ProxyImpl -> ProxyMain task other than BeginMainFrame.
    ProxyMain(compositor::ImplToMainTask),
    Resize(ResizeRequest),
    ScreenInfo(platform::display::ScreenInfo),
    SystemCursorSize(platform::host::SystemCursorSize),
    ContextMenuWidgetGeometry(interaction::embedder::event_handler::NativeContextMenuWidgetGeometry),
    InteractionTextSettings(platform::host::InteractionTextSettings),
    ResizeTask,
    Active(bool),
    Patch(Vec<(Option<u64>, Patch)>),
    BrowserHost(crate::controller::chrome::browser_host::Input),
    #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
    HostMessage(String),
    StopLoading,
    TraverseHistory(HistoryEntry),
    SessionHistoryState(HistoryEntry),
    #[cfg(feature = "cdp")]
    Inspect {
        command: crate::inspection::DocumentCommand,
        reply: mpsc::Sender<Result<crate::controller::devtools_host::DocumentReply, String>>,
    },
    /// Page.addScriptToEvaluateOnNewDocument's runImmediately: `source` in
    /// every frame's main world now.
    EvaluateInAllFrames {
        source: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Document-sequence half of an offscreen CopyOutput ordering fence. The
    /// impl input owner posts this only after it has consumed all preceding
    /// compositor input, so reaching it also follows preceding direct Page
    /// input in the document queue.
    CopyOutputFence,
    Wake,
    ClickActivated { source_document: u128, target_node_id: u64 },
    #[cfg(test)]
    TestTask(Box<dyn FnOnce() + Send>),
    Task,
    CollectLayoutHeap,
    CollectJavaScriptHeap,
    Stop,
}
pub(crate) enum ImplCommand {
    BindTouchInput(TouchInputRouter, GestureTouchActionFilterHandle),
    TouchArbitrationChanged(TouchArbitrationChange),
    Touch {
        touch: TouchEvent,
        queued_at: Instant,
        samples: usize,
        pending: Option<PendingInput>,
    },
    WheelAck {
        document_generation: u64,
        result: InputEventResultState,
    },
    GestureAck {
        dispatch_id: u64,
        result: InputEventResultState,
    },
    /// The document's touch acknowledgement, posted from the event's
    /// callback; this runner runs the host's DispatchEventCallback.
    TouchAck(TouchDisposition),
    DebounceExpired,
    DocumentDetached {
        generation: u64,
    },
    StopFling,
    EventTimingRequests {
        requests: Vec<u64>,
    },
    PresentationFeedback(browser::page::PageFramePresentationFeedback),
    Tick(BeginFrame),
    Pump,
    /// Cross the compositor input sequence before requesting the document
    /// main frame used to satisfy an offscreen CopyOutput request.
    CopyOutputFence,
    /// A ProxyMain -> ProxyImpl task (S1b-7): the only main-tree path to the
    /// impl half is the commit it carries.
    Proxy(compositor::MainToImplTask),
    /// The document finished ProxyMain::BeginMainFrame: the frame
    /// provenance, delegated video frames and input scale of that main frame
    /// (they belong to the main frame).
    MainFrameFinished {
        content: ContentFrameProvenance,
        child_frames: Vec<PageChildCompositorFrame>,
        input_scale: f64,
        redraw: bool,
    },
    Wheel {
        wheel: WheelEvent,
        queued_at: Instant,
        samples: usize,
    },
    Gesture {
        gesture: interaction::input_events::WebGestureEvent,
        queued_at: Instant,
        samples: usize,
    },
    /// A document-thread request for the impl input handler
    /// (`CompositorThreadTask::ImplInput` / `GestureScroll`), converted to
    /// its InputHandlerProxy call when this runner runs it.
    InputHandler(browser::page::CompositorThreadTask),
    /// A task posted to the compositor thread's input-blocking runner
    /// (`CompositorInputBlockingTaskRunner`); this runner moves it to its
    /// input-blocking queue on arrival and selects that queue first.
    InputBlocking(browser::page::CompositorThreadTask),
    Reclaim(Vec<PageReturnedResource>),
    /// A task posted to this compositor thread's own task runner (the impl
    /// half's base::SingleThreadTaskRunner). `due` is the run time of a
    /// delayed post; the runner keeps it until then on this thread.
    RunTask {
        due: Option<Instant>,
        task: executor::Task,
    },
    Stop,
}

/// The compositor thread's default task runner. cc::Scheduler posts its
/// BeginImplFrame deadline (an immediate deadline with zero delay) and its
/// other delayed tasks to the task runner of the thread it runs on
/// (cc/scheduler/scheduler.cc ScheduleBeginImplFrameDeadline ->
/// DeadlineTimer on task_runner_), so the task runs on this thread's next
/// turn. Delivering it through another pool and its timer thread added two
/// cross-thread wakeups between BeginFrame and draw.
struct ImplThreadTaskRunner {
    sender: TaskRunner<ImplCommand>,
}
impl executor::Executor for ImplThreadTaskRunner {
    fn execute(&self, task: executor::Task) -> io::Result<()> {
        self.sender
            .send(ImplCommand::RunTask { due: None, task })
            .map_err(|_| io::Error::other("compositor thread stopped"))
    }

    fn execute_after(&self, delay: Duration, task: executor::Task) -> io::Result<()> {
        let due = (!delay.is_zero()).then(|| Instant::now() + delay);
        self.sender
            .send(ImplCommand::RunTask { due, task })
            .map_err(|_| io::Error::other("compositor thread stopped"))
    }
}

struct WakingExecutor {
    inner: Arc<dyn executor::Executor>,
    sender: TaskRunner<ImplCommand>,
    pending: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    trace_name: &'static str,
}
impl WakingExecutor {
    fn new(
        inner: Arc<dyn executor::Executor>,
        sender: TaskRunner<ImplCommand>,
        pending: Arc<AtomicBool>,
        generation: Arc<AtomicU64>,
        trace_name: &'static str,
    ) -> Self {
        Self {
            inner,
            sender,
            pending,
            generation,
            trace_name,
        }
    }

    fn wrapped(&self, task: executor::Task) -> executor::Task {
        let sender = self.sender.clone();
        let pending = self.pending.clone();
        let generation = self.generation.clone();
        let trace_name = self.trace_name;
        // A posted task keeps the Page target identity of its origin turn.
        // Chromium's trace task context crosses PostTask with the closure;
        // without this scope, raster and compositor worker spans are recorded
        // as target 0 and disappear from a target-scoped Performance trace.
        let trace_context = browser_tracing::context();
        Box::new(move || {
            let _trace_context = browser_tracing::scope(trace_context);
            use browser_tracing::timeline as tl;
            let _run_task = tl::span(tl::DETAIL, "RunTask", &|| tl::json!({"src_func":trace_name}));
            task();
            generation.fetch_add(1, Ordering::Release);
            if !pending.swap(true, Ordering::AcqRel) && sender.send(ImplCommand::Pump).is_err() {
                pending.store(false, Ordering::Release);
            }
        })
    }
}
impl executor::Executor for WakingExecutor {
    fn execute(&self, task: executor::Task) -> io::Result<()> {
        self.inner.execute(self.wrapped(task))
    }

    fn execute_after(&self, delay: Duration, task: executor::Task) -> io::Result<()> {
        self.inner.execute_after(delay, self.wrapped(task))
    }
}
pub(crate) enum MainThreadEvent {
    /// ProxyImpl posted ProxyMain::BeginMainFrame (proxy_impl.cc:801-848):
    /// the document's rendering opportunity, with the physical frame that
    /// produced it. The document event loop may prioritize it over
    /// already-posted tasks.
    BeginMainFrame {
        frame: BeginFrame,
        state: Box<compositor::BeginMainFrameState>,
    },
}
/// The Page's BeginFrameSource: Blink's ChromeClient::ScheduleAnimation ->
/// LayerTreeHost::SetNeedsAnimate -> ProxyMain (proxy_main.cc:715-723) once
/// the main compositor half exists on the document thread.
struct FrameDemand {
    frame_source: Arc<dyn BeginFrameSource>,
    animate: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}
impl BeginFrameSource for FrameDemand {
    fn request_begin_frame(&self) {
        if let Some(animate) = self.animate.lock().unwrap().clone() {
            animate();
        } else {
            self.frame_source.request_begin_frame();
        }
    }
    fn set_display(&self, id: u32) {
        self.frame_source.set_display(id);
    }
}

/// Browser-side VisualProperties throttle.
///
/// Source: content/browser/renderer_host/render_widget_host_impl.cc
/// SynchronizeVisualProperties and OnLocalSurfaceIdChanged. Size-changing
/// updates are limited to one in flight; while its CompositorFrame ACK is
/// pending only the latest requested properties are retained.
struct VisualPropertiesThrottle {
    document_sender: TaskRunner<Command>,
    last_sent: Viewport,
    insets: PageInsets,
    ack_pending: bool,
    pending_latest: Option<ResizeRequest>,
}

impl VisualPropertiesThrottle {
    fn new(document_sender: TaskRunner<Command>, initial: Viewport, insets: PageInsets) -> Self {
        Self {
            document_sender,
            last_sent: initial,
            insets,
            // The renderer is created with initial VisualProperties. Its first
            // accepted CompositorFrame is the corresponding ACK.
            ack_pending: true,
            pending_latest: None,
        }
    }

    fn send(&mut self, resize: ResizeRequest) {
        let size_changed = self.last_sent.width != resize.viewport.width
            || self.last_sent.height != resize.viewport.height;
        self.last_sent = resize.viewport;
        self.insets = resize.insets;
        self.ack_pending |= size_changed;
        let _ = self.document_sender.send(Command::Resize(resize));
    }

    fn resize(&mut self, resize: ResizeRequest) {
        // Keep insets paired with the surface they describe. An inset-only
        // update to the current surface never waits for a renderer ACK.
        if let Some(pending) = &mut self.pending_latest {
            pending.merge(resize);
            return;
        }
        if self.ack_pending && resize.viewport != self.last_sent {
            self.pending_latest = Some(resize);
            return;
        }
        if resize.viewport != self.last_sent || resize.insets != self.insets {
            self.send(resize);
        }
    }

    fn ack(&mut self) {
        self.ack_pending = false;
        let Some(pending) = self.pending_latest.take() else {
            return;
        };
        if pending.viewport != self.last_sent || pending.insets != self.insets {
            self.send(pending);
        }
    }

    fn hidden(&mut self) {
        // Source: RenderWidgetHostImpl::WasHidden. A hidden renderer must not
        // leave a visual-properties ACK blocking its later activation.
        self.ack_pending = false;
        self.pending_latest = None;
    }
}

pub(crate) struct Handle {
    terminate_script: Arc<AtomicBool>,
    pub selection: crate::controller::touch_selection::TouchSelectionController,
    subscription: Arc<FrameSubscription>,
    pub document: Document,
    document_sender: TaskRunner<Command>,
    impl_sender: TaskRunner<ImplCommand>,
    visible: Arc<AtomicBool>,
    routes: FrameRoutes,
    source: Arc<FrameDemand>,
    controls: bool,
    failure: Arc<Mutex<Option<PageError>>>,
    surface_evicted: std::cell::Cell<bool>,
    next_patch_revision: AtomicU64,
    visual_properties: Arc<Mutex<VisualPropertiesThrottle>>,
}
impl Handle {
    pub fn send(&self, command: Command) {
        let fail = |command: Command, error: String| match command {
            #[cfg(feature = "cdp")]
            Command::Inspect { reply, .. } => { let _ = reply.send(Err(error)); }
            Command::EvaluateInAllFrames { reply, .. } => { let _ = reply.send(Err(error)); }
            _ => {}
        };
        if !matches!(command, Command::Stop) {
            if let Some(error) = self.failure.lock().unwrap().as_ref() {
                fail(command, error.unavailable());
                return;
            }
        }
        if let Err(mpsc::SendError(command)) = self.document_sender.send(command) {
            fail(command, "Page document executor disconnected".into());
        }
    }
    pub fn failed(&self) -> bool {
        self.failure.lock().unwrap().is_some()
    }
    pub fn copy_output_fence(&self) {
        if !self.failed() {
            let _ = self.impl_sender.send(ImplCommand::CopyOutputFence);
        }
    }
    pub fn touch_arbitration_changed(&self, change: TouchArbitrationChange) {
        let _ = self.impl_sender.send(ImplCommand::TouchArbitrationChanged(change));
    }

    pub fn input(&self, input: InputEvent, queued_at: Instant, samples: usize) {
        if self.failed() {
            return;
        }
        if matches!(&input, InputEvent::Key(_)) {
            let _ = self.impl_sender.send(ImplCommand::StopFling);
        }
        if let InputEvent::Touch(touch) = input {
            let pending = touch.sample_time.map(|_| self.subscription.admit());
            let sampled = pending.is_some();
            let command = ImplCommand::Touch { touch, queued_at, samples, pending };
            if self.impl_sender.send(command).is_ok() && sampled {
                // InputHandler::SetNeedsAnimateInput requests an impl frame
                // (cc/trees/layer_tree_host_impl.cc:943-944). The input ticket
                // already covers this Page. Routing through SetNeedsAnimate
                // would also request a BeginMainFrame for every contact.
                self.source.frame_source.request_begin_frame();
            }
            return;
        }
        if let InputEvent::Gesture(gesture) = &input {
            let _ = self.impl_sender.send(ImplCommand::Gesture {
                gesture: gesture.clone(),
                queued_at,
                samples,
            });
            return;
        }
        if !self.controls {
            if let InputEvent::Wheel(wheel) = input {
                let _ = self.impl_sender.send(ImplCommand::Wheel {
                    wheel,
                    queued_at,
                    samples,
                });
                return;
            }
        }
        self.send(Command::Input {
            input,
            queued_at,
            samples,
        });
    }

    pub fn surface_evicted(&self) {
        // The Display callback can race a rapid switch back to this tab.
        if self.visible.load(Ordering::Acquire) {
            self.send(Command::RestoreEvictedSurface);
        } else {
            self.surface_evicted.set(true);
        }
    }

    pub fn visible(&self, visible: bool) {
        if self.failed() {
            return;
        }
        if visible && self.surface_evicted.replace(false) {
            self.send(Command::RestoreEvictedSurface);
        }
        let was_visible = self.visible.swap(visible, Ordering::AcqRel);
        if visible != was_visible {
            self.send(Command::Visibility {
                visible,
                changed_at: Instant::now(),
            });
        }
        if !visible {
            self.visual_properties.lock().unwrap().hidden();
        }
        if visible && !was_visible {
            self.source.request_begin_frame();
        }
    }
    pub fn resize(&self, resize: ResizeRequest) {
        if self.failed() {
            return;
        }
        if self.controls {
            // BrowserView/ToolbarView consumes native bounds on the browser UI
            // sequence; RenderWidgetHostImpl's one-in-flight renderer ACK does
            // not apply to browser chrome. Our controls remain Page-backed,
            // but their document queue already coalesces adjacent resize work.
            // Applying the WebContents throttle here would add a renderer ACK
            // round trip to every browser-root resize.
            self.send(Command::Resize(resize));
        } else {
            self.visual_properties.lock().unwrap().resize(resize);
        }
    }
    /// Cosmetic changes must not fence child scrolling on a browser root
    /// commit. Keep their ordering with the surrounding embedding changes.
    pub fn visual_patch(&self, patch: Patch) {
        self.send(Command::Patch(vec![(None, patch)]));
    }
    pub fn patch(&self, patch: Patch) -> u64 {
        let revision = self.next_patch_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.send(Command::Patch(vec![(Some(revision), patch)]));
        revision
    }
    pub fn patches(&self, patches: Vec<Patch>) -> u64 {
        if patches.is_empty() {
            return self.next_patch_revision.load(Ordering::Acquire);
        }
        let first = self
            .next_patch_revision
            .fetch_add(patches.len() as u64, Ordering::AcqRel)
            + 1;
        let mut revision = first;
        let patches = patches
            .into_iter()
            .map(|patch| {
                let current = revision;
                revision += 1;
                (Some(current), patch)
            })
            .collect();
        self.send(Command::Patch(patches));
        revision - 1
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.routes.lock().unwrap().remove(&self.document);
        self.visible.store(false, Ordering::Release);
        // Stop is queued on the document sequence and cannot itself preempt
        // script. Signal only this Page's VM, even on a shared renderer.
        // The owner still performs all teardown after the turn unwinds.
        self.terminate_script.store(true, Ordering::Release);
        self.send(Command::Stop);
        // Stop the producer before its consumer. An in-flight document turn
        // may still commit after this handle is dropped during navigation.
        // Its executor closes the compositor after that turn unwinds, which
        // then closes the presenter. Otherwise an ordinary navigation races
        // Commit against a disconnected impl receiver and emits a fatal error.
        // Chromium: content/renderer/render_frame_impl.cc FrameDetached closes
        // the WebLocalFrame before destroying its owning renderer objects.
    }
}
pub(crate) struct Params {
    pub compositor: crate::CompositorFactories,
    #[cfg(feature = "cdp")]
    pub inspector: Arc<crate::inspection::Inspector>,
    pub document: Document,
    pub url: String,
    pub initial_title: String,
    pub viewport: Viewport,
    pub request: loader::network::URLRequest,
    pub scripting: bool,
    pub preferences: browser::PagePreferences,
    pub screen: platform::display::ScreenInfo,
    pub insets: PageInsets,
    pub page_services: platform::host::PageServices,
    pub context: Arc<browser::BrowserContext>,
    pub services: Arc<platform::host::WindowServices>,
    /// The tab's session storage namespace (SessionStorageNamespaceImpl of
    /// the WebContents), shared by every Page of the tab; None for Pages
    /// outside a tab.
    pub session_storage: Option<Arc<browser::page::SessionStorageNamespace>>,
    /// ContentFaviconDriver is installed for tab WebContents only.
    pub load_favicon: bool,
    pub transparent: bool,
    pub controls: bool,
    pub source: Arc<dyn BeginFrameSource>,
    pub routes: FrameRoutes,
    pub frames: mpsc::Sender<window_runtime::Command>,
    pub events: Arc<dyn Fn(Document, Event) + Send + Sync>,
}
pub(crate) fn spawn(renderer: &BrowserRenderer, params: Params) -> io::Result<Handle> {
    let document = params.document;
    let controls = params.controls;
    let (doc_queue, impl_queue) = renderer.queues(document.0, controls)?;
    let doc_sender = doc_queue.runner();
    let impl_sender = impl_queue.runner();
    let visual_properties = Arc::new(Mutex::new(VisualPropertiesThrottle::new(
        doc_sender.clone(),
        params.viewport,
        params.insets,
    )));
    let visual_properties_ack: Arc<dyn Fn() + Send + Sync> = {
        let visual_properties = visual_properties.clone();
        Arc::new(move || visual_properties.lock().unwrap().ack())
    };
    let source = Arc::new(FrameDemand {
        frame_source: params.source.clone(),
        animate: Mutex::new(None),
    });
    // The parent registers Surface placement before enabling frame delivery.
    let visible = Arc::new(AtomicBool::new(false));
    let main_sender = doc_sender.clone();
    let failure = Arc::new(Mutex::new(None));
    let terminate_script = Arc::new(AtomicBool::new(false));
    let reporter = ErrorReporter {
        terminate_script: terminate_script.clone(),
        document,
        url: Arc::new(Mutex::new(params.url.clone())),
        events: params.events.clone(),
        failure: failure.clone(),
        visible: visible.clone(),
        routes: params.routes.clone(),
        document_sender: doc_sender.clone(),
        impl_sender: impl_sender.clone(),
    };
    let subscription = Arc::new(FrameSubscription::default());
    let impl_subscription = subscription.clone();
    params.routes.lock().unwrap().insert(
        document,
        Arc::new(FrameRoute {
            sender: impl_sender.clone(),
            visible: visible.clone(),
            document,
            subscription: subscription.clone(),
            frames: params.frames.clone(),
        }),
    );
    let impl_reporter = reporter.clone();
    let impl_source = params.source.clone();
    let impl_frames = params.frames.clone();
    let impl_events = params.events.clone();
    let impl_raster_executor = renderer.raster_executor();
    let page_allocator = params.context.memory_allocator.child_with_title("Page", &params.initial_title);
    let raster_allocator = page_allocator.child("CompositorRaster");
    let impl_viewport = params.viewport;
    let panic_reporter = reporter.clone();
    let engines = params.compositor;
    let font_render = params.context.options.fonts.render;
    let scroll = params.context.options.input.scroll;
    let target_id = match document.0 {
        0 => 2,
        crate::mount::MOUNTED => browser_tracing::UNTRACED_TARGET,
        _ => CONTENT_TRACE_TARGET,
    };
    impl_queue
        .register(
            target_id,
            panic_error,
            move |impl_receiver, impl_self| {
                let mut turn = compositor_sequence(
                    engines,
                    raster_allocator,
                    scroll,
                    font_render,
                    impl_receiver,
                    impl_self,
                    main_sender,
                    document,
                    impl_viewport,
                    impl_raster_executor,
                    impl_source,
                    impl_frames,
                    impl_events,
                    visual_properties_ack,
                    impl_subscription,
                );
                Ok(move || match turn() {
                    Ok(next) => Ok(next),
                    Err(error) => {
                        impl_reporter.terminal(error.stage, error.error);
                        Ok(Next::Stop)
                    }
                })
            },
            move |result| {
                if let Err(error) = result {
                    panic_reporter.terminal("compositor", error);
                }
            },
        )
        .map_err(|error| {
            reporter.terminal("compositor", io::Error::other(error.to_string()));
            error
        })?;
    let doc_source = source.clone();
    let doc_impl_sender = impl_sender.clone();
    let doc_impl_shutdown = impl_sender.clone();
    let routes = params.routes.clone();
    let doc_reporter = reporter.clone();
    let finished = reporter.clone();
    doc_queue
        .register(
            target_id,
            panic_error,
            move |doc_receiver, wake| {
                document_sequence(
                    page_allocator,
                    params,
                    doc_receiver,
                    wake,
                    doc_source,
                    doc_reporter,
                    doc_impl_sender,
                )
            },
            move |result| {
                // The Page has been dropped on its owner, before stopping
                // ProxyImpl. Other Pages can still be rooted on this heap.
                let _ = doc_impl_shutdown.send(ImplCommand::Stop);
                let collected = std::panic::catch_unwind(foundation::CollectLayoutHeapAfterDetach)
                    .map_err(panic_error);
                if let Err(error) = result.and(collected) {
                    finished.terminal("document", error);
                }
            },
        )
        .map_err(|error| {
            reporter.terminal("document", io::Error::other(error.to_string()));
            error
        })?;
    source.request_begin_frame();
    Ok(Handle {
        terminate_script,
        selection: Default::default(),
        subscription,
        document,
        document_sender: doc_sender,
        impl_sender,
        visible,
        routes,
        source,
        controls,
        failure,
        surface_evicted: std::cell::Cell::new(false),
        next_patch_revision: AtomicU64::new(0),
        visual_properties,
    })
}
// Equivalent responsibility to WebContentsImpl::RenderViewTerminated and its
// PrimaryMainFrameRenderProcessGone notification: terminate this producer,
// publish its status, leave other producers and the window event loop alive.
#[derive(Clone)]
struct ErrorReporter {
    terminate_script: Arc<AtomicBool>,
    document: Document,
    url: Arc<Mutex<String>>,
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    failure: Arc<Mutex<Option<PageError>>>,
    visible: Arc<AtomicBool>,
    routes: FrameRoutes,
    document_sender: TaskRunner<Command>,
    impl_sender: TaskRunner<ImplCommand>,
}
impl ErrorReporter {
    fn event(
        &self,
        stage: &'static str,
        kind: &'static str,
        message: String,
        resource_url: Option<String>,
    ) -> PageError {
        PageError {
            document: self.document,
            url: self.url.lock().unwrap().clone(),
            stage,
            kind,
            terminal: false,
            message,
            resource_url,
            stack: None,
        }
    }
    fn emit(&self, error: PageError) {
        if browser_tracing::enabled() {
            browser_tracing::instant_with_text(
                "error",
                "PageError",
                &format!("{}: {}", error.stage, error.message),
                &[
                    ("view_id", self.document.0 as f64),
                    ("document_generation", self.document.1 as f64),
                    ("terminal", error.terminal as u8 as f64),
                ],
            );
        }
        (self.events)(self.document, Event::Error(error));
    }
    /// WebLocalFrameClient::DidAddMessageToConsole: logged by the embedder,
    /// never a PageError.
    fn console_message(
        &self,
        source: &'static str,
        level: &'static str,
        text: String,
        resource_url: Option<String>,
    ) {
        let message = ConsoleMessage {
            document: self.document,
            url: self.url.lock().unwrap().clone(),
            source,
            level,
            text,
            resource_url,
        };
        if browser_tracing::enabled() {
            browser_tracing::instant_with_text(
                "console",
                "ConsoleMessage",
                &format!("{source} {level}: {}", message.text),
                &[
                    ("view_id", self.document.0 as f64),
                    ("document_generation", self.document.1 as f64),
                ],
            );
        }
        message.emit_stderr();
    }
    fn terminal(&self, stage: &'static str, error: io::Error) {
        let mut event = self.event(stage, error_kind(&error), error.to_string(), None);
        event.terminal = true;
        let mut failure = self.failure.lock().unwrap();
        if failure.is_some() {
            return;
        }
        *failure = Some(event.clone());
        drop(failure);
        self.visible.store(false, Ordering::Release);
        self.routes.lock().unwrap().remove(&self.document);
        self.terminate_script.store(true, Ordering::Release);
        let _ = self.document_sender.send(Command::Stop);
        let _ = self.impl_sender.send(ImplCommand::Stop);
        self.emit(event);
    }
}
struct RuntimeFailure {
    stage: &'static str,
    error: io::Error,
}
impl From<io::Error> for RuntimeFailure {
    fn from(error: io::Error) -> Self {
        Self {
            stage: if crate::controller::page_error::is_raster_error(&error) {
                "raster"
            } else {
                "compositor"
            },
            error,
        }
    }
}

struct ImplPresentation {
    selection_changed: Arc<dyn Fn(crate::controller::touch_selection::Handles) + Send + Sync>,
    scroll: platform::ScrollPreferences,
    input_document_generation: u64,
    cursor_control:
        interaction::input_events::web::CursorControlHandler,
    gestures: GestureEventQueue,
    touch_router: Option<TouchInputRouter>,
    gesture_touch_action: Option<GestureTouchActionFilterHandle>,
    /// The impl compositor half (cc ProxyImpl, LayerTreeHostImpl,
    /// Scheduler), created by ProxyMain's posted Initialize
    /// (proxy_main.cc:80-89) from `services`.
    compositor: Option<Box<dyn browser::IImplCompositorEngine>>,
    detached: Option<Box<dyn browser::IImplCompositorEngine>>,
    services: compositor::CompositorServices,
    /// The injected impl task runner's TimeTicks domain.
    clock: browser::page::PageCompositorClockMapping,
    /// Move-only frames cc submitted to this Page's LayerTreeFrameSink.
    outbound_frames: VecDeque<compositor::frame::CompositorFrameSubmission>,
    /// InputHandlerProxy results of outputs not returned to an input call.
    input_effects: Vec<compositor::output::CompositorInputEffect>,
    needs_begin_frames: bool,
    work_pending: bool,
    /// A budget-limited Poll left runnable typed impl tasks
    /// (`CompositorOutput::work_pending`, the owner-turn contract).
    owner_turn_pending: bool,
    /// The layout zoom of the active tree's artifact (InputRouter's widget
    /// scale), received with each main frame.
    input_scale: f64,
    frames: mpsc::Sender<window_runtime::Command>,
    document: Document,
    document_sender: TaskRunner<Command>,
    /// Only requests not yet bound to a cc submission live here. The
    /// document's WidgetPresentationTiming owns token matching and retries.
    pending_event_timing_requests: Vec<u64>,
    reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    /// VideoFrameSubmitter runs on the document sequence. Keep each latest
    /// delegated Surface frame until a root CompositorFrame can carry its
    /// graph reference into the window-owned Viz service.
    pending_child_frames: VecDeque<PageChildCompositorFrame>,
    /// The provenance of the latest main frame (ProxyMain::BeginMainFrame on
    /// the document thread), attached to the frames this producer submits.
    content: Option<ContentFrameProvenance>,
    /// ProxyMain posts NotifyReadyToCommit before the document can send
    /// MainFrameFinished. Both messages use this producer's FIFO.
    awaiting_commit_metadata: bool,
    viewport: Viewport,
    copy_output_redraw_pending: bool,
    pending_resize: Option<ResizeProvenance>,
    surface_changed: crate::controller::page_presentation::SurfaceChanged,
    visual_properties_ack: Arc<dyn Fn() + Send + Sync>,
    presentation_feedback: Arc<dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync>,
    /// The browser's DispatchEventCallback for the input this compositor
    /// thread acknowledges. WidgetInputHandlerManager runs it here when
    /// InputHandlerProxy handles or drops the event
    /// (widget_input_handler_manager.cc:1147-1155) and when a main-thread
    /// result's CallCallback runs here (cc:1209-1218); the ack never waits
    /// behind document tasks.
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
}

impl ImplPresentation {
    fn new(
        scroll: platform::ScrollPreferences,
        engine: Box<dyn browser::IImplCompositorEngine>,
        services: compositor::CompositorServices,
        clock: browser::page::PageCompositorClockMapping,
        frames: mpsc::Sender<window_runtime::Command>,
        document: Document,
        document_sender: TaskRunner<Command>,
        reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
        viewport: Viewport,
        visual_properties_ack: Arc<dyn Fn() + Send + Sync>,
        presentation_feedback: Arc<
            dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync,
        >,
        events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    ) -> Self {
        Self {
            cursor_control: Default::default(),
            input_document_generation: 1,
            gestures: GestureEventQueue::ForWidget(),
            touch_router: None,
            gesture_touch_action: None,
            presentation_feedback,
            compositor: None,
            detached: Some(engine),
            services,
            clock,
            outbound_frames: VecDeque::new(),
            input_effects: Vec::new(),
            needs_begin_frames: false,
            work_pending: false,
            owner_turn_pending: false,
            input_scale: 1.0,
            scroll,
            frames,
            document,
            document_sender,
            pending_event_timing_requests: Vec::new(),
            reclaim,
            pending_child_frames: VecDeque::new(),
            content: None,
            awaiting_commit_metadata: false,
            viewport,
            copy_output_redraw_pending: false,
            pending_resize: None,
            visual_properties_ack,
            selection_changed: {
                let events = events.clone();
                Arc::new(move |handles| events(document, Event::Selection(handles)))
            },
            surface_changed: {
                let events = events.clone();
                Arc::new(move |id| events(document, Event::SurfaceChanged(id)))
            },
            events,
        }
    }

    // --- The impl compositor half (CompositorEngine) on this sequence. ---

    fn input_time(&self, instant: Instant) -> interaction::events::TimeTicks {
        self.clock.InputTime(instant)
    }

    /// ProxyMain::InitializeOnImplThread (proxy_main.cc:80-89).
    fn initialize_impl(
        &mut self,
        init: Box<compositor::ProxyImplInit>,
        to_main: browser::page::ImplToMainQueue,
    ) -> io::Result<()> {
        assert!(self.compositor.is_none());
        let engine = self.detached.as_mut().expect("detached impl engine");
        engine.Initialize(self.services.clone(), init, to_main)
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.compositor = self.detached.take();
        Ok(())
    }

    /// ProxyMain::Stop -> DestroyProxyImplOnImplThread.
    fn stop_impl(&mut self) {
        if let Some(mut compositor) = self.compositor.take() {
            compositor.Shutdown();
            self.detached = Some(compositor);
        }
    }

    /// Accepts the engine's output: its frames move into the FrameSink
    /// queue, which acknowledges each submission (Chromium acknowledges at
    /// this boundary, before Viz draws the frame). Returns whether a frame
    /// was submitted.
    fn accept_output(&mut self, first: compositor::output::CompositorOutput) -> io::Result<bool> {
        let mut pending = VecDeque::from([first]);
        let mut submitted = false;
        let mut turns = 0usize;
        while let Some(mut output) = pending.pop_front() {
            turns += 1;
            if turns > 64 {
                return Err(io::Error::other(
                    "compositor output did not reach a stable frame boundary",
                ));
            }
            // Each output reports the engine's current subscription state.
            // Ack outputs later in this queue supersede earlier values.
            self.needs_begin_frames = output.needs_begin_frames;
            self.work_pending = output.work_pending;
            self.input_effects.append(&mut output.input_effects);
            if let Some(frame_id) = output.did_not_produce_frame {
                self.did_not_produce_frame(frame_id.source_id, frame_id.sequence_number);
            }
            let Some(frame) = output.frame else {
                continue;
            };
            // A synchronous draw in NotifyReadyToCommit can beat the
            // document's MainFrameFinished. Hold that submission in the
            // existing frame queue until its provenance arrives. Otherwise
            // Viz may receive the new toolbar pixels with the old revision
            // and wait forever for a second draw. Old active-tree draws
            // remain eligible while the new tree is pending.
            if self.awaiting_commit_metadata
                && !output.main_commit_pending
                && output.frame_matches_latest_commit
            {
                self.content = None;
            }
            submitted = true;
            self.outbound_frames.push_back(frame);
            let compositor = self.compositor.as_mut().expect("initialized compositor");
            pending.push_back(
                compositor
                    .Apply(compositor::mutation::CompositorMutation::DidReceiveCompositorFrameAck)
                    .map_err(|error| io::Error::other(error.to_string()))?,
            );
        }
        self.owner_turn_pending |= self.work_pending;
        Ok(submitted)
    }

    /// LayerTreeFrameSink::DidNotProduceFrame reaching Viz
    /// (CompositorFrameSinkSupport::DidNotProduceFrame ->
    /// SurfaceManager::SurfaceModified with a no-damage BeginFrameAck): the
    /// surface stops being pending for that BeginFrame
    /// (display_damage_tracker.cc:118-138).
    fn did_not_produce_frame(&self, source_id: u64, sequence_number: u64) {
        let _ = self
            .frames
            .send(window_runtime::Command::DidNotProduceFrame {
                document: self.document,
                frame_id: viz::BeginFrameId {
                    source_id,
                    sequence_number,
                },
            });
    }

    /// The input results accumulated since the last call, sorted for the
    /// input owner.
    fn take_input_result(&mut self, submitted: bool) -> CompositorWheelResult {
        let mut result = CompositorWheelResult {
            submitted,
            ..Default::default()
        };
        for effect in self.input_effects.drain(..) {
            result.AddInputEffect(effect);
        }
        result
    }

    fn output_result(
        &mut self,
        output: compositor::output::CompositorOutput,
    ) -> io::Result<CompositorWheelResult> {
        let submitted = self.accept_output(output)?;
        Ok(self.take_input_result(submitted))
    }

    /// A ProxyMain -> ProxyImpl task.
    fn run_main_thread_task(
        &mut self,
        task: compositor::MainToImplTask,
    ) -> io::Result<CompositorWheelResult> {
        let Some(compositor) = self.compositor.as_mut() else {
            // The impl half is gone (stopped); the task's lease and
            // completion guards release the main thread when dropped.
            return Ok(CompositorWheelResult::default());
        };
        if matches!(task, compositor::MainToImplTask::NotifyReadyToCommit { .. }) {
            self.awaiting_commit_metadata = true;
        }
        let output = compositor
            .RunMainThreadTask(task)
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.output_result(output)
    }

    fn begin_physical_frame(
        &mut self,
        args: foundation::begin_frame::BeginFrameArgs,
        sampled_input: bool,
    ) -> io::Result<CompositorWheelResult> {
        use compositor::frame::{BeginFrameArgs, BeginFrameArgsType, BeginFrameId};
        let Some(compositor) = self.compositor.as_mut() else {
            return Ok(CompositorWheelResult::default());
        };
        let mut trace = browser_tracing::span("compositor", "PageCompositor.PhysicalBeginFrame");
        trace.set("source_id", args.source_id as f64);
        trace.set("sequence", args.sequence_number as f64);
        let interval = compositor::frame::TimeDelta::Microseconds(
            args.interval.as_micros().min(i64::MAX as u128) as i64,
        );
        let frame_id = BeginFrameId {
            source_id: args.source_id,
            sequence_number: args.sequence_number,
        };
        let output = compositor
            .BeginFrame(BeginFrameArgs {
                frame_time: self.clock.TimeTicks(args.frame_time),
                deadline: self.clock.TimeTicks(args.deadline),
                interval,
                unthrottled_interval: interval,
                frame_id,
                trace_id: args.sequence_number.min(i64::MAX as u64) as i64,
                dispatch_time: self.clock.TimeTicks(Instant::now()),
                client_arrival_time: self.clock.TimeTicks(Instant::now()),
                type_: BeginFrameArgsType::NORMAL,
                ..BeginFrameArgs::default()
            })
            .map_err(|error| io::Error::other(error.to_string()))?;
        // A sampled input batch needs the active tree's response. A LATE
        // deadline leaves only a possible document update. Animation-only
        // ticks still wait for that update (e.g. requestAnimationFrame).
        if sampled_input
            && output.frame.is_none()
            && !output.work_pending
            && !output.main_commit_pending
            && compositor.HasLateDeadline(frame_id)
        {
            let _ = self.frames.send(window_runtime::Command::LateDeadline {
                document: self.document,
                frame_id,
            });
        }
        self.output_result(output)
    }

    /// Runs work posted to cc's injected task runner on this impl sequence.
    fn pump(&mut self) -> io::Result<CompositorWheelResult> {
        let Some(compositor) = self.compositor.as_mut() else {
            return Ok(CompositorWheelResult::default());
        };
        let output = compositor
            .Poll()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let result = self.output_result(output)?;
        self.owner_turn_pending = self.work_pending;
        Ok(result)
    }

    fn needs_pump(&self) -> bool {
        // Keep posting owner turns only when an actual Poll exhausted its
        // budget with runnable typed tasks left.
        self.owner_turn_pending
    }

    fn reclaim_resources(&mut self, resources: Vec<PageReturnedResource>) -> io::Result<()> {
        if resources.is_empty() {
            return Ok(());
        }
        let Some(compositor) = self.compositor.as_mut() else {
            return Ok(());
        };
        let output = compositor
            .Apply(compositor::mutation::CompositorMutation::ReclaimResources(resources))
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.accept_output(output)?;
        Ok(())
    }

    /// Produces a new frame from cc's resident active tree.
    fn request_redraw(&mut self) -> io::Result<()> {
        let output = self
            .compositor
            .as_mut()
            .ok_or_else(|| io::Error::other("redraw requires a presentable compositor tree"))?
            .Apply(compositor::mutation::CompositorMutation::SetNeedsRedraw)
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.accept_output(output)?;
        Ok(())
    }

    fn receive_presentation_feedback(
        &mut self,
        feedback: browser::page::PageFramePresentationFeedback,
    ) -> io::Result<CompositorWheelResult> {
        let (frame_token, details) =
            match browser::page::PresentationFeedbackDetails(feedback, self.clock) {
                Some(details) => details,
                None => return Ok(CompositorWheelResult::default()),
            };
        let output = self
            .compositor
            .as_mut()
            .ok_or_else(|| io::Error::other("presentation feedback requires a compositor"))?
            .Apply(compositor::mutation::CompositorMutation::DidPresentCompositorFrame {
                frame_token,
                details,
            })
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.output_result(output)
    }

    /// InputHandlerProxy routing of an impl-side compositor mutation.
    fn compositor_input(
        &mut self,
        input: compositor::mutation::CompositorMutation,
    ) -> io::Result<CompositorWheelResult> {
        let output = self
            .compositor
            .as_mut()
            .ok_or_else(|| {
                io::Error::other("wheel input requires a committed resident compositor")
            })?
            .Apply(input)
            .map_err(|error| io::Error::other(error.to_string()))?;
        // External presentation receives its next frame opportunity from
        // the host's BeginFrames.
        self.output_result(output)
    }

    fn wheel(&mut self, wheel: &WheelEvent) -> io::Result<CompositorWheelResult> {
        let timestamp = self
            .clock
            .TimeTicks(wheel.timestamp.unwrap_or_else(Instant::now));
        let (input, _) = browser::page::WheelCompositorInput(
            wheel,
            timestamp,
            browser::page::InputWidgetScale(self.input_scale),
            self.scroll,
        );
        self.compositor_input(compositor::mutation::CompositorMutation::Input(input))
    }

    /// A mutation continued from the document's source owner (main-thread
    /// hit test, DOM wheel acknowledgement, scrollbar gestures).
    /// `CompositorEngine::Apply` rejects a LayerTreeHost (main-thread) setter.
    fn continue_compositor_mutation(
        &mut self,
        mutation: compositor::mutation::CompositorMutation,
    ) -> io::Result<CompositorWheelResult> {
        if self.compositor.is_none() {
            return Err(io::Error::other("external Page compositor is not started"));
        }
        self.compositor_input(mutation)
    }

    fn event_timing_did_not_swap(&mut self) {
        if !self.pending_event_timing_requests.is_empty() {
            let _ = self.document_sender.send(Command::EventTimingDidNotSwap {
                requests: std::mem::take(&mut self.pending_event_timing_requests),
                swap_time: Instant::now(),
            });
        }
    }

    fn deliver_input_effects(
        &mut self,
        effects: Vec<FindScrollTargetRequest>,
        main: &TaskRunner<Command>,
    ) {
        if !effects.is_empty() {
            let _ = main.send(Command::CompositorEffects { effects });
        }
    }

    /// Assembly only: the input package owns the curve and event generation;
    /// this Page producer routes typed values through its existing ingress.
    fn deliver_fling_output(
        &mut self,
        output: FlingControllerOutput,
        main: &TaskRunner<Command>,
    ) -> Result<(), RuntimeFailure> {
        if browser_tracing::enabled() {
            use interaction::input_events::web::Type;
            let id = output.sequence.unique_touch_event_id as f64;
            if let Some(event) = &output.acknowledged {
                if event.GetType() == Type::kGestureFlingStart {
                    let velocity = self.gestures.CurrentFlingVelocity();
                    browser_tracing::instant("input", "FlingStart", &[
                        ("touch_id", id),
                        #[cfg(feature = "detailed_input_tracing")]
                        ("release_x", event.data.fling_start.velocity_x as f64),
                        #[cfg(feature = "detailed_input_tracing")]
                        ("first_step_s", event.data.fling_start.first_step.unwrap_or_default().as_secs_f64()),
                        ("release_y", event.data.fling_start.velocity_y as f64),
                        ("velocity_y", velocity.y() as f64),
                    ]);
                }
            }
            if output.stopped_flinging {
                browser_tracing::instant("input", "FlingEnd", &[
                    ("touch_id", id),
                    ("cancelled", output.acknowledged.is_some() as u8 as f64),
                ]);
            }
        }
        for generated in output.generated {
            match generated {
                GeneratedFlingEvent::Gesture(mut gesture) => {
                    if let Some(filter) = &self.gesture_touch_action {
                        if filter.FilterGeneratedGesture(&mut gesture) {
                            continue;
                        }
                    }
                    let now = self.input_time(Instant::now());
                    if let Some(dispatch) = self.gestures.DebounceOrForwardEvent(gesture, (), now) {
                        self.forward_gesture(dispatch, main)?;
                    }
                }
                GeneratedFlingEvent::Wheel(event) => {
                    let (mut wheel, input) = browser::page::CanonicalFlingWheelInput(self.scroll, &event);
                    let result =
                        self.compositor_input(compositor::mutation::CompositorMutation::Input(input))?;
                    wheel.compositor_owned = result.compositor_owned;
                    wheel.compositor_nonblocking = result.dom_ack.is_none();
                    if let Some(request) = result.dom_ack {
                        wheel.compositor_ack.push(request);
                    }
                    self.gesture_acks(&result.gesture_acks);
                    let _ = main.send(Command::ExternalCanonicalWheel {
                        document_generation: self.input_document_generation,
                        event,
                        wheel,
                        queued_at: Instant::now(),
                        effects: result.effects,
                    });
                }
            }
        }
        if let Some(gesture) = output.acknowledged {
            // The fling controller's ack of its own generated gesture, run
            // on this thread like every compositor-handled ack.
            (self.events)(
                self.document,
                Event::FlingDisposition {
                    gesture,
                    result: InputEventResultState::kConsumed,
                },
            );
        }
        Ok(())
    }

    /// InputHandlerProxy's gesture dispositions:
    /// DidHandleInputEventSentToCompositor runs the browser's callback on
    /// this thread (widget_input_handler_manager.cc:1147-1155).
    fn gesture_acks(&mut self, acks: &[(u64, bool)]) {
        for &(dispatch_id, handled) in acks {
            self.ack_gesture(
                dispatch_id,
                InputEventResultSource::kCompositorThread,
                if handled {
                    InputEventResultState::kConsumed
                } else {
                    InputEventResultState::kNotConsumed
                },
            );
        }
    }
    fn ack_gesture(
        &mut self,
        dispatch_id: u64,
        source: InputEventResultSource,
        result: InputEventResultState,
    ) {
        for ack in self.gestures.ProcessGestureAck(dispatch_id, source, result) {
            self.dispatch_gesture_ack(ack);
        }
    }
    /// Runs the browser's DispatchEventCallback on this thread.
    fn dispatch_gesture_ack(&mut self, ack: GestureEventAck) {
        if let Some(router) = &mut self.touch_router {
            router.OnGestureAck(
                &ack.event,
                ack.source == InputEventResultSource::kCompositorThread
                    && ack.result == InputEventResultState::kConsumed,
            );
        }
        (self.events)(
            self.document,
            Event::GestureDisposition {
                gesture: ack.event,
                source: ack.source,
                result: ack.result,
            },
        );
    }
    fn ack_touch(
        &mut self,
        ack: TouchDisposition,
        main: &TaskRunner<Command>,
    ) -> Result<(), RuntimeFailure> {
        if ack.document_generation != self.input_document_generation {
            return Ok(());
        }
        if ack.notify_start {
            (self.events)(self.document, Event::TouchDisposition {
                unique_touch_event_id: ack.unique_touch_event_id,
                consumed: ack.consumed,
            });
        }
        if let Some(router) = &self.touch_router {
            let scale = browser::page::InputWidgetScale(self.input_scale);
            for gesture in router.Ack(ack, scale) {
                #[cfg(feature = "detailed_input_tracing")]
                if gesture.GetType() == interaction::input_events::web::Type::kGestureScrollUpdate {
                    browser_tracing::instant("input", "Touch.PanDelta", &[
                        ("id", gesture.unique_touch_event_id as f64),
                        ("dy", gesture.data.scroll_update.delta_y as f64),
                    ]);
                }
                self.handle_gesture(gesture, main)?;
            }
        }
        Ok(())
    }
    fn handle_gesture(
        &mut self,
        gesture: WebGestureEvent,
        main: &TaskRunner<Command>,
    ) -> Result<(), RuntimeFailure> {
        // The release step belongs to touch delivery, even if the page
        // acknowledged the gesture later. Keep its timestamp for edge impact.
        let instant = if gesture.GetType() == interaction::input_events::web::Type::kGestureFlingStart {
            gesture.data.fling_start.lift_time.unwrap_or_else(Instant::now)
        } else {
            Instant::now()
        };
        let now = self.input_time(instant);
        let output = self.gestures.PassToFlingController(&gesture, now, !self.viewport.valid());
        let consumed = output.consumed;
        self.deliver_fling_output(output, main)?;
        if !consumed {
            if let Some(dispatch) = self.gestures.DebounceOrForwardEvent(gesture, (), now) {
                self.forward_gesture(dispatch, main)?;
            }
        }
        Ok(())
    }
    fn forward_gesture(
        &mut self,
        mut dispatch: ForwardedGesture<()>,
        main: &TaskRunner<Command>,
    ) -> Result<(), RuntimeFailure> {
        use interaction::input_events::web::CursorControlDisposition;
        browser::page::ScaleGestureForRenderer(&mut dispatch.event);
        match self.cursor_control.ObserveInputEvent(&dispatch.event) {
            Some(CursorControlDisposition::MainThread) => {
                let _ = main.send(Command::ExternalGesture {
                    document_generation: self.input_document_generation,
                    dispatch_id: dispatch.dispatch_id,
                    gesture: dispatch.event,
                });
                return Ok(());
            }
            Some(CursorControlDisposition::Drop) => {
                self.ack_gesture(
                    dispatch.dispatch_id,
                    InputEventResultSource::kCompositorThread,
                    InputEventResultState::kNoConsumerExists,
                );
                return Ok(());
            }
            None => {}
        }
        if dispatch.event.IsScrollEvent() {
            let input = browser::page::GestureCompositorInputWithDispatchId(
                &dispatch.event,
                dispatch.dispatch_id,
            )?;
            let result = self.compositor_input(compositor::mutation::CompositorMutation::Input(input))?;
            // PassthroughTouchEventQueue may stop blocking on this sequence
            // as soon as cc accepts its direct update. Keep GestureEventQueue
            // callbacks in order even if a prior tap is awaiting a DOM ACK.
            if dispatch.event.data.scroll_update.host_pan
                && result.gesture_acks.contains(&(dispatch.dispatch_id, true))
            {
                if let Some(router) = &mut self.touch_router {
                    router.OnGestureAck(&dispatch.event, true);
                }
            }
            self.finish_gesture_input(result, main)?;
        } else {
            let _ = main.send(Command::ExternalGesture {
                document_generation: self.input_document_generation,
                dispatch_id: dispatch.dispatch_id,
                gesture: dispatch.event,
            });
        }
        Ok(())
    }
    fn finish_gesture_input(
        &mut self,
        result: CompositorWheelResult,
        main: &TaskRunner<Command>,
    ) -> Result<(), RuntimeFailure> {
        self.gesture_acks(&result.gesture_acks);
        self.deliver_input_effects(result.effects, main);
        if let Some(sample) = result.touch_return_interrupted {
            self.gestures.TouchReturnInterrupted(sample);
        }
        if result.touch_target_changed {
            self.gestures.ResetTouchFlingGain();
        }
        if let Some(dispatch_id) = result.touch_fling_transfer {
            let now = self.input_time(Instant::now());
            if let Some(output) = self.gestures.OnTouchFlingTransferred(dispatch_id, now) {
                self.deliver_fling_output(output, main)?;
            }
        }
        Ok(())
    }

    fn expire_gesture_debounce(
        &mut self,
        now: interaction::events::TimeTicks,
        main: &TaskRunner<Command>,
    ) -> Result<(), RuntimeFailure> {
        let effects = self.gestures.ExpireDebounce(now, !self.viewport.valid());
        for effect in effects {
            match effect {
                DebounceEffect::Fling(output) => self.deliver_fling_output(output, main)?,
                DebounceEffect::Forward(dispatch) => self.forward_gesture(dispatch, main)?,
                DebounceEffect::NotDispatched(_) => {}
            }
        }
        Ok(())
    }

    /// The document thread finished ProxyMain::BeginMainFrame. Its
    /// provenance, delegated video frames and input scale belong to the main
    /// frame: they ride with the commit.
    fn main_frame_finished(
        &mut self,
        mut content: ContentFrameProvenance,
        child_frames: Vec<PageChildCompositorFrame>,
        input_scale: f64,
        redraw: bool,
    ) -> Result<(), RuntimeFailure> {
        self.queue_child_frames(child_frames);
        // The external impl side learns the active artifact's layout zoom
        // with each main frame.
        if input_scale.is_finite() && input_scale > 0.0 {
            self.input_scale = input_scale;
        }
        merge_resize(&mut self.pending_resize, content.resize.take());
        content.resize = self.pending_resize.take();
        self.awaiting_commit_metadata = false;
        self.content = Some(content);
        // Chromium attaches CopyOutputRequest to a compositor render pass and
        // schedules a draw even when the main-thread PaintArtifact is
        // retained; a browser-owned embedder revision likewise needs a new
        // frame carrying it (the old revision_redraw path).
        if redraw || std::mem::take(&mut self.copy_output_redraw_pending) {
            self.request_redraw()?;
        }
        Ok(())
    }

    fn observe_resize(&mut self, resize: Option<ResizeProvenance>) {
        merge_resize(&mut self.pending_resize, resize);
    }

    fn queue_child_frames(&mut self, frames: Vec<PageChildCompositorFrame>) {
        for frame in frames {
            if let Some(pending) = self
                .pending_child_frames
                .iter_mut()
                .find(|pending| pending.surface_id == frame.surface_id)
            {
                // A delegated Surface has one pending frame. Dropping the
                // superseded move-only frame releases its immutable SharedImage
                // lease before it ever crosses the FrameSink boundary.
                *pending = frame;
            } else {
                self.pending_child_frames.push_back(frame);
            }
        }
    }
    fn flush_frames(&mut self) -> Result<bool, RuntimeFailure> {
        // Commit completion (cc's FinishCommit) reaches the document as
        // ProxyMain::DidCompleteCommit, posted before this turn's frames.
        let Some(content) = self.content else {
            return Ok(false);
        };
        let frames = self.outbound_frames.drain(..).collect::<Vec<_>>();
        if frames.is_empty() {
            // Child SurfaceDrawQuads are published atomically with the next
            // parent CompositorFrame. Do not drain their move-only resources
            // while no parent can carry the reference into external Viz.
            return Ok(false);
        }
        let mut child_frames = self.pending_child_frames.drain(..).collect::<Vec<_>>();
        let mut submitted = false;
        for (index, frame) in frames.into_iter().enumerate() {
            // A frame owns the pixel-space size that cc submitted to its
            // FrameSink.  Do not relabel an older queued frame with a newer
            // Page viewport during resize: Viz surface generations are keyed
            // by these surface parameters in Chromium.
            //
            // Source: components/viz/common/quads/compositor_frame.h;
            //         cc/trees/unbounded_frame_sink_handler.cc:56-77.
            let viewport = frame
                .frame
                .render_pass_list
                .last()
                .filter(|pass| pass.output_rect.width() > 0 && pass.output_rect.height() > 0)
                .map(|pass| Viewport {
                    toolbar_height: 0,
                    toolbar_at_bottom: false,
                    width: pass.output_rect.width() as u32,
                    height: pass.output_rect.height() as u32,
                    scale: if frame.frame.metadata.device_scale_factor.is_finite()
                        && frame.frame.metadata.device_scale_factor > 0.0
                    {
                        f64::from(frame.frame.metadata.device_scale_factor)
                    } else {
                        self.viewport.scale
                    },
                })
                .unwrap_or(self.viewport);
            let is_handling_interaction = frame.frame.metadata.is_handling_interaction;
            // ReportTimeSwapPromise::DidSwap runs on the compositor sequence
            // for this exact frame token. Post it before handing the frame to
            // Display: a native presenter may return feedback synchronously.
            // This is a swap timestamp, never a presentation timestamp.
            if !self.pending_event_timing_requests.is_empty() {
                let _ = self.document_sender.send(Command::EventTimingDidSwap {
                    requests: std::mem::take(&mut self.pending_event_timing_requests),
                    frame_token: frame.frame.metadata.frame_token,
                    swap_time: Instant::now(),
                });
            }
            let command = window_runtime::Command::Display(crate::controller::display::Message::Prepare {
                submitted: PageFrame {
                    provenance: FrameProvenance {
                        document: self.document,
                        content: Some(content),
                    },
                    viewport,
                    is_handling_interaction,
                    // A flush normally contains one root. If cc queued
                    // more than one, submitting every child before the
                    // first parent preserves Viz's child-before-parent
                    // activation invariant for the complete batch.
                    child_frames: if index == 0 {
                        std::mem::take(&mut child_frames)
                    } else {
                        Vec::new()
                    },
                    frame,
                    reclaim: self.reclaim.clone(),
                    // Delegated video resources are immutable SharedImage
                    // leases created outside cc's ResourceProvider. Viz owns
                    // the sole strong frame reference; replacement/destruction
                    // drops that lease directly, so returned ids must not be
                    // routed into the parent cc provider where their numeric
                    // namespace could collide with a tile resource.
                    child_reclaim: Arc::new(|_| {}),
                    selection_changed: self.selection_changed.clone(),
                    surface_changed: self.surface_changed.clone(),
                    visual_properties_ack: self.visual_properties_ack.clone(),
                    presentation_feedback: self.presentation_feedback.clone(),
                },
            });
            if let Err(mpsc::SendError(window_runtime::Command::Display(
                crate::controller::display::Message::Prepare { submitted },
            ))) = self.frames.send(command)
            {
                submitted.ReclaimAll();
                return Err(RuntimeFailure {
                    stage: "compositor",
                    error: io::Error::other("window display stopped"),
                });
            }
            submitted = true;
        }
        if submitted {
            if let Some(content) = &mut self.content {
                content.resize = None;
            }
        }
        Ok(submitted)
    }
}

impl Drop for ImplPresentation {
    fn drop(&mut self) {
        // Break unswapped promises on executor failure or teardown as well as
        // explicit Stop. Already-swapped requests remain owned solely by the
        // widget timing owner and die with that widget's weak registrations.
        self.event_timing_did_not_swap();
    }
}

fn merge_resize(target: &mut Option<ResizeProvenance>, incoming: Option<ResizeProvenance>) {
    let Some(incoming) = incoming else {
        return;
    };
    if let Some(current) = target {
        current.merge(incoming);
    } else {
        *target = Some(incoming);
    }
}

// The Page impl executor owns cc's impl half (ProxyImpl, Scheduler, input).
// The main half runs on the document thread; the only main-tree path between
// them is cc's commit over the Proxy tasks. Its
// move-only frame output crosses the Page FrameSink queue to the
// window-owned Viz sequence.
fn compositor_sequence(
    engines: crate::CompositorFactories,
    raster_allocator: browser::MemoryAllocator,
    scroll: platform::ScrollPreferences,
    font_render: platform::font::FontRenderSettings,
    receiver: mpsc::Receiver<ImplCommand>,
    self_sender: TaskRunner<ImplCommand>,
    main: TaskRunner<Command>,
    document: Document,
    viewport: Viewport,
    raster_executor: Arc<dyn executor::Executor>,
    source: Arc<dyn BeginFrameSource>,
    frames: mpsc::Sender<window_runtime::Command>,
    // The browser host's input-acknowledgement endpoint (the
    // DispatchEventCallback this compositor thread runs).
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    visual_properties_ack: Arc<dyn Fn() + Send + Sync>,
    // The FrameRoute's CompositorFrameSinkSupport::client_needs_begin_frame_.
    subscription: Arc<FrameSubscription>,
) -> impl FnMut() -> Result<Next, RuntimeFailure> {
    browser_tracing::timeline::instant("__metadata", "thread_name", &|| {
        browser_tracing::timeline::json!({"name":"Compositor"})
    });
    let pump_pending = Arc::new(AtomicBool::new(false));
    let pump_generation = Arc::new(AtomicU64::new(0));
    let compositor_executor: Arc<dyn executor::Executor> = Arc::new(WakingExecutor::new(
        Arc::new(ImplThreadTaskRunner {
            sender: self_sender.clone(),
        }),
        self_sender.clone(),
        pump_pending.clone(),
        pump_generation.clone(),
        "CompositorExecutor.Task",
    ));
    let raster_executor: Arc<dyn executor::Executor> = Arc::new(WakingExecutor::new(
        raster_executor,
        self_sender.clone(),
        pump_pending.clone(),
        pump_generation.clone(),
        "RasterExecutor.Task",
    ));
    // The services passed to IImplCompositorEngine::Initialize when
    // ProxyMain's Initialize arrives; external Pages stop at
    // CompositorFrame and submit into the window-owned shared Viz service.
    let (services, clock) =
        browser::page::CompositorServices(compositor_executor, raster_executor, (engines.raster)(font_render, raster_allocator));
    let _ = main.send(Command::BindCompositorPresentationClock(clock));
    // ProxyImpl -> ProxyMain: the posted tasks reach the document queue; a
    // BeginMainFrame becomes its rendering opportunity with the physical
    // frame that produced it.
    let last_tick: Arc<Mutex<Option<BeginFrame>>> = Arc::new(Mutex::new(None));
    let to_main = {
        let main = Mutex::new(main.clone());
        let last_tick = last_tick.clone();
        browser::page::ImplToMainQueue::Posting(Arc::new(move |task| {
            let command = match task {
                compositor::ImplToMainTask::BeginMainFrame(state) => {
                    let frame = last_tick
                        .lock()
                        .unwrap()
                        .expect("ScheduledActionSendBeginMainFrame follows a physical BeginFrame");
                    Command::Main(MainThreadEvent::BeginMainFrame { frame, state })
                }
                task => Command::ProxyMain(task),
            };
            main.lock().unwrap().send(command).map_err(|mpsc::SendError(command)| match command {
                Command::Main(MainThreadEvent::BeginMainFrame { state, .. }) => {
                    compositor::ImplToMainTask::BeginMainFrame(state)
                }
                Command::ProxyMain(task) => task,
                _ => unreachable!("posted Proxy task"),
            })
        }))
    };
    let reclaim_sender = self_sender.clone();
    let reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync> =
        Arc::new(move |resources| {
            let _ = reclaim_sender.send(ImplCommand::Reclaim(resources));
        });
    let presentation_sender = self_sender.clone();
    let presentation_feedback: Arc<
        dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync,
    > = Arc::new(move |feedback| {
        let _ = presentation_sender.send(ImplCommand::PresentationFeedback(feedback));
    });
    let mut presentation = ImplPresentation::new(
        scroll,
        (engines.compositor)(),
        services,
        clock,
        frames,
        document,
        main.clone(),
        reclaim,
        viewport,
        visual_properties_ack,
        presentation_feedback,
        events.clone(),
    );
    let mut queued_commands = VecDeque::new();
    // The compositor thread's input-blocking task queue: a separate FIFO at
    // kHighestPriority that the sequence manager selects before the
    // normal-priority default queue at every task selection
    // (non_main_thread_scheduler_helper.cc:27-33). Only the control-priority
    // shutdown (`Stop`) outranks it.
    let mut input_blocking_commands: VecDeque<ImplCommand> = VecDeque::new();
    // Once input from a snapshot has run ahead of an already observed
    // BeginFrame, later arrivals cannot overtake that frame. Chromium's
    // CompositorThreadEventQueue similarly closes a batch at BeginFrame.
    let mut tick_due_after_input = false;
    let mut host_pan = HostPanFrame::default();
    let mut sampled_input = false;
    // Delayed tasks of this thread's task runner, held until due (the
    // sequence manager's delayed incoming queue for the compositor thread).
    let mut delayed_tasks: Vec<(Instant, executor::Task)> = Vec::new();
    // One nonblocking turn. Only the renderer waits for mail or a timer.
    move || {
        let now = Instant::now();
        let pan_deadline = match host_pan.poll(now) {
            FrameWait::Idle => None,
            FrameWait::Until(deadline) => Some(deadline),
            FrameWait::Ready(frame) => {
                queued_commands.push_front(ImplCommand::Tick(frame));
                None
            }
        };
        queued_commands.extend(receiver.try_iter());
        // Delayed posts wait in this runner's delayed queue; due ones join
        // the work queue in due order.
        let ready_at = Instant::now();
        for command in std::mem::take(&mut queued_commands) {
            match command {
                ImplCommand::RunTask {
                    due: Some(due),
                    task,
                } if due > ready_at => delayed_tasks.push((due, task)),
                command => queued_commands.push_back(command),
            }
        }
        if delayed_tasks.iter().any(|(due, _)| *due <= ready_at) {
            let (mut due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut delayed_tasks)
                .into_iter()
                .partition(|(due, _)| *due <= ready_at);
            delayed_tasks = waiting;
            due.stable_sort_by_key(|(due, _)| *due);
            queued_commands.extend(
                due.into_iter()
                    .map(|(_, task)| ImplCommand::RunTask { due: None, task }),
            );
        }
        if queued_commands.is_empty() && input_blocking_commands.is_empty() {
            let debounce = presentation.gestures.NextDebounceDeadline().map(|deadline| {
                let time = presentation.input_time(ready_at);
                let micros = deadline.ToInternalValue().saturating_sub(time.ToInternalValue());
                ready_at + Duration::from_micros(micros.max(0) as u64)
            });
            if debounce.is_some_and(|at| at <= ready_at) {
                queued_commands.push_back(ImplCommand::DebounceExpired);
            } else {
                let delayed = delayed_tasks.iter().map(|(at, _)| *at).min();
                return Ok(Next::Wait([pan_deadline, delayed, debounce].into_iter().flatten().min()));
            }
        }
        let now = presentation.input_time(Instant::now());
        presentation.expire_gesture_debounce(now, &main)?;

        // Source: cc/scheduler/compositor_priority_experiments.h and
        // content/renderer/input/input_handler_proxy.cc. Input on the impl
        // sequence outranks ordinary compositor tasks. BeginFrames do not
        // accumulate: when the sequence was busy only the newest physical
        // opportunity is useful. Executor wakeups are likewise level
        // triggered because Poll drains every currently posted cc command.
        // Proxy tasks keep their order (they are the main thread's posts).
        let drained = queued_commands.drain(..).collect::<Vec<_>>();
        let last_tick_index = drained
            .iter()
            .rposition(|pending| matches!(pending, ImplCommand::Tick(_)));
        if last_tick_index.is_some() {
            if let Some(stale) = host_pan.supersede() {
                presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
            }
        }
        let mut compact = VecDeque::with_capacity(drained.len());
        let mut has_pump = false;
        for (index, pending) in drained.into_iter().enumerate() {
            match pending {
                ImplCommand::InputBlocking(task) => {
                    input_blocking_commands.push_back(CompositorThreadCommand(task))
                }
                ImplCommand::Tick(frame) if Some(index) != last_tick_index => {
                    presentation.did_not_produce_frame(frame.source_id, frame.sequence_number);
                }
                ImplCommand::Pump if has_pump => {}
                ImplCommand::Pump => {
                    has_pump = true;
                    compact.push_back(ImplCommand::Pump);
                }
                ImplCommand::Wheel {
                    wheel,
                    queued_at,
                    samples,
                } => {
                    let mut incoming = Some((wheel, queued_at, samples));
                    for existing in compact.iter_mut().rev() {
                        let ImplCommand::Wheel {
                            wheel: previous,
                            queued_at: previous_at,
                            samples: previous_samples,
                        } = existing
                        else {
                            break;
                        };
                        let (next, next_at, next_samples) = incoming.as_ref().unwrap();
                        if matches!(previous.phase, WheelPhase::kNone | WheelPhase::kChanged)
                            && matches!(next.phase, WheelPhase::kNone | WheelPhase::kChanged)
                            && previous.CanCoalesce(next)
                            && previous.position == next.position
                            && previous.target_node_id == next.target_node_id
                            && (previous.delta.x + next.delta.x).is_finite()
                            && (previous.delta.y + next.delta.y).is_finite()
                        {
                            previous.delta.x += next.delta.x;
                            previous.delta.y += next.delta.y;
                            previous.native = next.native;
                            previous.timestamp = next.timestamp;
                            *previous_at = (*previous_at).min(*next_at);
                            *previous_samples = previous_samples.saturating_add(*next_samples);
                            incoming = None;
                        }
                        break;
                    }
                    if let Some((wheel, queued_at, samples)) = incoming {
                        compact.push_back(ImplCommand::Wheel {
                            wheel,
                            queued_at,
                            samples,
                        });
                    }
                }
                pending => compact.push_back(pending),
            }
        }
        queued_commands = compact;

        // A document replacement is an input-order barrier. Prioritized
        // input may run ahead of ordinary tasks within its original document,
        // but may not overtake that document's target teardown. Proxy tasks
        // are main-thread posts and keep their FIFO position.
        let input_boundary = queued_commands
            .iter()
            .position(|command| {
                matches!(
                    command,
                    ImplCommand::DocumentDetached { .. } | ImplCommand::Proxy(_)
                )
            })
            .unwrap_or(queued_commands.len());
        let pending_tick = queued_commands
            .iter()
            .take(input_boundary)
            .position(|command| matches!(command, ImplCommand::Tick(_)));
        let stop = queued_commands
            .iter()
            .position(|command| matches!(command, ImplCommand::Stop));
        let command = match (stop, input_blocking_commands.pop_front()) {
            (None, Some(command)) => command,
            (stop, input_blocking) => {
                if let Some(command) = input_blocking {
                    input_blocking_commands.push_front(command);
                }
                let urgent = stop
                    .or_else(|| tick_due_after_input.then_some(pending_tick).flatten())
                    .or_else(|| {
                        queued_commands
                            .iter()
                            .take(input_boundary)
                            .position(|command| matches!(command, ImplCommand::Wheel { .. }))
                    })
                    .unwrap_or(0);
                queued_commands
                    .remove(urgent)
                    .expect("selected queued impl command")
            }
        };
        if matches!(command, ImplCommand::Wheel { .. }) && pending_tick.is_some() {
            tick_due_after_input = true;
        } else if matches!(command, ImplCommand::Tick(_)) {
            tick_due_after_input = false;
        }
        // Hold the ticket through publication of the new subscription. Early
        // returns, detached documents and a closed mailbox also retire it.
        let _pending_input;
        match command {
            ImplCommand::BindTouchInput(router, filter) => {
                presentation.touch_router = Some(router);
                presentation.gesture_touch_action = Some(filter);
            }
            ImplCommand::InputBlocking(_) => {
                unreachable!("input-blocking tasks run from their own queue")
            }
            ImplCommand::WheelAck {
                document_generation,
                result,
            } => {
                if document_generation == presentation.input_document_generation {
                    presentation.gestures.OnWheelEventAck(result);
                }
            }
            ImplCommand::GestureAck {
                dispatch_id,
                result,
            } => {
                // CallCallback on the compositor thread
                // (widget_input_handler_manager.cc:1209-1218).
                presentation.ack_gesture(dispatch_id, InputEventResultSource::kMainThread, result);
            }
            ImplCommand::TouchArbitrationChanged(change) => {
                if let Some(router) = &presentation.touch_router {
                    router.TouchArbitrationChanged(change, presentation.input_document_generation);
                }
            }
            ImplCommand::Touch { mut touch, queued_at, samples, pending } => {
                let Some(router) = &mut presentation.touch_router else { return Ok(Next::Again) };
                let scale = browser::page::InputWidgetScale(presentation.input_scale);
                router.HitTestTouchEvent(&mut touch, |x, y| {
                    presentation.viewport.valid()
                        && presentation.compositor.as_mut().is_some_and(|cc| cc.NoTouchHandlerAt(x, y))
                });
                let Some((packet, ack)) = router.Admit(
                    &mut touch, queued_at, scale, presentation.input_document_generation,
                ) else { return Ok(Next::Again) };
                let contact = match touch.r#type {
                    TouchEventType::kStart if touch.points.len() == 1 => Some(true),
                    TouchEventType::kEnd if touch.points.len() == 1 => Some(false),
                    TouchEventType::kCancel => Some(false),
                    _ => None,
                };
                // Stop the old curve on the input sequence. The page still
                // decides whether the new contact may generate a tap or drag.
                if contact == Some(true) && presentation.gestures.fling_in_progress() {
                    if let Some(cancel) = router.TakePendingFlingCancel(ack.document_generation, scale)
                    {
                        presentation.handle_gesture(cancel, &main)?;
                    }
                }
                if let Some(down) = contact.filter(|_| presentation.compositor.is_some()) {
                    let widget_scale = Some(scale);
                    let stamp = if !down {
                        lift_time(&touch, queued_at)
                    } else {
                        touch.timestamp.unwrap_or(queued_at)
                    };
                    let time = presentation.clock.TimeTicks(stamp);
                    let result = presentation.compositor_input(
                        compositor::mutation::CompositorMutation::Input(
                            compositor::input::CompositorInput::TouchContact { down, time, widget_scale },
                        ),
                    )?;
                    // Use only a synchronous lift result. A delayed hit test
                    // must never attach old travel to another touch.
                    if let Some(end) = result.touch_pan_end {
                        presentation.gestures.TouchPanEnded(
                            ack.unique_touch_event_id, end.travel, end.stretched,
                        );
                    }
                    presentation.finish_gesture_input(result, &main)?;
                }
                sampled_input |= pending.is_some();
                let asynchronous = touch.compositor_nonblocking;
                _pending_input = host_pan.admit(
                    &touch, ack.document_generation, ack.unique_touch_event_id, pending,
                );
                if browser_tracing::enabled() {
                    browser_tracing::instant(
                        "input",
                        if asynchronous { "Touch.Async" } else { "Touch.Blocking" },
                        &[
                            ("id", ack.unique_touch_event_id as f64),
                            ("sample_time", touch.sample_time.unwrap_or_default()),
                        ],
                    );
                    browser_tracing::interval("input", "TouchAdmission",
                        touch.timestamp.unwrap_or(queued_at), Instant::now(), &[
                            ("samples", (touch.coalesced.len() + 1) as f64),
                            ("nonblocking", asynchronous as u8 as f64),
                        ]);
                }
                // InputRouterImpl::SendTouchEvent: keep the renderer's packet
                // in order even when this ACK does not wait for the document.
                let _ = main.send(Command::ExternalTouch { touch, packet, ack, queued_at, samples });
                if asynchronous {
                    presentation.ack_touch(ack, &main)?;
                    let _ = presentation.flush_frames()?;
                }
            }
            ImplCommand::TouchAck(ack) => {
                browser_tracing::instant(
                    "input",
                    "Touch.Ack",
                    &[("id", ack.unique_touch_event_id as f64)],
                );
                _pending_input = host_pan.ack(ack.document_generation, ack.unique_touch_event_id);
                presentation.ack_touch(ack, &main)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::DebounceExpired => {
                let now = presentation.input_time(Instant::now());
                presentation.expire_gesture_debounce(now, &main)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::DocumentDetached { generation } => {
                if let Some(stale) = host_pan.reset() {
                    presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
                }
                sampled_input = false;
                presentation.input_document_generation = generation;
                if let Some(router) = &mut presentation.touch_router {
                    router.Reset();
                }
                presentation.cursor_control = Default::default();
                // Retire target-bound input without publishing StopFling's
                // old synthetic WheelEnd to the new document owner.
                for ack in presentation.gestures.DocumentDetached() {
                    presentation.dispatch_gesture_ack(ack);
                }
            }
            ImplCommand::StopFling => {
                let now = presentation.input_time(Instant::now());
                let output = presentation.gestures.StopFling(now);
                presentation.deliver_fling_output(output, &main)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Stop => {
                if let Some(stale) = host_pan.reset() {
                    presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
                }
                presentation.event_timing_did_not_swap();
                presentation.stop_impl();
                subscription.subscribe(false);
                return Ok(Next::Stop);
            }
            ImplCommand::EventTimingRequests { requests } => {
                // Frames already produced before this request belong to the
                // preceding swap promises. Drain them before admitting it.
                let _ = presentation.flush_frames()?;
                presentation.pending_event_timing_requests.extend(requests);
            }
            ImplCommand::Proxy(task) => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.ProxyTask");
                match task {
                    // ProxyMain::InitializeOnImplThread (proxy_main.cc:80-89).
                    compositor::MainToImplTask::Initialize { completion, init } => {
                        presentation.initialize_impl(
                            init,
                            to_main.clone(),
                        )?;
                        completion.Signal();
                    }
                    // ProxyMain::Stop -> DestroyProxyImplOnImplThread
                    // (proxy_main.cc:916-946).
                    compositor::MainToImplTask::Stop { completion } => {
                        presentation.event_timing_did_not_swap();
                        presentation.stop_impl();
                        completion.Signal();
                    }
                    task => {
                        let result = presentation.run_main_thread_task(task)?;
                        presentation.gesture_acks(&result.gesture_acks);
                        presentation.deliver_input_effects(result.effects, &main);
                        let _ = presentation.flush_frames()?;
                    }
                }
            }
            ImplCommand::MainFrameFinished {
                content,
                child_frames,
                input_scale,
                redraw,
            } => {
                presentation.main_frame_finished(content, child_frames, input_scale, redraw)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Pump => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.Pump");
                // Keep the wake marked pending for the entire Poll. Chromium
                // coalesces origin-sequence wakeups and posts one follow-up
                // only when work arrived after the drain began.
                let observed_generation = pump_generation.load(Ordering::Acquire);
                let result = presentation.pump()?;
                presentation.gesture_acks(&result.gesture_acks);
                presentation.deliver_input_effects(result.effects, &main);
                let _ = presentation.flush_frames()?;
                pump_pending.store(false, Ordering::Release);
                if pump_generation.load(Ordering::Acquire) != observed_generation
                    && !pump_pending.swap(true, Ordering::AcqRel)
                    && self_sender.send(ImplCommand::Pump).is_err()
                {
                    pump_pending.store(false, Ordering::Release);
                }
            }
            ImplCommand::CopyOutputFence => {
                // InputHandlerProxy and ProxyMain live on different sequences.
                // Forwarding the fence from here preserves every earlier impl
                // input/callback before the document asks cc for the capture
                // transaction.
                presentation.copy_output_redraw_pending = true;
                let _ = main.send(Command::CopyOutputFence);
            }
            ImplCommand::PresentationFeedback(feedback) => {
                // Keep the platform timestamp, interval, failure and flags
                // intact. WidgetPresentationTiming, on the document owner,
                // resolves only valid successful presentation feedback.
                let _ = main.send(Command::EventTimingDidPresent(feedback));
                let result = presentation.receive_presentation_feedback(feedback)?;
                presentation.gesture_acks(&result.gesture_acks);
                presentation.deliver_input_effects(result.effects, &main);
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::RunTask { task, .. } => task(),
            ImplCommand::Reclaim(resources) => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.Reclaim");
                presentation.reclaim_resources(resources)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Tick(frame) => {
                if host_pan.defer(frame, Instant::now()) {
                    browser_tracing::instant(
                        "input",
                        "Touch.Defer",
                        &[("id", frame.sequence_number as f64)],
                    );
                    return Ok(Next::Again);
                }
                let has_input = std::mem::take(&mut sampled_input);
                let _frame_scope = browser_tracing::enabled().then(|| {
                    browser_tracing::scope(browser_tracing::Context {
                        source_id: frame.source_id,
                        frame_id: frame.sequence_number,
                        ..Default::default()
                    })
                });
                let _impl_trace = browser_tracing::span("compositor", "Impl.Tick");
                *last_tick.lock().unwrap() = Some(frame);
                let now = presentation.input_time(frame.frame_time);
                let output = presentation.gestures.ProgressFlingOnFrame(
                    now, &frame.args, frame.animation_tick,
                );
                presentation.deliver_fling_output(output, &main)?;
                if presentation.needs_begin_frames && presentation.compositor.is_some() {
                    let result = presentation.begin_physical_frame(frame.args, has_input)?;
                    presentation.gesture_acks(&result.gesture_acks);
                    presentation.deliver_input_effects(result.effects, &main);
                } else {
                    // cc does not observe BeginFrames, so it will neither
                    // submit nor ack this one. In Chromium the expectation
                    // and the delivery are one decision on the Viz thread
                    // (CompositorFrameSinkSupport::OnBeginFrame); here the
                    // route read the previous turn's SetNeedsBeginFrame, so
                    // close an expectation it may have posted with a
                    // no-damage ack instead of leaving the display waiting
                    // until its regular deadline.
                    presentation.did_not_produce_frame(frame.source_id, frame.sequence_number);
                }
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Gesture {
                mut gesture,
                queued_at,
                samples,
            } => {
                // As for generated touch gestures, scale the anchor only after
                // hit testing and translating from window to widget DIPs.
                if gesture.IsTouchpadZoomEvent() {
                    gesture.SetFrameScale(browser::page::InputWidgetScale(presentation.input_scale).recip());
                }
                if browser_tracing::enabled() {
                    browser_tracing::interval(
                        "input",
                        "InputOwnerQueue",
                        queued_at,
                        Instant::now(),
                        &[("samples", samples as f64)],
                    );
                }
                presentation.handle_gesture(gesture, &main)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::InputHandler(task) => {
                let input = match task {
                    browser::page::CompositorThreadTask::ImplInput(input) => {
                        browser::page::ImplInput(input)
                    }
                    browser::page::CompositorThreadTask::GestureScroll(gesture) => {
                        browser::page::GestureCompositorInput(&gesture)?
                    }
                    _ => unreachable!("input-handler task"),
                };
                let result = presentation
                    .continue_compositor_mutation(compositor::mutation::CompositorMutation::Input(input))?;
                assert!(
                    result.dom_ack.is_none(),
                    "source continuation cannot redispatch its DOM wheel"
                );
                presentation.finish_gesture_input(result, &main)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Wheel {
                mut wheel,
                queued_at,
                samples,
            } => {
                let _input_scope = browser_tracing::enabled().then(|| {
                    browser_tracing::scope(browser_tracing::Context {
                        input_id: browser_tracing::instant_id(queued_at),
                        ..Default::default()
                    })
                });
                let owner_started = Instant::now();
                browser_tracing::interval(
                    "input",
                    "InputOwnerQueue",
                    queued_at,
                    owner_started,
                    &[("samples", samples as f64)],
                );
                let mut input_trace = browser_tracing::span("input", "CompositorWheel");
                input_trace.set("samples", samples as f64);
                input_trace.set("delta_x", wheel.delta.x);
                input_trace.set("delta_y", wheel.delta.y);
                input_trace.set(
                    "phase",
                    match wheel.phase {
                        WheelPhase::kNone => 0.0,
                        WheelPhase::kBegan => 1.0,
                        WheelPhase::kChanged => 2.0,
                        WheelPhase::kEnded => 3.0,
                        WheelPhase::kCancelled => 4.0,
                    },
                );
                let result = presentation.wheel(&wheel)?;
                input_trace.set("compositor_owned", result.compositor_owned as u8 as f64);
                input_trace.set("submitted", result.submitted as u8 as f64);
                wheel.compositor_owned = result.compositor_owned;
                wheel.compositor_nonblocking = result.dom_ack.is_none();
                if let Some(request) = result.dom_ack {
                    wheel.compositor_ack.push(request);
                }
                // Blocking raw wheel awaits its canonical DOM ack. The
                // gesture and any main-thread hit-test callback return to this
                // same impl InputHandler; no main-thread offset fallback runs.
                presentation.gesture_acks(&result.gesture_acks);
                let _ = main.send(Command::ExternalWheel {
                    document_generation: presentation.input_document_generation,
                    wheel,
                    queued_at,
                    samples,
                    effects: result.effects,
                });
                // InputHandler mutates the resident active tree immediately,
                // but an input callback is not a BeginFrame lifecycle.  In
                // Chromium, InputHandlerProxy can forward a compositor frame
                // which cc already produced, while a pending main-tree commit
                // remains scheduled for its BeginFrame.  Calling publish()
                // here also commits that pending PaintArtifact and can keep
                // the impl sequence inside commit/raster work for tens of
                // milliseconds while newer wheel samples queue behind it.
                // Forward only output already produced by this input; Tick or
                // the scheduler Pump owns the pending commit.
                //
                // Source: content/renderer/input/input_handler_proxy.cc;
                //         cc/trees/proxy_impl.cc ScheduledActionDraw.
                let _ = presentation.flush_frames()?;
            }
        }
        // Main-thread hit-test requests of outputs not returned to an input
        // call (the ProxyImpl -> ProxyMain notifications are posted tasks).
        let leftover = presentation.take_input_result(false);
        presentation.deliver_input_effects(leftover.effects, &main);
        if presentation.needs_pump()
            && !pump_pending.swap(true, Ordering::AcqRel)
            && self_sender.send(ImplCommand::Pump).is_err()
        {
            pump_pending.store(false, Ordering::Release);
        }
        let wants_begin_frame =
            presentation.needs_begin_frames || presentation.gestures.fling_in_progress();
        // LayerTreeFrameSink::SetNeedsBeginFrame reaching
        // CompositorFrameSinkSupport (client_needs_begin_frame_), which
        // decides whether Viz expects this surface to answer a BeginFrame.
        subscription.subscribe(wants_begin_frame && presentation.compositor.is_some());
        if wants_begin_frame {
            source.request_begin_frame();
        }
        Ok(Next::Again)
    }
}
// Each Page has its own instance of the existing task-selection engine.
// Rendering opportunities keep priority over ordinary resource/parser tasks;
// the transport pump only blocks and delivers typed commands.
struct DocumentQueue {
    engine: event_loop::EventLoopEngine<Command, MainThreadEvent>,
    token: u64,
    task_queued: bool,
    collection_queued: bool,
    javascript_collection_queued: bool,
    resize_queued: bool,
    pending_resize: Option<ResizeRequest>,
    patches_queued: bool,
    pending_patches: Vec<(Option<u64>, Patch)>,
}
struct SelectedCommand(Option<Command>);
impl event_loop::EventLoopExecutor<Command, MainThreadEvent> for SelectedCommand {
    type Error = std::convert::Infallible;
    fn RunTask(
        &mut self,
        _: event_loop::ExecutionContextId,
        _: event_loop::TaskPriority,
        command: Command,
    ) -> Result<(), Self::Error> {
        self.0 = Some(command);
        Ok(())
    }
    fn UpdateRendering(
        &mut self,
        _: event_loop::ExecutionContextId,
        frame: MainThreadEvent,
    ) -> Result<(), Self::Error> {
        self.0 = Some(Command::Main(frame));
        Ok(())
    }
}
impl DocumentQueue {
    #[cfg(test)]
    fn new() -> Self {
        Self::new_in(Default::default())
    }

    fn new_in(owner: crate::MemoryAllocator) -> Self {
        let mut queue = Self {
            engine: event_loop::EventLoopEngine::new_in(owner),
            token: 0,
            task_queued: false,
            collection_queued: false,
            javascript_collection_queued: false,
            resize_queued: false,
            pending_resize: None,
            patches_queued: false,
            pending_patches: Vec::new(),
        };
        queue.ordinary();
        queue
    }
    fn ordinary(&mut self) {
        if !self.task_queued {
            self.task_queued = true;
            self.post(Command::Task);
        }
    }
    fn collection(&mut self) {
        if !self.collection_queued && foundation::IsLayoutHeapCollectionRequested() {
            self.schedule_collection(Instant::now());
        }
    }
    fn javascript_collection(&mut self, requested: bool) {
        if !self.javascript_collection_queued && requested {
            self.javascript_collection_queued = true;
            self.post(Command::CollectJavaScriptHeap);
        }
    }
    fn post(&mut self, command: Command) {
        use event_loop::*;
        let now = Instant::now();
        let command = match command {
            Command::Resize(resize) => {
                if let Some(pending) = &mut self.pending_resize {
                    pending.merge(resize);
                } else {
                    self.pending_resize = Some(resize);
                }
                if self.resize_queued {
                    return;
                }
                self.resize_queued = true;
                Command::ResizeTask
            }
            Command::Patch(mut patches) => {
                self.pending_patches.append(&mut patches);
                if self.patches_queued {
                    return;
                }
                self.patches_queued = true;
                Command::Patch(Vec::new())
            }
            command => command,
        };
        if let Command::Main(event) = command {
            self.engine.Apply(
                EventLoopMutation::BeginMainFrame {
                    context: ExecutionContextId(1),
                    frame: event,
                },
                now,
            );
        } else {
            let priority = match &command {
                Command::CollectLayoutHeap | Command::CollectJavaScriptHeap => {
                    TaskPriority::Background
                }
                Command::Task | Command::Wake => TaskPriority::Normal,
                _ => TaskPriority::UserBlocking,
            };
            self.post_task(command, priority, None, now);
        }
    }
    fn post_task(
        &mut self,
        command: Command,
        priority: event_loop::TaskPriority,
        ready_at: Option<Instant>,
        now: Instant,
    ) -> event_loop::TaskToken {
        use event_loop::*;
        self.token += 1;
        let token = TaskToken(self.token);
        // The Page's own task turn (frame task queues: DOM manipulation,
        // timers, networking, posted messages) and loading completions are
        // deferrable for rendering after discrete input; DevTools evaluation
        // (kInternalInspector), input, resize and GC are not
        // (FrameSchedulerImpl::ComputeCanBeDeferredForRendering).
        let deferrable_for_rendering = matches!(command, Command::Task | Command::Wake);
        self.engine.Apply(
            EventLoopMutation::PostTask(ScheduledTask {
                token,
                context: ExecutionContextId(1),
                priority,
                ready_at,
                deferrable_for_rendering,
                payload: command,
            }),
            now,
        );
        token
    }
    fn schedule_collection(&mut self, now: Instant) {
        // cppgc posts its foreground incremental sweeper immediately at
        // kUserVisible priority and also posts a delayed kUserBlocking
        // fallback.  This single-owner heap needs only the first path: input
        // and rendering still run before Normal tasks, while continuous input
        // cannot cancel and perpetually postpone collection.
        self.post_task(
            Command::CollectLayoutHeap,
            event_loop::TaskPriority::Normal,
            None,
            now,
        );
        self.collection_queued = true;
    }
    /// Select one complete task without parking the renderer thread.
    /// Only the thread dispatcher waits, across all registered Pages.
    fn next(
        &mut self,
        receiver: &mpsc::Receiver<Command>,
        task_deadline: Option<Instant>,
    ) -> Result<Command, Next> {
        use event_loop::WakeRequest;
        // Admit pending input before selecting ordinary work. A resource
        // completion is a distinct task, even when a Task is already queued.
        loop {
            match receiver.try_recv() {
                Ok(Command::Stop) | Err(mpsc::TryRecvError::Disconnected) => return Err(Next::Stop),
                Ok(command) => self.post(command),
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let now = Instant::now();
        if task_deadline.is_some_and(|at| at <= now) {
            self.ordinary();
        }
        let mut selected = SelectedCommand(None);
        let wake = self.engine.OnWake(now, &mut selected).unwrap();
        let Some(command) = selected.0 else {
            // A queued Task may be deferred until discrete input gets a
            // frame. Its expired timer must not spin the shared thread.
            let timer = task_deadline.filter(|_| !self.task_queued);
            return Err(match wake {
                WakeRequest::Now => Next::Again,
                WakeRequest::At(at) => Next::Wait(Some(timer.map_or(at, |t| t.min(at)))),
                WakeRequest::None => Next::Wait(timer),
                WakeRequest::Stop => Next::Stop,
            });
        };
        if matches!(command, Command::Task) {
            self.task_queued = false;
        } else if matches!(command, Command::CollectLayoutHeap) {
            self.collection_queued = false;
        } else if matches!(command, Command::CollectJavaScriptHeap) {
            self.javascript_collection_queued = false;
        } else if matches!(command, Command::ResizeTask) {
            self.resize_queued = false;
            self.ordinary();
            return Ok(Command::Resize(
                self.pending_resize
                    .take()
                    .expect("queued resize owns a viewport"),
            ));
        } else if matches!(command, Command::Patch(_)) {
            self.patches_queued = false;
            self.ordinary();
            return Ok(Command::Patch(std::mem::take(&mut self.pending_patches)));
        } else if matches!(command, Command::Wake) {
            // The completion itself is Page's ordinary task. Work
            // left by the bounded turn can enqueue its own next wake.
        } else {
            self.ordinary();
        }
        Ok(command)
    }
}
struct Client {
    #[cfg(feature = "cdp")]
    agents: Rc<DocumentTools>,
    #[cfg(feature = "cdp")]
    inspector: Arc<crate::inspection::Inspector>,
    document_sender: TaskRunner<Command>,
    controls: bool,
    accepts_load_drops: bool,
    services: Arc<platform::host::WindowServices>,
    document: Document,
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    reporter: ErrorReporter,
    /// DevTools' drag interception state shared with the document loop.
    #[cfg(feature = "cdp")]
    devtools_drag: Rc<RefCell<crate::controller::devtools_drag::DevToolsDragShared>>,
}

fn loading_wake_callback(wake: TaskRunner<Command>) -> loader::network::URLWakeCallback {
    Arc::new(move || {
        // Resource and compilation completions are distinct networking/
        // worker tasks in Chromium. Page intentionally admits one loading
        // completion per task, so coalescing callbacks here can strand every
        // ready operation except the one that bounded turn happens to poll.
        let _ = wake.send(Command::Wake);
    })
}

impl WebViewClient for Client {
    fn ScriptTerminationSignal(&self) -> Option<Arc<AtomicBool>> {
        Some(self.reporter.terminate_script.clone())
    }
    fn DidDispatchClick(&mut self, source_document: u128, target_node_id: u64) {
        if self.controls {
            let _ = self.document_sender.send(Command::ClickActivated {
                source_document,
                target_node_id,
            });
        }
    }
    fn DidEventHandlerChromeEffect(&mut self, effect: browser::page::EventHandlerChromeEffect) {
        (self.events)(self.document, Event::EventHandlerChrome(effect));
    }

    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<
        interaction::embedder::event_handler::NativeKeyboardModifiers,
        &'static str,
    > {
        self.services.input.modifiers()
    }
    fn DidChangeValidationMessageVisibility(
        &mut self,
        event: browser::page::ValidationMessageVisibility,
    ) {
        (self.events)(self.document, Event::ValidationMessageVisibility(event));
    }
    fn DidChangeValidationMessage(&mut self, update: browser::page::ValidationMessageUpdate) {
        (self.events)(self.document, Event::ValidationMessage(update));
    }
    /// WebViewImpl::OpenPagePopup (web_view_impl.cc): the browser creates
    /// the popup widget for the content Page's InternalPopupMenu. Browser UI
    /// Pages (controls) own no select popups.
    fn OpenPopupMenu(&mut self, request: &interaction::embedder::popup::PopupMenuRequest) -> bool {
        if self.controls {
            return false;
        }
        (self.events)(self.document, Event::OpenPopupMenu(Arc::new(request.clone())));
        true
    }
    fn ClosePopupMenu(&mut self, document: u128, select: u64) {
        (self.events)(self.document, Event::ClosePopupMenu { document, select });
    }

    fn EnumerateDroppedDirectory(
        &self,
        request: browser::page::DirectoryEnumerationRequest,
    ) -> bool {
        let sender = self.document_sender.clone();
        let directory = request.directory.clone();
        directory.EnumerateDirectory(Box::new(move |files| {
            let _ = sender.send(Command::DirectoryFilesChosen(
                browser::page::DirectoryEnumerationResult { request, files },
            ));
        }));
        true
    }
    /// InspectorPageAgent::FileChooserOpened (inspector_page_agent.cc:
    /// 1902-1916): while DevTools intercepts the chooser,
    /// Page.fileChooserOpened is reported and the dialog suppressed (and
    /// cancelled when asked). Browser UI Pages are not inspected.
    #[cfg(feature = "cdp")]
    fn FileChooserOpened(
        &self,
        probe: browser::page::FileChooserOpenedProbe,
    ) -> interaction::embedder::file_chooser::FileChooserProbe {
        if self.controls {
            return Default::default();
        }
        // IdentifiersFactory::FrameId: "1" is the main frame, the frame
        // token names a child frame (Page.navigate's frameId).
        let frame_id = if probe.is_main_frame {
            "1".to_owned()
        } else {
            probe.frame.to_string()
        };
        let interception =
            self.inspector.report_file_chooser_opened(&frame_id, probe.multiple, Some(probe.input));
        interaction::embedder::file_chooser::FileChooserProbe {
            suppressed: interception.enabled,
            canceled: interception.cancel,
        }
    }
    /// InspectorPageAgent::DidClearDocumentOfWindowObject
    /// (inspector_page_agent.cc): the Page.addScriptToEvaluateOnNewDocument
    /// scripts, for the main frame and child frames alike. Browser UI Pages
    /// are not inspected.
    #[cfg(feature = "cdp")]
    fn ScriptsToEvaluateOnNewDocument(
        &self,
        _frame: u64,
        _is_main_frame: bool,
    ) -> Vec<browser::page::ScriptToEvaluateOnNewDocument> {
        if self.controls {
            return Vec::new();
        }
        self.inspector.scripts_to_evaluate_on_new_document()
            .into_iter()
            .map(|script| browser::page::ScriptToEvaluateOnNewDocument {
                identifier: script.identifier,
                source: script.source,
                world_name: script.world_name,
            })
            .collect()
    }
    /// WebContentsDelegate::RunFileChooser → FileSelectHelper: the platform
    /// dialog runs off the document sequence (`crate::controller::file_chooser`).
    /// Browser UI Pages own no file inputs that open choosers.
    fn RunFileChooser(&self, request: browser::page::RunFileChooserRequest) -> bool {
        if self.controls {
            return false;
        }
        crate::controller::file_chooser::run(request, &self.services, self.document_sender.clone());
        true
    }
    /// WebContentsDelegate::OpenColorChooser: the host's color chooser runs
    /// off the document sequence (`crate::controller::color_chooser`), or DevTools
    /// holds it. Browser UI Pages own no color inputs that open choosers.
    fn RunColorChooser(&self, request: browser::page::RunColorChooserRequest) -> bool {
        if self.controls {
            return false;
        }
        crate::controller::color_chooser::run(request, &self.services, self.document_sender.clone(),
            #[cfg(feature = "cdp")]
            &self.inspector,
        );
        true
    }
    fn StartSystemDrag(
        &self,
        request: interaction::embedder::drag::SystemDragRequest,
    ) -> interaction::embedder::drag::SystemDragSupport {
        use interaction::embedder::drag::SystemDragSupport;
        let support = self.services.drag_support.as_ref()
            .map_or(SystemDragSupport::Unsupported, |support| support(&request));
        if support == SystemDragSupport::Supported {
            (self.events)(
                self.document,
                Event::StartSystemDrag(platform::host::drag::Start {
                    document: self.document,
                    request: Arc::new(request),
                    origin: (0., 0.),
                    reply: {
                        let sender = self.document_sender.clone();
                        Arc::new(move |result| {
                            let _ = sender.send(Command::SystemDragEnded(result));
                        })
                    },
                }),
            );
            return support;
        }
        // Without a native drag window every mouse press reaches this Page
        // through the DevTools protocol: InputHandler::StartDragging
        // intercepts a drag its mouse press started (input_handler.cc:
        // 1583-1590) and emulates it (crate::controller::devtools_drag).
        #[cfg(feature = "cdp")]
        if self.services.drag_support.is_none() && self.devtools_drag.borrow_mut().Intercept(request) {
            return SystemDragSupport::Supported;
        }
        SystemDragSupport::Unsupported
    }
    fn DidAutoscroll(
        &mut self,
        effect: interaction::embedder::event_handler::AutoscrollHostEffect,
    ) {
        (self.events)(self.document, Event::Autoscroll(effect));
    }
    fn DidChangeTopFixedColor(&mut self, color: Option<foundation::Color>) {
        (self.events)(self.document, Event::TopFixedColor(color.map(|c| c.Rgb())));
    }
    fn DidChangeCursor(&mut self, cursor: interaction::output::Cursor) {
        (self.events)(self.document, Event::CursorChanged(cursor));
    }
    fn AcceptsLoadDrops(&self) -> bool {
        self.accepts_load_drops
    }
    fn DidRequestAuxiliaryNavigationTarget(
        &mut self,
        request: &browser::page::AuxiliaryNavigationTargetRequest,
    ) {
        (self.events)(
            self.document,
            Event::AuxiliaryNavigationTarget(request.clone()),
        );
    }
    fn DidPresentFrame(
        &mut self,
        frame: &browser::page::PageFrame,
        artifact: &browser::page::PaintArtifact,
    ) {
        browser_tracing::instant(
            "paint",
            "DocumentPaintArtifact",
            &[
                ("tab_id", self.document.0 as f64),
                ("document_generation", self.document.1 as f64),
                ("content_sequence", frame.sequence as f64),
                (
                    "content_recording_revision",
                    artifact.recording_revision as f64,
                ),
                ("display_items", artifact.items.len() as f64),
            ],
        );
    }
}
impl WebLocalFrameClient for Client {
    /// PermissionControllerImpl: a DevTools permission override for the
    /// origin decides; otherwise ClipboardPermissionContext grants a
    /// sanitized write made with a user gesture.
    #[cfg(feature = "cdp")]
    fn ClipboardPermissionGranted(&self, origin: &str, write: bool, has_user_gesture: bool) -> bool {
        let read_write = self.inspector.permission_override(origin, "clipboardReadWrite");
        if !write {
            return read_write == Some(true);
        }
        match self.inspector.permission_override(origin, "clipboardSanitizedWrite") {
            Some(granted) => granted || read_write == Some(true),
            None => read_write == Some(true) || has_user_gesture,
        }
    }
    fn CaptureMouseEventsToWidget(&mut self, capture: bool) {
        (self.events)(self.document, Event::CaptureMouseEventsToWidget(capture));
    }
    fn ReadPrimarySelection(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.services.clipboard.ReadPrimarySelection()
    }
    fn ReadClipboard(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.services.clipboard.ReadClipboard()
    }
    fn WriteClipboard(
        &self,
        snapshot: &interaction::embedder::editing::PrimaryClipboardSnapshot,
    ) -> Result<
        (),
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.services.clipboard.WriteClipboard(snapshot)
    }
    fn DidRequestDropNavigation(&mut self, request: &browser::page::DropNavigationRequest) {
        (self.events)(self.document, Event::DropNavigate(request.clone()));
    }
    fn DidRequestNavigation(&mut self, request: &browser::page::NavigationRequest) {
        (self.events)(self.document, Event::Navigate(request.clone()));
    }
    fn DidRequestHistoryNavigation(&mut self, delta: i32) {
        (self.events)(self.document, Event::HistoryNavigation(delta));
    }
    fn DidCommit(&mut self, url: &str) {
        if !url.starts_with("data:") {
            *self.reporter.url.lock().unwrap() = url.into();
        }
    }
    #[cfg(feature = "cdp")]
    fn DidInstallFrame(&mut self, id: u64, parent: Option<u64>, url: &str, name: &[u16], mime: String, navigation: Option<std::time::Instant>) {
        // DidCreateNewDocument also runs for a JavaScript URL replacement
        // (render_frame_impl.cc:4201–4219). Retire the old document's node
        // and Runtime handles before publishing the new execution context.
        if parent.is_none() {
            self.agents.document_updated(&self.inspector);
        }
        if self.controls || self.document.0 == crate::mount::MOUNTED { return }
        self.inspector.frame_committed(crate::inspection::FrameInfo {
            id, parent, url: url.into(), name: String::from_utf16_lossy(name), mime,
            loader: navigation.map(|at| browser_tracing::timeline::navigation_id(id, at)).unwrap_or_default(),
            origin: url::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default(),
        });
    }
    #[cfg(feature = "cdp")]
    fn DidRemoveFrame(&mut self, id: u64) { self.inspector.frame_removed(id); }
    #[cfg(feature = "cdp")]
    fn DidDOMContentLoaded(&mut self) { self.inspector.dom_content_loaded(); }
    fn DocumentGeneration(&self) -> Option<u64> { Some(self.document.1) }
    fn DidCommitSameDocument(&mut self, url: &str) {
        if !url.starts_with("data:") {
            *self.reporter.url.lock().unwrap() = url.into();
        }
        #[cfg(feature = "cdp")]
        self.inspector.within_document(url);
    }
    fn DidCommitHistory(
        &mut self,
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    ) {
        (self.events)(self.document, Event::HistoryCommitted { item, load_type });
    }
    fn DidUpdateHistoryState(&mut self, item: Arc<navigation_history::HistoryItemSnapshot>) {
        (self.events)(self.document, Event::HistoryStateUpdated(item));
    }
    fn DidCommitChildHistory(
        &mut self,
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    ) {
        (self.events)(
            self.document,
            Event::ChildHistoryCommitted { item, load_type },
        );
    }
    fn DidFinishLoad(&mut self) {
        #[cfg(feature = "cdp")]
        self.inspector.load_event_fired();
    }
    fn DidFail(&mut self, message: &str) {
        // A script interrupted during document loading can unwind here too.
        if self.reporter.terminate_script.load(Ordering::Acquire) {
            return;
        }
        self.reporter.emit(
            self.reporter
                .event("navigation", "error", message.into(), None),
        );
    }
    fn DidFailResource(&mut self, url: &str, message: &str) {
        // A failed subresource is reported only as a network-source error
        // ConsoleMessage: FrameConsole::ReportResourceResponseReceived
        // (frame_console.cc:102-119) for an HTTP status >= 400, whose text
        // the ResourceLoader already carries, and FrameConsole::DidFailLoading
        // (frame_console.cc:121-155) otherwise: "Failed to load resource"
        // plus the error's description, never for a cancellation.
        if message == "resource load cancelled" {
            return;
        }
        let text = if message.starts_with("Failed to load resource") {
            message.to_owned()
        } else if message.is_empty() {
            "Failed to load resource".to_owned()
        } else {
            format!("Failed to load resource: {message}")
        };
        #[cfg(feature = "cdp")]
        self.inspector.report_log("network", &text, url);
        self.reporter
            .console_message("network", "error", text, Some(url.into()));
    }
    #[cfg(feature = "cdp")]
    fn DidChangeDOM(&self, document: &dom::Document, mutation: &dom::dom_mutation::DOMMutation) {
        if self.inspector.enabled(crate::inspection::Domain::Dom) {
            crate::controller::devtools_host::document::mutation(&self.agents, &self.inspector, document, mutation);
        }
    }
    #[cfg(feature = "cdp")]
    fn ResourceObserver(&self) -> Option<Rc<dyn browser::browser_context::ResourceObserver>> {
        if self.controls || self.document.0 == crate::mount::MOUNTED {
            return None;
        }
        Some(Rc::new(crate::controller::devtools_host::network::Observer(self.inspector.clone())))
    }
    #[cfg(feature = "cdp")]
    fn ConsoleSink(&self) -> Option<javascript::javascript_runtime::ConsoleSink> {
        if self.controls || self.document.0 == crate::mount::MOUNTED {
            return None;
        }
        Some(crate::controller::devtools_host::runtime::console(&self.inspector))
    }
    fn DidReportScriptError(
        &mut self,
        error: &javascript::javascript_runtime::JavaScriptException,
    ) {
        // An interrupt while unwinding a closed Page is not a script error
        // for the next document or its inspector.
        if self.reporter.terminate_script.load(Ordering::Acquire) {
            return;
        }
        #[cfg(feature = "cdp")]
        self.inspector.report_exception(&error.message, &error.source_name, error.line.saturating_sub(1), error.column.saturating_sub(1), &error.stack);
        let mut event = self.reporter.event(
            "script",
            "exception",
            error.message.clone(),
            Some(error.source_name.clone()),
        );
        event.stack = (!error.stack.is_empty()).then(|| error.stack.clone());
        self.reporter.emit(event);
    }
}
/// InspectorDOMAgent::setFileInputFiles (inspector_dom_agent.cc:1789-1811)
/// on this Page: the node is a DOM node id of the frame's current Document
/// or, as a Rechrom extension, the `id` attribute of a main-frame element.
/// A webkitdirectory input's directory is enumerated off this sequence and
/// applied when the enumeration returns.
#[cfg(feature = "cdp")]
fn set_file_input_files(
    services: &platform::host::WindowServices,
    page: &mut Page,
    request: crate::inspection::FileInputFiles,
    wake: &TaskRunner<Command>,
) -> Result<(), String> {
    let (frame, input) = match (request.backend_node_id, &request.element_id) {
        (Some(node), _) => (request.frame_id, node),
        (None, Some(id)) => (
            None,
            crate::controller::page_dom::find_id(page, id).ok_or("Could not find node with given id")?,
        ),
        (None, None) => return Err("Either backendNodeId or elementId must be specified".into()),
    };
    match page
        .SetFileInputFiles(frame, input, request.files)
        .map_err(|error| error.to_string())?
    {
        browser::page::SetFileInputFilesOutcome::Done => Ok(()),
        browser::page::SetFileInputFilesOutcome::NotFileInput => {
            Err("Node is not a file input element".into())
        }
        browser::page::SetFileInputFilesOutcome::EnumerateDirectory { directory } => {
            crate::controller::file_chooser::enumerate_for_input(services, frame, input, directory, wake.clone());
            Ok(())
        }
    }
}
fn apply_patch(
    page: &mut Page,
    controls: &mut crate::controller::chrome::controls::Controls,
    params: &Params,
    patch: &Patch,
) -> io::Result<bool> {
    let id: &str = match patch {
        Patch::SubtreeRetired => return Ok(true),
        Patch::InstallHost(host) => {
            // This capability comes exclusively from the mount request. A
            // matching HTML tag in a tab or subframe cannot acquire it.
            if params.document.0 != crate::mount::MOUNTED || !params.scripting {
                return Err(io::Error::other("mounted host requires scripting"));
            }
            if find_id(page, "rechrom-host").is_none() {
                return Ok(false);
            }
            let host = host.clone();
            page.RunNativeScript("rechrom-host", |window| {
                let port = window.document().get_element_by_id("rechrom-message")
                    .ok_or_else(|| io::Error::other("missing mounted page message port"))?;
                let input = port.clone();
                port.add_event_listener("rechrom-message", move |_| {
                    if let Some(message) = input.value() {
                        host(&message);
                    }
                })
            })?;
            // A trusted tool can identify its own cost without guessing from
            // the order of page allocations or changing the accounting tree.
            let owner = page.memory_allocator().id().map(|id| id.to_string()).unwrap_or_default();
            page.Evaluate(&format!("globalThis.RechromHost.ready({owner})"), "browser:host-ready")?;
            return Ok(true);
        }
        Patch::Panel(model) => {
            // Installation belongs to the trusted WebContents patch below.
            // Keep the script's DOM writes in this single root revision.
            let Some(changes) = controls.panel_events.changed(model.clone()) else {
                return Ok(false);
            };
            for change in changes {
                if !apply_patch(page, controls, params, &change)? {
                    return Err(io::Error::other("missing browser panel element"));
                }
            }
            return Ok(true);
        }
        Patch::WebContents { target, binding } => {
            if !params.controls || params.document != crate::controller::TOOLBAR {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "not the browser Page",
                ));
            }
            if controls.contents.is_none() {
                // The parser may yield after <web-contents> but before the
                // panel and its script. Retry this patch when the entry exists.
                if crate::controller::page_dom::find_id(page, "controls").is_none() {
                    return Ok(false);
                }
                let Some(element) = crate::controller::page_dom::find_web_contents(page, "content") else {
                    return Ok(false);
                };
                let mut host = crate::controller::chrome::browser_host::BrowserHost::new(params.events.clone());
                controls.contents = Some(web_contents::WebContentsElement::install(
                    page,
                    element,
                    &mut controls.panel_events,
                    &mut host,
                    *target,
                    params.events.clone(),
                )?);
                controls.browser_host = Some(host);
            }
            controls
                .contents
                .as_ref()
                .unwrap()
                .update(page, *target, *binding)?;
            return Ok(true);
        }
        Patch::MountedSurface { element, page_id, surface } => {
            // An old surface publication can race a rebind. Only the root
            // document may resolve page attributes against this window.
            if params.document == crate::controller::TOOLBAR && params.controls {
                if let Some(node) = crate::controller::page_dom::find_web_contents(page, element) {
                    if web_contents::WebContentsElement::page_id(page, node) == Some(*page_id) {
                        page.SetEmbeddedSurface(node, *surface)?;
                    }
                }
            }
            return Ok(true);
        }
        Patch::Embed { id, surface } => {
            let Some(element) = crate::controller::page_dom::find_web_contents(page, id) else {
                return Ok(false);
            };
            page.SetEmbeddedSurface(element, *surface)?;
            return Ok(true);
        }
        Patch::Image { id, .. }
        | Patch::Attribute { id, .. }
        | Patch::AppendHtml { id, .. }
        | Patch::AppendChild { id, .. }
        | Patch::Html { id, .. }
        | Patch::Text { id, .. }
        | Patch::Focus { id } => id,
        Patch::Omnibox(_) | Patch::FocusAddress | Patch::BlurAddress => "address",
    };
    let Some(target) = find_id(page, id) else {
        return Ok(false);
    };
    // The initial document can already contain #address before the first
    // paint. Dispatch would suppress its focus event until that paint.
    if matches!(
        patch,
        Patch::Omnibox(_) | Patch::FocusAddress | Patch::BlurAddress
    ) && !page.HasPresentedFrame()
    {
        return Ok(false);
    }
    if let Patch::Attribute { name, value, .. } = patch {
        let owner = page.Document();
        let doc = owner.GetDocument();
        let current = doc
            .FindNodeById(target)
            .and_then(|i| doc.Node(i).FindAttribute(name))
            .map(|a| a.value.as_str());
        if current == value.as_deref() {
            return Ok(true);
        }
    }
    let (mutation_type, name, value) = match patch {
        Patch::Attribute { name, value, .. } => (
            if value.is_some() {
                DOMMutationType::kSetAttribute
            } else {
                DOMMutationType::kRemoveAttribute
            },
            name.clone(),
            value.clone().unwrap_or_default(),
        ),
        Patch::SubtreeRetired | Patch::InstallHost(_) | Patch::Panel(_)
        | Patch::WebContents { .. } | Patch::Embed { .. } | Patch::MountedSurface { .. } => unreachable!(),
        Patch::Image { source, bitmap, .. } => {
            page.SetEmbeddedImage(source, bitmap)?;
            return Ok(true);
        }
        Patch::AppendHtml { value, .. } => {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kInsertAdjacentHTML,
                target_node_id: target,
                source_node_id: target,
                value: value.clone(),
                ..Default::default()
            })?;
            return Ok(true);
        }
        Patch::AppendChild { child, .. } => {
            let Some(child_node_id) = find_id(page, child) else {
                return Ok(false);
            };
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: target,
                child_node_id,
                ..Default::default()
            })?;
            return Ok(true);
        }
        Patch::Html { value, .. } => (DOMMutationType::kSetInnerHTML, String::new(), value.clone()),
        Patch::Text { value, .. } => (
            DOMMutationType::kSetTextContent,
            String::new(),
            value.clone(),
        ),
        Patch::Omnibox(state) => {
            controls.omnibox.show(page, target, state)?;
            return Ok(true);
        }
        Patch::FocusAddress => {
            controls.omnibox.focus_all(page, target)?;
            return Ok(true);
        }
        Patch::BlurAddress => {
            controls.omnibox.blur(page, target)?;
            return Ok(true);
        }
        Patch::Focus { .. } => {
            if page.CurrentFrame().is_none() {
                return Ok(false);
            }
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                target_node_id: target,
                ..Default::default()
            }))?;
            return Ok(true);
        }
    };
    // A plain label can update its Text node directly. Setting textContent
    // on the parent would detach and allocate a new child on each change.
    let target = if matches!(patch, Patch::Text { .. }) {
        let owner = page.Document();
        let doc = owner.GetDocument();
        doc.FindNodeById(target)
            .and_then(|index| match doc.Node(index).Children() {
                [only] if doc.Node(*only).Type() == dom::DOMNodeType::kText => {
                    Some(doc.Node(*only).Id())
                }
                _ => None,
            })
            .unwrap_or(target)
    } else {
        target
    };
    page.ApplyDOMMutation(DOMMutation {
        mutation_type,
        target_node_id: target,
        name,
        value,
        ..Default::default()
    })?;
    Ok(true)
}

fn page_rendering(
    factories: crate::CompositorFactories,
    fonts: platform::font::FontRenderSettings,
    allocator: &browser::MemoryAllocator,
) -> browser::PageRendering {
    let compositor = factories.create_main(fonts, allocator.child("PageRaster"));
    browser::PageRendering::with_compositor_in(
        allocator,
        compositor,
        Some(browser::InteractionModule::default()),
    )
}

#[test]
fn application_selects_the_main_compositor_on_the_document_sequence() {
    // A snapshot cannot serve an interactive window. A default compositor
    // substituted by the runtime would make this invalid setup succeed.
    let config = crate::controller::presentation_runtime::Config {
        compositor: crate::CompositorFactories {
            main: |_, _| Box::new(browser::SnapshotCompositor),
            ..Default::default()
        },
        ..Default::default()
    };
    let factories = config.compositor;
    std::thread::Builder::new()
        .stack_size(browser_renderer::stack::SCRIPT)
        .spawn(move || {
            let context = browser::BrowserContext::with_script_provider(None);
            let rendering =
                page_rendering(factories, Default::default(), &context.memory_allocator);
            assert!(rendering.compositor.as_ref().unwrap().Layers().is_none());
            let config = browser::PageConfig::new(&context, 96., 64., rendering);
            assert!(matches!(Page::new(config), Err(e) if e.kind() == io::ErrorKind::InvalidInput));
        })
        .unwrap()
        .join()
        .unwrap();
}

// All thread-affine dependencies are constructed and destroyed here on
// the selected main thread. Page::new remains independent of placement.
fn document_sequence(
    page_allocator: browser::MemoryAllocator,
    params: Params,
    receiver: mpsc::Receiver<Command>,
    wake: TaskRunner<Command>,
    source: Arc<FrameDemand>,
    reporter: ErrorReporter,
    impl_sender: TaskRunner<ImplCommand>,
) -> io::Result<impl FnMut() -> io::Result<Next>> {
    let mut viewport = params.viewport;
    let mut insets = params.insets;
    let layout_size = |viewport: Viewport, insets: PageInsets| layout::values::Size {
        width: viewport.logical_width(),
        height: f64::from(insets.viewport.layout_height(viewport.height)) / viewport.scale,
    };
    let mut text_settings = params.page_services.text.clone();
    let cursor_wake = wake.clone();
    let cursor_metrics_subscription = params.services.input.subscribe_cursor(
        Box::new(move |size| cursor_wake.send(Command::SystemCursorSize(size)).is_ok()),
        params.page_services.cursor_size,
    );
    #[cfg(feature = "cdp")]
    let devtools_drag_shared = Rc::new(RefCell::new(
        crate::controller::devtools_drag::DevToolsDragShared::default(),
    ));
    #[cfg(feature = "cdp")]
    let mut devtools_drag =
        crate::controller::devtools_drag::DevToolsDragController::new(devtools_drag_shared.clone());
    #[cfg(feature = "cdp")]
    let agents = Rc::new(DocumentTools::default());
    let client = Rc::new(RefCell::new(Client {
        document_sender: wake.clone(),
        controls: params.controls,
        accepts_load_drops: params.services.drag_support.is_some() && !params.controls,
        services: params.services.clone(),
        document: params.document,
        events: params.events.clone(),
        reporter,
        #[cfg(feature = "cdp")]
        inspector: params.inspector.clone(),
        #[cfg(feature = "cdp")]
        agents: agents.clone(),
        #[cfg(feature = "cdp")]
        devtools_drag: devtools_drag_shared,
    }));
    // Workers and loading completions post to the same document sequence.
    let document_wake = loading_wake_callback(wake.clone());
    let scripts = if params.scripting {
        browser::ScriptConfig::WithStackSize(browser_renderer::stack::VM)
    } else {
        browser::ScriptConfig::Disabled
    };
    let event_loop_owner = page_allocator.child("EventLoop");
    let config = browser::PageConfig {
        rendering: page_rendering(
            params.compositor,
            params.context.options.fonts.render,
            &page_allocator,
        ),
        allocator: Some(page_allocator),
        context: &params.context,
        platform: Some(&params.page_services),
        size: layout_size(viewport, insets),
        scale: viewport.scale,
        display: Some(crate::controller::engine::DisplayProperties {
            screen: params.screen,
            safe_area: insets.safe_area,
        }),
        preferences: browser::PagePreferences {
            // The trusted UI never inherits the tab's pinch or mobile layout policy.
            touch_zoom: params.preferences.touch_zoom && !params.controls,
            viewport_enabled: params.preferences.viewport_enabled && !params.controls,
            viewport_meta_enabled: params.preferences.viewport_meta_enabled && !params.controls,
            main_frame_clips_content: params.controls || params.preferences.main_frame_clips_content,
            ..params.preferences
        },
        scripts,
        client: Some(client),
        session_storage: params.session_storage.clone(),
        wake: Some(document_wake),
    };
    let mut page = Page::new(config)?;
    let _initial_frame = page.TraceFrameScope();
    // A top-level navigation may allocate a new document sequence after
    // Tracing.start enumerated the previous renderer.
    browser_tracing::timeline::instant("__metadata", "thread_name", &|| {
        browser_tracing::timeline::json!({"name":"CrRendererMain"})
    });
    page.Apply(browser::page::PageHostInput::ViewportInsets(insets.viewport))?;
    if params.scripting && std::env::var("RECHROM_DIAGNOSTIC_READ_AHEAD").as_deref() == Ok("1") {
        page.EnableDiagnosticReadAhead(true);
    }
    // The navigation's network request starts as soon as the Page's loader
    // exists, before the compositor and frame-source setup below: the
    // browser's NavigationRequest starts its fetch independently of renderer
    // setup (NavigationRequest::BeginNavigation -> NavigationURLLoader::
    // Start, content/browser/renderer_host/navigation_request.cc), and the
    // response only commits in a later task turn of this loop.
    page.NavigateRequest(&params.request)?;
    // LocalFrameView::BaseBackgroundColor is an embedding choice independent
    // of CSS. BrowserView paints the toolbar backdrop in its root Viz frame;
    // ordinary WebContents keep Page's default opaque white base.
    page.Apply(browser::page::PageHostInput::ShouldPaintBaseBackgroundColor(!params.transparent)).expect("page host input");
    page.Apply(browser::page::PageHostInput::ExternalCompositor(true)).expect("page host input");
    if let Some((router, filter)) = page.TouchInput() {
        impl_sender.send(ImplCommand::BindTouchInput(router, filter))
            .map_err(|_| io::Error::other("Page input executor stopped"))?;
    }
    // The main compositor half lives on this thread; ProxyMain posts its
    // tasks to the compositor thread and Start waits for ProxyImpl
    // (proxy_main.cc:898-914). Never wait here while holding a lock the
    // compositor thread needs.
    let to_impl = {
        let sender = Mutex::new(impl_sender.clone());
        browser::page::MainToImplQueue::Posting(Arc::new(move |task| {
            sender
                .lock()
                .unwrap()
                .send(ImplCommand::Proxy(task))
                .map_err(|mpsc::SendError(command)| match command {
                    ImplCommand::Proxy(task) => task,
                    _ => unreachable!("posted Proxy task"),
                })
        }))
    };
    // The document thread posts to this Page's compositor sequence. The
    // input-queue tasks enter the same ordered queue as ProxyMain's, at the
    // point Blink posts them (WidgetInputHandlerManager posting to the
    // compositor thread's default task runner, which LayerTreeHost was
    // created with: widget_base.cc:239-245, widget_input_handler_manager.cc:
    // 1250-1260).
    let compositor_task_runner = {
        let sender = Mutex::new(impl_sender.clone());
        browser::page::CompositorTaskRunner::Posting(Arc::new(move |task| {
            sender
                .lock()
                .unwrap()
                .send(CompositorThreadCommand(task))
                .map_err(|mpsc::SendError(command)| CompositorThreadTaskOf(command))
        }))
    };
    // The compositor thread's input-blocking runner
    // (CompositorThreadScheduler::InputTaskRunner(), kHighestPriority:
    // non_main_thread_scheduler_helper.cc:27-33). Its tasks cross the same
    // channel and enter the impl runner's input-blocking queue, which the
    // runner selects before its default queue.
    let compositor_input_blocking_task_runner = {
        let sender = Mutex::new(impl_sender.clone());
        browser::page::CompositorInputBlockingTaskRunner::Posting(Arc::new(move |task| {
            sender
                .lock()
                .unwrap()
                .send(ImplCommand::InputBlocking(task))
                .map_err(|mpsc::SendError(command)| match command {
                    ImplCommand::InputBlocking(task) => task,
                    _ => unreachable!("posted input-blocking task"),
                })
        }))
    };
    page.StartExternalCompositor(
        viewport.width,
        viewport.height,
        viewport.scale,
        to_impl,
        compositor_task_runner,
        compositor_input_blocking_task_runner,
    )?;
    *source.animate.lock().unwrap() = page.CompositorAnimateRequests();
    page.Apply(browser::page::PageHostInput::BeginFrameSource(Some(source.clone()))).expect("page host input");
    // LayerTreeHost's first commit request.
    page.SetNeedsCompositorAnimate();
    let mut patches = VecDeque::new();
    let mut completed_patch_revisions = std::collections::BTreeSet::new();
    let mut ready_embedder_revision = 0u64;
    let mut applied_embedder_revision = 0u64;
    let mut retire_revision = None;
    let mut validation_bubble_size = None;
    // ProxyMain::BeginMainFrame count, the main-frame identity of
    // ContentFrameProvenance (Display waits for a fresh main frame).
    let mut main_frame_count = 0u64;
    // WebContents::begin_navigation already published the initial load.
    let mut status = PageStatus {
        loading: true,
        load_progress: 10,
        ..Default::default()
    };
    // (Document identity, DOM tree version) of the last reported title.
    let mut status_title_key: Option<(u128, u64)> = None;
    let mut favicon = params.load_favicon.then(crate::controller::favicon::FaviconHandler::default);
    let mut caret_feedback = None;
    let mut text_input_feedback = None;
    let mut last_memory_report: Option<Instant> = None;
    let mut controls = crate::controller::chrome::controls::Controls::default();
    let mut host_inputs = Vec::new();
    let mut press_discarded = false;
    let mut pending_resize_provenance: Option<ResizeProvenance> = None;
    let mut layout_resize = None;
    let mut reported_content_geometry = None;
    let mut reported_mounts = Vec::new();
    let mut copy_output_fence_pending = false;
    let mut queue = DocumentQueue::new_in(event_loop_owner);
    Ok(move || {
        // Keep the input subscription until this sequence is dropped.
        let _subscription = &cursor_metrics_subscription;
        let params = &params;
        let command = match queue.next(&receiver, page.NextTaskDeadline(Instant::now())) {
            Ok(command) => command,
            Err(next) => return Ok(next),
        };
        // A drag DevTools intercepted during the previous turn starts once
        // that turn has returned (the StartDragging message arrives after the
        // renderer's input turn), before any later protocol input.
        #[cfg(feature = "cdp")]
        devtools_drag.StartInterceptedDrag(&mut page)?;
        let processing_main_frame = matches!(
            &command,
            Command::Main(MainThreadEvent::BeginMainFrame { .. })
        );
        let frame_context = match &command {
            Command::Main(MainThreadEvent::BeginMainFrame { frame, .. }) => {
                browser_tracing::Context {
                    source_id: frame.source_id,
                    frame_id: frame.sequence_number,
                    task_id: pending_resize_provenance.map_or(0, |resize| resize.id),
                    ..Default::default()
                }
            }
            Command::Resize(resize) => browser_tracing::Context {
                task_id: resize.trace_id(),
                ..Default::default()
            },
            _ => Default::default(),
        };
        let _scope = browser_tracing::scope(frame_context);
        let mut committed = false;
        let _frame = page.TraceFrameScope();
        let _run_task = browser_tracing::timeline::task();
        match command {
            Command::Stop => return Ok(Next::Stop),
            Command::PrepareNavigation { token } => {
                page.SaveHistoryState();
                (params.events)(params.document, Event::NavigationPrepared { token });
            }
            Command::CompleteAuxiliaryNavigationTarget {
                request_id,
                accepted,
            } => page.CompleteAuxiliaryNavigationTarget(request_id, accepted),
            Command::TraverseHistory(entry) => {
                page.TraverseSessionHistory(entry.item, entry.state);
            }
            Command::SessionHistoryState(entry) => {
                page.Apply(browser::page::PageHostInput::SessionHistoryState {
                    acknowledged: entry.item,
                    state: entry.state,
                })?;
            }
            Command::DirectoryFilesChosen(result) => {
                page.DirectoryFilesChosen(result)?;
            }
            Command::FileChooserCompleted(completion) => {
                page.FileChooserCompleted(completion)?;
            }
            Command::ColorChooserReplied(completion) => {
                page.ColorChooserReplied(completion)?;
            }
            #[cfg(feature = "cdp")]
            Command::SetFileInputFiles { request, reply } => {
                let _task = browser_tracing::span("owner_task", "Page.SetFileInputFiles");
                let result = set_file_input_files(&params.services, &mut page, request, &wake);
                let _ = reply.send(result);
            }
            Command::FileInputDirectoryFiles {
                frame,
                input,
                result,
            } => {
                page.SetFileInputDirectoryFiles(frame, input, result)?;
            }
            Command::PopupMenuDidClose {
                document,
                select,
                close,
            } => {
                page.PopupMenuDidClose(document, select, close)?;
            }
            Command::SystemDragTarget { target, action } => {
                let result = page.TargetSystemDrag(
                    action,
                    target.position,
                    target.screen_position,
                    target.modifiers,
                    target.observed_at,
                );
                match result {
                    Ok(operation) => {
                        if target.feedback_generation.load(Ordering::Acquire)
                            == target.request_token
                        {
                            target
                                .operation
                                .store(operation.operation as u32, Ordering::Release);
                        }
                    }
                    Err(error) => {
                        if target.feedback_generation.load(Ordering::Acquire)
                            == target.request_token
                        {
                            target.operation.store(0, Ordering::Release);
                        }
                        return Err(error);
                    }
                }
            }
            Command::SystemDragEnded(completion) => {
                if completion.document == params.document {
                    let operation = match completion.outcome {
                        platform::host::drag::Outcome::Ended(operation) => operation,
                        platform::host::drag::Outcome::Cancelled | platform::host::drag::Outcome::Failed(_) =>
                            interaction::mutation::DragOperation::None,
                    };
                    if let platform::host::drag::Outcome::Failed(failure) = completion.outcome {
                        eprintln!(
                            "rechrom-native-drag-failed document={:?} reason={failure:?}",
                            completion.document
                        );
                    }
                    page.EndSystemDrag(
                        completion.pointer_id,
                        completion.position,
                        completion.screen_position,
                        completion.completed_at,
                        operation,
                    )?;
                }
            }
            Command::Wake => {
                page.RunTask()?;
            }
            #[cfg(test)]
            Command::TestTask(task) => task(),
            Command::Task => {
                page.RunTask()?;
            }
            Command::CollectLayoutHeap => {
                // cppgc::Sweeper::IncrementalSweepTask uses a 5 ms foreground
                // budget. User-blocking input/rendering is selected first;
                // native pointers and finalizers stay on this heap's owner.
                foundation::CollectLayoutHeapIncrementally(Duration::from_millis(5));
            }
            Command::CollectJavaScriptHeap => page.CollectJavaScriptGarbage(),
            Command::CopyOutputFence => {
                copy_output_fence_pending = true;
                source.request_begin_frame();
            }
            // ProxyMain::BeginMainFrame as one synchronous document task
            // (proxy_main.cc:174-580): compositor deltas, the Page lifecycle,
            // PaintArtifactCompositor::Update, UpdateLayers and WillCommit;
            // the commit or abort is posted to ProxyImpl. The artifact is
            // painted after this main frame's ApplyCompositorChanges, so it
            // cannot roll back a newer impl scroll.
            Command::Main(MainThreadEvent::BeginMainFrame { frame, state }) => {
                let started = Instant::now();
                main_frame_count += 1;
                // WebFrameWidgetImpl finishes Blink's lifecycle inside the
                // BeginMainFrame; the browser-owned patch revision belongs to
                // the first lifecycle that consumed the mutation.
                let embedder_revision_changed =
                    applied_embedder_revision != ready_embedder_revision;
                applied_embedder_revision = ready_embedder_revision;
                let result = page.RunExternalBeginMainFrame(
                    state,
                    frame.args,
                    viewport.width,
                    viewport.height,
                    viewport.scale,
                    &mut |_| {},
                )?;
                committed = matches!(
                    result,
                    browser::page::MainFrameResult::ReadyToCommit { .. }
                );
                // The tab's document teardown collects on a different owner.
                // Wait for this document to drop the retired layout roots, then
                // let the existing low-priority queue service the request.
                if committed && retire_revision.is_some_and(|r| r <= applied_embedder_revision) {
                    retire_revision = None;
                    foundation::RequestLayoutHeapCollection();
                }
                let _finish_trace = browser_tracing::span("frame", "MainFrameCycle.Finish");
                if let Some(current) = page.CurrentFrame() {
                    let content = ContentFrameProvenance {
                        sequence: current.sequence,
                        recording_revision: page
                            .CurrentPaintArtifact()
                            .map_or(0, |artifact| artifact.recording_revision),
                        main_frame_epoch: main_frame_count,
                        compositor_scroll_sequence: current.compositor_scroll_sequence,
                        embedder_revision: applied_embedder_revision,
                        resize: pending_resize_provenance.take(),
                    };
                    let child_frames = page.TakeChildCompositorFrames();
                    // A new video Surface frame needs a parent frame to carry
                    // it into the window's Viz even when the main frame
                    // committed nothing (Chromium's Viz redraws on the child
                    // Surface's damage).
                    let has_child_frames = !child_frames.is_empty();
                    impl_sender
                        .send(ImplCommand::MainFrameFinished {
                            content,
                            child_frames,
                            input_scale: page.CompositorInputScale(),
                            redraw: !committed
                                && (embedder_revision_changed
                                    || has_child_frames
                                    || std::mem::take(&mut copy_output_fence_pending)),
                        })
                        .map_err(|_| io::Error::other("Page compositor executor stopped"))?;
                    copy_output_fence_pending = false;
                    // Layout can produce the first usable embedding box even
                    // when cc has no new layers to commit. Do not gate child
                    // creation or resizing on ReadyToCommit.
                    if params.document == crate::controller::TOOLBAR {
                        let content = web_contents::WebContentsElement::geometry(
                            &page, viewport.scale,
                        );
                        let mounts = web_contents::WebContentsElement::mounts(&page, viewport.scale);
                        // A no-op patch can advance the toolbar frame's revision
                        // without changing geometry. Publish the matching scene
                        // too, or Display will keep waiting on the old revision.
                        if committed || embedder_revision_changed
                            || content != reported_content_geometry || mounts != reported_mounts
                            || layout_resize.is_some()
                        {
                            reported_content_geometry = content;
                            reported_mounts.clone_from(&mounts);
                            (params.events)(
                                params.document,
                                Event::BrowserLayout {
                                    viewport,
                                    content,
                                    mounts,
                                    regions: crate::controller::chrome::controls::input_regions(
                                        &page,
                                        viewport.scale,
                                        controls.contents.as_ref().and_then(|c| c.input_binding()),
                                    ),
                                    resize: layout_resize.take(),
                                },
                            );
                        }
                    }
                }
                if browser_tracing::enabled() {
                    browser_tracing::interval(
                        "frame",
                        "MainFrameCycle",
                        started,
                        Instant::now(),
                        &[
                            ("view_id", params.document.0 as f64),
                            ("main_frame_epoch", main_frame_count as f64),
                            ("committed", committed as u8 as f64),
                        ],
                    );
                }
            }
            Command::BindCompositorPresentationClock(clock) => {
                page.BindExternalCompositorPresentationClock(clock)
            }
            Command::EventTimingDidSwap {
                requests,
                frame_token,
                swap_time,
            } => page.EventTimingDidSwap(requests, frame_token, swap_time),
            Command::EventTimingDidNotSwap {
                requests,
                swap_time,
            } => page.EventTimingDidNotSwap(requests, swap_time),
            Command::EventTimingDidPresent(feedback) => page.EventTimingDidPresent(feedback),
            Command::RestoreEvictedSurface => page.RestoreEvictedSurface()?,
            Command::Visibility {
                visible,
                changed_at,
            } => {
                page.NotifyPageVisibilityChanged(visible, changed_at);
            }
            Command::ClickActivated {
                source_document,
                target_node_id,
            } => {
                if params.controls
                    && page.Document().GetDocument().RootHandle().Identity() == source_document
                {
                    (params.events)(
                        params.document,
                        Event::ControlActivated {
                            target: control_id(&page, target_node_id),
                        },
                    );
                }
            }
            Command::Input {
                input,
                queued_at,
                samples,
            } => {
                // InputHandler::DispatchMouseEvent hands a protocol mouse event
                // to its DragController first: during an intercepted drag the
                // moves and the release drive the drag instead of the page
                // (input_handler.cc:912-981).
                #[cfg(feature = "cdp")]
                if params.services.drag_support.is_none() {
                    if let InputEvent::Mouse(event) = &input {
                        if devtools_drag.HandleMouseEvent(&mut page, event, queued_at)? {
                            return Ok(Next::Again);
                        }
                    }
                }
                // WidgetInputHandlerManager::HandleInputEvent
                // (widget_input_handler_manager.cc:686-695) suppresses input
                // only while the widget defers its main frame / commits, i.e.
                // before the Document's first frame. CurrentFrame() is also
                // None while a DOM or style change has invalidated the
                // resident layout result; dropping input then lost the
                // keypress following a keydown (contenteditable Enter) and the
                // keyup following an edit. Page::Dispatch completes the
                // lifecycle before hit testing, as Blink's EventHandler runs
                // UpdateStyleAndLayout on demand.
                if !page.HasPresentedFrame() {
                    if matches!(&input,InputEvent::Mouse(e) if e.r#type==MouseEventType::kDown) {
                        press_discarded = true;
                    }
                    return Ok(Next::Again);
                }
                if press_discarded
                    && matches!(&input,InputEvent::Mouse(e) if matches!(e.r#type,MouseEventType::kUp|MouseEventType::kContextMenu))
                {
                    // Retain the discarded sequence through any platform
                    // context-menu notification; the next down starts a new one.
                    return Ok(Next::Again);
                }
                if matches!(&input,InputEvent::Mouse(e) if e.r#type==MouseEventType::kDown) {
                    press_discarded = false;
                }
                // WebInputEvent::IsWebInteractionEvent: the discrete events
                // whose response frame the scheduler waits for.
                let discrete_input = matches!(&input, InputEvent::Key(_))
                    || matches!(&input, InputEvent::Mouse(e)
                        if matches!(e.r#type, MouseEventType::kDown | MouseEventType::kUp));
                if !params.controls {
                    // Page owns Chromium's MainThreadEventQueue ordering. In
                    // particular, a non-coalescible mouse-up must flush the
                    // frame-aligned mouse-move that precedes it before the up
                    // is dispatched. Calling Dispatch here bypasses that
                    // barrier and collapses fast native drags to their press.
                    page.QueueFrameInput(input, queued_at, samples)?;
                } else {
                    let started = Instant::now();
                    if let Some(action) = controls.dispatch(&mut page, &input)? {
                        (params.events)(params.document, Event::Chrome(action));
                    }
                    browser_tracing::interval(
                        "input",
                        "InputQueue",
                        queued_at,
                        started,
                        &[("samples", samples as f64), ("frame_aligned", 0.0)],
                    );
                    if browser_tracing::enabled() {
                        browser_tracing::interval(
                            "input",
                            "InputDispatch",
                            started,
                            Instant::now(),
                            &[("samples", samples as f64), ("frame_aligned", 0.0)],
                        );
                    }
                }
                // MainThreadSchedulerImpl::DidHandleInputEventOnMainThread
                // (is_frame_expected) and OnTaskCompleted for the input task:
                // the deferrable task queues wait for the response frame
                // (main_thread_scheduler_impl.cc:1489-1495,2840-2846;
                // user_model.h kDiscreteInputResponseDeadline).
                if discrete_input && page.RequestedMainFramePending() {
                    let now = Instant::now();
                    queue.engine.Apply(
                        event_loop::EventLoopMutation::DidProcessDiscreteInputResponse {
                            deadline: now + Duration::from_millis(50),
                        },
                        now,
                    );
                }
            }
            Command::ExternalWheel {
                document_generation,
                wheel,
                queued_at,
                samples,
                effects,
            } => {
                if document_generation != page.InputDocumentGeneration() {
                    page.DiscardWheelForDetachedDocument(&wheel)?;
                } else {
                    page.FindScrollTargetsOnMainThread(effects)?;
                    page.QueueFrameInput(InputEvent::Wheel(wheel), queued_at, samples)?;
                }
            }
            Command::ExternalCanonicalWheel {
                document_generation,
                event,
                wheel,
                queued_at,
                effects,
            } => {
                if document_generation != page.InputDocumentGeneration() {
                    page.DiscardWheelForDetachedDocument(&wheel)?;
                } else {
                    page.FindScrollTargetsOnMainThread(effects)?;
                    let packet =
                        interaction::input_events::OwnedInputPacket::FromCanonical(
                            ConvertedWebInputEvent::Wheel(event),
                        );
                    page.QueueCanonicalFrameInput(InputEvent::Wheel(wheel), packet, queued_at, 1)?;
                }
            }
            Command::ExternalTouch { touch, packet, mut ack, queued_at, samples } => {
                browser_tracing::instant(
                    "input",
                    "Touch.Document",
                    &[("id", ack.unique_touch_event_id as f64)],
                );
                if ack.document_generation == page.InputDocumentGeneration() {
                    if page.HasPresentedFrame() {
                        if let (Some(request), TouchEventType::kStart, [point]) =
                            (touch.text_input_request, touch.r#type, touch.points.as_slice())
                        {
                            if let Some(target) = page.TextInputTargetAt(point.position) {
                                (params.events)(params.document, Event::TouchTextInput { request, target });
                            }
                        }
                        page.QueueCanonicalFrameInput(InputEvent::Touch(touch), packet, queued_at, samples)?;
                    } else if !touch.compositor_nonblocking {
                        // Suppressed input must still retire its gesture packet.
                        ack.consumed = true;
                        let _ = impl_sender.send(ImplCommand::TouchAck(ack));
                    }
                }
            }
            Command::ExternalGesture {
                document_generation,
                dispatch_id,
                gesture,
            } => {
                if document_generation == page.InputDocumentGeneration() {
                    page.QueueBrowserGesture(gesture, dispatch_id, Instant::now())?;
                } else {
                    let _ = impl_sender.send(ImplCommand::GestureAck {
                        dispatch_id,
                        result: InputEventResultState::kNoConsumerExists,
                    });
                }
            }
            Command::CompositorEffects { effects } => {
                page.FindScrollTargetsOnMainThread(effects)?;
            }
            // ProxyImpl -> ProxyMain (DidCompleteCommit, view-transition
            // results, ...).
            Command::ProxyMain(task) => page.RunCompositorImplTask(task)?,
            Command::Resize(resize) => {
                let started = Instant::now();
                let next = resize.viewport;
                // WebFrameWidgetImpl::ApplyVisualPropertiesSizing. Publish the
                // local safe area, visual viewport and layout size in one task.
                let resized = next != viewport || resize.insets.viewport.layout_height(next.height)
                    != insets.viewport.layout_height(viewport.height);
                if insets.safe_area != resize.insets.safe_area {
                    page.Apply(browser::page::PageHostInput::SafeAreaInsets(
                        resize.insets.safe_area.unwrap_or_default(),
                    ))?;
                }
                if insets.viewport != resize.insets.viewport {
                    page.Apply(browser::page::PageHostInput::ViewportInsets(resize.insets.viewport))?;
                }
                insets = resize.insets;
                if resized {
                    layout_resize = Some(resize);
                    browser_tracing::interval(
                        "resize",
                        "ResizeDocumentQueue",
                        resize.queued_at,
                        started,
                        &[("samples", resize.samples as f64)],
                    );
                    let mut trace = browser_tracing::span("resize", "Page.ResizeViewport");
                    trace.set("samples", resize.samples as f64);
                    trace.set("width", next.width as f64);
                    trace.set("height", next.height as f64);
                    trace.set("device_scale", next.scale);
                    viewport = next;
                    let size = layout_size(viewport, insets);
                    page.ResizeViewport(size.width, size.height, viewport.scale)?;
                    let provenance = ResizeProvenance {
                        id: resize.trace_id(),
                        queued_at: resize.queued_at,
                        samples: resize.samples,
                    };
                    if let Some(pending) = &mut pending_resize_provenance {
                        pending.merge(provenance);
                    } else {
                        pending_resize_provenance = Some(provenance);
                    }
                }
            }
            Command::InteractionTextSettings(settings) => {
                if settings != text_settings {
                    text_settings = settings.clone();
                    page.Apply(browser::page::PageHostInput::TextPreferences(settings))?;
                }
            }
            Command::ContextMenuWidgetGeometry(geometry) => {
                page.Apply(browser::page::PageHostInput::ContextMenuWidgetGeometry(geometry))?;
            }
            Command::ScreenInfo(screen) => {
                page.Apply(browser::page::PageHostInput::ScreenInfo(screen))?;
            }
            Command::SystemCursorSize(size) => page.Apply(size.into())?,
            Command::ResizeTask => unreachable!("DocumentQueue resolves resize tasks"),
            Command::SelectionHandle(edit) => {
                page.Apply(browser::page::PageHostInput::SelectionHandle(edit))?;
            }
            Command::Active(active) => {
                page.Apply(browser::page::PageHostInput::Active(active))?;
                // TextInputManager switches its active widget even if the new
                // widget's cached state (including None) has not changed.
                if active {
                    text_input_feedback = None;
                }
            }
            Command::Patch(batch) => patches.extend(batch),
            Command::BrowserHost(input) => {
                if params.controls && params.document == crate::controller::TOOLBAR {
                    host_inputs.push(input);
                }
            }
            #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
            Command::HostMessage(message) => {
                if params.document.0 == crate::mount::MOUNTED {
                    // Pass a string literal, never evaluate protocol data as code.
                    let encoded = serde_json::to_string(&message)?;
                    page.Evaluate(&format!("globalThis.RechromHost.receive({encoded})"), "browser:host-message")?;
                }
            }
            Command::StopLoading => page.StopLoading(),
            #[cfg(feature = "cdp")]
            Command::Inspect { command, reply } => {
                #[cfg(not(target_arch="wasm32"))]
                let _ = reply.send(agents.dispatch_cdp_document(&mut page, &params.inspector, command));
                #[cfg(target_arch="wasm32")]
                if reply.send(Ok(())).is_ok() { agents.serve(&mut page, command); }
            }
            Command::EvaluateInAllFrames { source, reply } => {
                let _task = browser_tracing::span("owner_task", "Page.EvaluateInAllFrames");
                let result = page
                    .EvaluateInAllFramesForInspector(&source)
                    .map_err(|e| e.to_string());
                let _ = reply.send(result);
            }
        }
        #[cfg(feature = "cdp")]
        agents.after_task(
            &mut page, &params.inspector,
            !params.controls && params.document.0 != crate::mount::MOUNTED,
        );
        let count = patches.len();
        let mut visual_change = false;
        for _ in 0..count {
            let (revision, patch) = patches.pop_front().unwrap();
            if apply_patch(&mut page, &mut controls, params, &patch)? {
                if let Some(revision) = revision {
                    if matches!(patch, Patch::SubtreeRetired) {
                        retire_revision = retire_revision.max(Some(revision));
                    }
                    completed_patch_revisions.insert(revision);
                } else {
                    visual_change = true;
                }
            } else {
                patches.push_back((revision, patch));
            }
        }
        // A host can post as soon as the window attaches, before the parser
        // reaches the controls script. Deliver in order without forcing paint.
        if let Some(host) = &mut controls.browser_host {
            for input in host_inputs.drain(..) {
                host.dispatch(input);
            }
        }
        let previous_ready_embedder_revision = ready_embedder_revision;
        while completed_patch_revisions.remove(&(ready_embedder_revision + 1)) {
            ready_embedder_revision += 1;
        }
        if visual_change || ready_embedder_revision != previous_ready_embedder_revision {
            // Browser UI state and the root scene are fenced by this revision.
            // A patch may be a semantic no-op (for example, clicking content
            // while the omnibox is already unfocused), so DOM invalidation is
            // not guaranteed to request a lifecycle update. Still run a main
            // frame: it publishes the resident artifact with the newly
            // consumed embedder revision and lets Display complete the root
            // commit. This is the Page-backed equivalent of Chromium's
            // browser-UI commit acknowledgement.
            source.request_begin_frame();
        }
        for event in page.TakeDispatchedFrameInputs() {
            let _scope = browser_tracing::scope(browser_tracing::Context {
                input_id: browser_tracing::instant_id(event.queued_at),
                ..Default::default()
            });
            let (kind, compositor_owned, compositor_nonblocking) = match &event.input {
                InputEvent::Wheel(wheel) => (
                    1.0,
                    wheel.compositor_owned as u8 as f64,
                    wheel.compositor_nonblocking as u8 as f64,
                ),
                _ => (0.0, 0.0, 0.0),
            };
            browser_tracing::interval(
                "input",
                "InputQueue",
                event.queued_at,
                event.dispatch_started,
                &[
                    ("samples", event.samples as f64),
                    ("frame_aligned", 1.0),
                    ("kind", kind),
                    ("compositor_owned", compositor_owned),
                    ("compositor_nonblocking", compositor_nonblocking),
                ],
            );
            browser_tracing::interval(
                "input",
                "InputDispatch",
                event.dispatch_started,
                event.dispatch_finished,
                &[
                    ("samples", event.samples as f64),
                    ("frame_aligned", 1.0),
                    ("kind", kind),
                    ("compositor_owned", compositor_owned),
                    ("compositor_nonblocking", compositor_nonblocking),
                ],
            );
        }
        if params.document.0 == u64::MAX - 1 {
            // Browser UI reads only its own resident Layout result. The
            // embedding routes this small immutable size back to the overlay
            // owner; neither document reaches into the other's engine.
            if let Some(control) = find_id(&page, "container") {
                let _document_lease = page.LeaseLayoutDocument();
                let layout = page.GetLayoutEngine();
                let size = layout
                    .Query().Output()
                    .and_then(|output| output.Node(control))
                    .and_then(|node| node.ClientRects().into_iter().next())
                    .map(|rect| (rect.width, rect.height));
                if let Some((width, height)) = size.filter(|size| {
                    Some(*size) != validation_bubble_size && size.0 > 0.0 && size.1 > 0.0
                }) {
                    validation_bubble_size = Some((width, height));
                    (params.events)(
                        params.document,
                        Event::ValidationBubbleSize { width, height },
                    );
                }
            }
        }
        // Drain every document turn, including input that makes no paint
        // changes. Requests precede the matching artifact on the impl queue.
        // Every independent Page uses its own route; root and embedded Page
        // domains never borrow another Page's mutable timing state.
        // A request from an ordinary task asks for its own main frame
        // (ProxyMain::SetNeedsAnimate); a rendering turn already answered one.
        send_event_timing_requests(&page, &impl_sender, !processing_main_frame)?;
        // ProgressTracker::ProgressCompleted (progress_tracker.cc:100-108)
        // reports the stop on the loading turn, even if the widget has never
        // committed a frame. Include the current title and URL on that edge.
        let loading = page.IsLoading();
        if !params.controls && status.load_progress < 90 && loading {
            let progress = page.EstimatedLoadProgress();
            if progress >= status.load_progress + 2 || progress == 90 {
                status.load_progress = progress;
                (params.events)(params.document, Event::LoadProgress(progress));
            }
        }
        let loading_changed = loading != status.loading;
        if committed || loading_changed {
            let url = page.URL();
            let title_key = {
                let owner = page.Document();
                let document = owner.GetDocument();
                (document.RootHandle().Identity(), document.DomTreeVersion())
            };
            // Document::UpdateTitle (document.cc:2140-2200). Avoid a title
            // walk on unchanged frames and only publish changed metadata.
            let mut changed = loading_changed || url != status.location;
            if loading || changed || status_title_key != Some(title_key) {
                status_title_key = Some(title_key);
                let title = title(&page);
                if title != status.title {
                    // Publish the Page's own title on the document sequence.
                    // Trusted controls keep their embedder-supplied names.
                    if !params.controls {
                        let label = if title.is_empty() { &params.initial_title } else { &title };
                        page.memory_allocator().set_title(label);
                    }
                    changed = true;
                    status.title = title;
                }
            }
            if changed {
                status.location = url;
                status.loading = loading;
                (params.events)(
                    params.document,
                    Event::Status {
                        url: status.location.clone(),
                        title: status.title.clone(),
                        loading,
                    },
                );
            }
        }
        if let Some(icon) = favicon.as_mut().and_then(|driver| driver.update(&page, viewport)) {
            (params.events)(params.document, Event::Favicon(icon));
        }
        // Page's document executor can run many resource and BeginFrame tasks
        // between native input events. Enqueue caret feedback only when its
        // value changes. Cursor updates arrive through PageClient::SetCursor.
        let mut next_text_input = page.TakeTextInputState();
        // Blink widget pixels to window DIPs, before adding the content origin.
        let next_caret = next_text_input.as_ref().and_then(|state| {
            let mut rect = page.TextInputBounds(state)?;
            rect.x /= viewport.scale;
            rect.y /= viewport.scale;
            rect.width /= viewport.scale;
            rect.height /= viewport.scale;
            Some(rect)
        });
        // WidgetBase::UpdateTextInputStateInternal (widget_base.cc:1300).
        // A repeat tap must reach the IME even when the caret didn't move.
        if next_text_input.as_ref().is_some_and(|s| s.show_ime_if_needed)
            || caret_feedback.as_ref() != Some(&next_caret)
            || text_input_feedback.as_ref() != Some(&next_text_input)
        {
            (params.events)(
                params.document,
                Event::Feedback {
                    caret: next_caret,
                    text_input: next_text_input.clone(),
                },
            );
            caret_feedback = Some(next_caret);
            if let Some(state) = &mut next_text_input {
                state.show_ime_if_needed = false;
            }
            text_input_feedback = Some(next_text_input);
        }
        queue.collection();
        queue.javascript_collection(page.JavaScriptGarbageCollectionRequested());
        // Keep the existing opt-in accounting on this Page's owner thread.
        // The independent host cannot synchronously inspect another Page's heaps.
        if crate::controller::engine::memory_diagnostics_enabled()
            && last_memory_report.is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
        {
            last_memory_report = Some(Instant::now());
            eprintln!(
                "page-memory time_ns={} tab={} generation={} usage={:?}",
                crate::controller::engine::diagnostic_time_ns(),
                params.document.0,
                params.document.1,
                page.MemoryDiagnostics()
            );
        }
        Ok(Next::Again)
    })
}
/// A document-thread post to the compositor thread as this runner's command.
#[allow(non_snake_case)]
fn CompositorThreadCommand(task: browser::page::CompositorThreadTask) -> ImplCommand {
    use browser::page::CompositorThreadTask as Task;
    match task {
        Task::DocumentDetached { generation } => ImplCommand::DocumentDetached { generation },
        task @ (Task::ImplInput(_) | Task::GestureScroll(_)) => ImplCommand::InputHandler(task),
        Task::Gesture(gesture) => ImplCommand::Gesture {
            gesture,
            queued_at: Instant::now(),
            samples: 1,
        },
        Task::WheelEventAck {
            document_generation,
            result,
        } => ImplCommand::WheelAck {
            document_generation,
            result,
        },
        Task::GestureEventAck {
            dispatch_id,
            consumed,
        } => ImplCommand::GestureAck {
            dispatch_id,
            result: if consumed {
                InputEventResultState::kConsumed
            } else {
                InputEventResultState::kNotConsumed
            },
        },
        Task::TouchEventAck(ack) => ImplCommand::TouchAck(ack),
    }
}
/// The task of a command the stopped compositor thread handed back.
#[allow(non_snake_case)]
fn CompositorThreadTaskOf(command: ImplCommand) -> browser::page::CompositorThreadTask {
    use browser::page::CompositorThreadTask as Task;
    match command {
        ImplCommand::DocumentDetached { generation } => Task::DocumentDetached { generation },
        ImplCommand::InputHandler(task) => task,
        ImplCommand::Gesture { gesture, .. } => Task::Gesture(gesture),
        ImplCommand::WheelAck {
            document_generation,
            result,
        } => Task::WheelEventAck {
            document_generation,
            result,
        },
        ImplCommand::GestureAck {
            dispatch_id,
            result,
        } => Task::GestureEventAck {
            dispatch_id,
            consumed: result == InputEventResultState::kConsumed,
        },
        ImplCommand::TouchAck(ack) => Task::TouchEventAck(ack),
        _ => unreachable!("posted compositor-thread task"),
    }
}
fn send_event_timing_requests(
    page: &Page,
    sender: &TaskRunner<ImplCommand>,
    request_main_frame: bool,
) -> io::Result<()> {
    let requests = page.TakeEventTimingPresentationRequests();
    if !requests.is_empty() {
        sender
            .send(ImplCommand::EventTimingRequests { requests })
            .map_err(|_| io::Error::other("Page compositor executor stopped"))?;
        if request_main_frame {
            page.SetNeedsCompositorAnimate();
        }
    }
    Ok(())
}
fn title(page: &Page) -> String {
    // The window chrome shows at most 100 characters of the Page's title.
    page.Title().chars().take(100).collect()
}
#[cfg(test)]
mod queue_tests {
    use super::*;

    #[test]
    fn queued_input_precedes_gc_even_behind_transport_wakes() {
        let (sender, receiver) = TaskRunner::test_channel();
        let mut queue = DocumentQueue::new();
        queue.post(Command::CollectLayoutHeap);
        sender.send(Command::Wake).unwrap();
        sender
            .send(Command::Input {
                input: InputEvent::Key(KeyEvent {
                    key: "a".into(),
                    ..Default::default()
                }),
                queued_at: Instant::now(),
                samples: 1,
            })
            .unwrap();
        assert!(matches!(
            queue.next(&receiver, None),
            Ok(Command::Input { .. })
        ));
        // The transport wake is its own ordinary task (it is never folded into
        // the queued Task), so both Normal tasks run before Background GC.
        let normal = [
            queue.next(&receiver, None).unwrap(),
            queue.next(&receiver, None).unwrap(),
        ];
        assert!(normal.iter().any(|c| matches!(c, Command::Task)));
        assert!(normal.iter().any(|c| matches!(c, Command::Wake)));
        assert!(matches!(
            queue.next(&receiver, None),
            Ok(Command::CollectLayoutHeap)
        ));
    }

    #[test]
    fn each_resource_wake_retains_its_own_page_task() {
        let (sender, receiver) = TaskRunner::test_channel();
        let mut queue = DocumentQueue::new();
        sender.send(Command::Wake).unwrap();
        sender.send(Command::Wake).unwrap();

        // The initial bootstrap task remains first.  The two completion tasks
        // must both survive the mailbox drain because Page's loading budget
        // consumes at most one completion in each of them.
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Task)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
    }

    #[test]
    fn independent_loading_completions_survive_bootstrap_task() {
        let (sender, receiver) = TaskRunner::test_channel();
        let wake = loading_wake_callback(sender);
        let mut queue = DocumentQueue::new();

        // An image response and a module worker can become ready before the
        // owner selects either. They are independent Chromium tasks: the
        // unrelated bootstrap Task and the first bounded Page turn must not
        // consume the second completion's identity.
        wake();
        wake();
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Task)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
    }

    #[test]
    fn resize_tasks_coalesce_to_the_latest_viewport() {
        let (sender, receiver) = TaskRunner::test_channel();
        let mut queue = DocumentQueue::new();
        let started = Instant::now();
        for (sample, width) in [900, 901, 902].into_iter().enumerate() {
            sender
                .send(Command::Resize(ResizeRequest::new(
                    Viewport {
                        toolbar_height: 0,
                        toolbar_at_bottom: false,
                        width,
                        height: 700,
                        scale: 1.0,
                    },
                    started + Duration::from_millis(sample as u64),
                )))
                .unwrap();
        }
        let Ok(Command::Resize(resize)) = queue.next(&receiver, None) else {
            panic!("expected a coalesced resize");
        };
        assert_eq!(resize.viewport.width, 902);
        assert_eq!(resize.queued_at, started);
        assert_eq!(resize.samples, 3);
    }

    #[test]
    fn visual_properties_keep_local_insets_with_their_surface() {
        let (sender, receiver) = TaskRunner::test_channel();
        let initial = Viewport::for_content(402, 874, 3., 0);
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        let mut request = ResizeRequest::new(initial, Instant::now());
        request.insets.viewport.occluded = 300;
        throttle.resize(request);
        let Command::Resize(first) = receiver.try_recv().unwrap() else { panic!() };
        assert_eq!(first.insets.viewport.occluded, 300);
        assert!(throttle.ack_pending);

        request.viewport = Viewport::for_content(874, 402, 3., 0);
        request.insets.viewport.occluded = 0;
        throttle.resize(request);
        request.insets.safe_area = Some(platform::display::SafeAreaInsets {
            left: 48, right: 48, ..Default::default()
        });
        throttle.resize(request);
        assert!(receiver.try_recv().is_err());
        throttle.ack();
        let Command::Resize(latest) = receiver.try_recv().unwrap() else { panic!() };
        assert_eq!(latest.viewport, request.viewport);
        assert_eq!(latest.insets, request.insets);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn visual_properties_wait_for_one_frame_ack_and_keep_latest() {
        let (sender, receiver) = TaskRunner::test_channel();
        let initial = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 800,
            height: 600,
            scale: 1.0,
        };
        let started = Instant::now();
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        throttle.resize(ResizeRequest::new(
            Viewport {
                width: 900,
                ..initial
            },
            started,
        ));
        throttle.resize(ResizeRequest::new(
            Viewport {
                width: 1000,
                ..initial
            },
            started + Duration::from_millis(1),
        ));
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));

        // Like OnLocalSurfaceIdChanged, the ACK is not tied to an exact resize
        // id: even an older accepted frame releases the newest pending value.
        throttle.ack();
        let Command::Resize(resize) = receiver.recv().unwrap() else {
            panic!("expected latest visual properties");
        };
        assert_eq!(resize.viewport.width, 1000);
        assert_eq!(resize.queued_at, started);
        assert_eq!(resize.samples, 2);
    }

    #[test]
    fn identical_visual_properties_do_not_create_an_ack_dependency() {
        let (sender, receiver) = TaskRunner::test_channel();
        let initial = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 800,
            height: 600,
            scale: 1.0,
        };
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        throttle.ack();
        throttle.resize(ResizeRequest::new(initial, Instant::now()));
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert!(!throttle.ack_pending);
    }

    #[test]
    fn shown_sync_restores_resize_dropped_while_hidden() {
        let (sender, receiver) = TaskRunner::test_channel();
        let initial = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 800,
            height: 600,
            scale: 1.0,
        };
        let resized = Viewport {
            width: 1000,
            ..initial
        };
        let started = Instant::now();
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());

        // BrowserView accepts the new root viewport while the renderer still
        // waits for its initial visual-properties ACK.
        throttle.resize(ResizeRequest::new(resized, started));
        assert_eq!(throttle.pending_latest.unwrap().viewport, resized);

        // WasHidden releases the ACK and discards the pending transmission.
        // WasShown/SynchronizeVisualProperties must submit the current value
        // again even though the tab already stores that root viewport.
        throttle.hidden();
        throttle.resize(ResizeRequest::new(
            resized,
            started + Duration::from_millis(1),
        ));
        let Command::Resize(resize) = receiver.recv().unwrap() else {
            panic!("expected shown visual-properties synchronization");
        };
        assert_eq!(resize.viewport, resized);
        assert!(throttle.ack_pending);
        assert!(throttle.pending_latest.is_none());
    }

    #[test]
    fn scale_only_visual_properties_are_not_ack_throttled() {
        let (sender, receiver) = TaskRunner::test_channel();
        let initial = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 800,
            height: 600,
            scale: 1.0,
        };
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        throttle.ack();
        for scale in [1.5, 2.0] {
            throttle.resize(ResizeRequest::new(
                Viewport { scale, ..initial },
                Instant::now(),
            ));
        }
        for scale in [1.5, 2.0] {
            let Command::Resize(resize) = receiver.recv().unwrap() else {
                panic!("expected scale-only visual properties");
            };
            assert_eq!(resize.viewport.scale, scale);
        }
        assert!(!throttle.ack_pending);
    }
}
