//! Window ownership of a Page. Connect its document and widget to the
//! same renderer, frame route and shutdown path.
pub(crate) use super::document::Command;
use super::{
    document,
    widget::{self, ImplCommand},
};
use crate::controller::begin_frame_source::{BeginFrame, LogicalBeginFrameSource};
use crate::controller::chrome::{self, web_contents};
use crate::controller::viewport::{PageInsets, ResizeRequest, Viewport, WindowGeometry};
use crate::controller::page_error::{error_kind, panic_error, ConsoleMessage, PageError};
use crate::controller::page_presentation::Document;
use crate::controller::window_runtime;
use browser_renderer::{BrowserRenderer, Next, TaskRunner};
use foundation::begin_frame::BeginFrameSource;
use interaction::input_events::web::{InputEventResultSource, InputEventResultState};
use interaction::input_events::*;
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

// The trace context of ordinary WebContents, independent of a tab's PageId.
pub(crate) const CONTENT_TRACE_TARGET: u64 = 1;

pub(super) type EventSink = Arc<dyn Fn(Document, Event) + Send + Sync>;

/// The compositor phase and all Page lifetimes share this window's routes.
#[derive(Clone)]
pub(super) struct FrameRoutes {
    entries: Arc<Mutex<BTreeMap<Document, Arc<FrameRoute>>>>,
}

impl FrameRoutes {
    pub(super) fn connect(source: &LogicalBeginFrameSource) -> io::Result<Self> {
        let routes = Self {
            entries: Default::default(),
        };
        let ticks = routes.clone();
        source.SetClient(Arc::new(move |frame| ticks.begin_frame(frame)))?;
        Ok(routes)
    }

    fn attach(&self, route: FrameRoute) {
        self.entries
            .lock()
            .unwrap()
            .insert(route.document, Arc::new(route));
    }

    fn detach(&self, document: Document) {
        self.entries.lock().unwrap().remove(&document);
    }

    fn begin_frame(&self, frame: BeginFrame) {
        // Release the registry before posting to any compositor task runner.
        let targets: Vec<_> = self
            .entries
            .lock()
            .unwrap()
            .values()
            .filter(|route| route.visible.load(Ordering::Acquire))
            .cloned()
            .collect();
        for target in targets {
            target.begin_frame(frame);
        }
    }
}

struct FrameRoute {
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
    fn begin_frame(&self, frame: BeginFrame) {
        if self.subscription.expected() {
            let _ = self.frames.send(window_runtime::Command::SurfaceDamageExpected {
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
    DevToolsReply {
        request: u64,
        ready: bool,
    },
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
/// The Page's BeginFrameSource: Blink's ChromeClient::ScheduleAnimation ->
/// LayerTreeHost::SetNeedsAnimate -> ProxyMain (proxy_main.cc:715-723) once
/// the main compositor half exists on the document thread.
pub(super) struct FrameDemand {
    frame_source: Arc<dyn BeginFrameSource>,
    pub(super) animate: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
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
        let size_changed =
            self.last_sent.width != resize.viewport.width || self.last_sent.height != resize.viewport.height;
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
        if !matches!(command, Command::Stop) {
            if let Some(error) = self.failure.lock().unwrap().as_ref() {
                command.reject(error.unavailable());
                return;
            }
        }
        if let Err(mpsc::SendError(command)) = self.document_sender.send(command) {
            command.reject("Page document executor disconnected".into());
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

    pub fn mouse_leave(&self, buttons: u16, queued_at: Instant) {
        let leave = MouseEvent {
            r#type: MouseEventType::kLeave,
            position: Offset { x: -1.0, y: -1.0 },
            buttons,
            ..Default::default()
        };
        self.input(InputEvent::Mouse(leave), queued_at, 1);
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
            let _ =
                self.impl_sender.send(ImplCommand::Gesture { gesture: gesture.clone(), queued_at, samples });
            return;
        }
        // The controls document owns scrollable HTML too. Its scroll tree
        // lives on the same compositor path as a content widget's.
        if let InputEvent::Wheel(wheel) = input {
            let _ = self.impl_sender.send(ImplCommand::Wheel { wheel, queued_at, samples });
            return;
        }
        self.send(Command::Input { input, queued_at, samples });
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
            self.send(Command::Visibility { visible, changed_at: Instant::now() });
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
        let first = self.next_patch_revision.fetch_add(patches.len() as u64, Ordering::AcqRel) + 1;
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
        self.routes.detach(self.document);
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
/// All Pages use the window's renderer, frame sink and engine selection.
pub(super) struct Host {
    pub renderer: BrowserRenderer,
    pub routes: FrameRoutes,
    pub source: Arc<LogicalBeginFrameSource>,
    pub frames: mpsc::Sender<window_runtime::Command>,
    pub window: document::Window,
    pub widget_screen_origin: Option<(i32, i32, f64)>,
}

pub(super) struct Params {
    #[cfg(feature = "cdp")]
    pub inspector: Arc<crate::inspection::Inspector>,
    pub document: Document,
    pub url: String,
    pub initial_title: String,
    pub viewport: Viewport,
    pub request: loader::network::URLRequest,
    pub screen: platform::display::ScreenInfo,
    pub insets: PageInsets,
    /// The tab's session storage namespace (SessionStorageNamespaceImpl of
    /// the WebContents), shared by every Page of the tab; None for Pages
    /// outside a tab.
    pub session_storage: Option<Arc<browser::page::SessionStorageNamespace>>,
    pub transparent: bool,
    pub controls: bool,
}

impl Params {
    /// Browser-owned HTML never inherits a tab's inspector or storage namespace.
    pub fn controls(
        document: Document,
        url: impl Into<String>,
        title: impl Into<String>,
        html: &str,
        viewport: Viewport,
        screen: platform::display::ScreenInfo,
        insets: PageInsets,
    ) -> Self {
        Self {
            #[cfg(feature = "cdp")]
            inspector: Default::default(),
            document,
            url: url.into(),
            initial_title: title.into(),
            viewport,
            request: loader::network::URLRequest {
                url: chrome::data_url(html),
                ..Default::default()
            },
            screen,
            insets,
            session_storage: None,
            // BrowserView paints the backdrop below the toolbar and overlays.
            // A mounted Page paints its own background inside its slot.
            transparent: document.0 != crate::mount::MOUNTED,
            controls: true,
        }
    }
}

impl Host {
    pub fn send_widget_geometry(&self, page: &Handle, origin: Offset) {
        let Some((x, y, scale)) = self.widget_screen_origin else {
            return;
        };
        page.send(Command::ContextMenuWidgetGeometry(
            interaction::embedder::event_handler::NativeContextMenuWidgetGeometry {
                screen_origin_dip: gfx::Point::new(
                    x.saturating_add(origin.x.round() as i32),
                    y.saturating_add(origin.y.round() as i32),
                ),
                blink_to_dip_scale: (1.0 / scale) as f32,
            },
        ));
    }

    /// Popups and hidden mounts start in the window's overlay viewport.
    pub fn create_child(
        &self,
        geometry: &WindowGeometry,
        document: Document,
        url: impl Into<String>,
        title: impl Into<String>,
        html: &str,
    ) -> io::Result<Handle> {
        self.create(
            Params::controls(
                document,
                url,
                title,
                html,
                geometry.root.overlay(),
                geometry.display.screen,
                geometry.overlay_insets(),
            ),
            geometry.root.overlay_origin(),
        )
    }

    pub fn create(&self, params: Params, origin: Offset) -> io::Result<Handle> {
        let _trace = browser_tracing::span("browser", "Host.CreatePage");
        let window = self.window.clone();
        let page_services = window.services.page_services()?;
        let document = params.document;
        let controls = params.controls;
        let (doc_queue, impl_queue) = self.renderer.queues(document.0, controls)?;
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
        let source = Arc::new(FrameDemand { frame_source: self.source.clone(), animate: Mutex::new(None) });
        // The parent registers Surface placement before enabling frame delivery.
        let visible = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(Mutex::new(None));
        let terminate_script = Arc::new(AtomicBool::new(false));
        let reporter = ErrorReporter {
            terminate_script: terminate_script.clone(),
            document,
            url: Arc::new(Mutex::new(params.url.clone())),
            events: window.events.clone(),
            failure: failure.clone(),
            visible: visible.clone(),
            routes: self.routes.clone(),
            document_sender: doc_sender.clone(),
            impl_sender: impl_sender.clone(),
        };
        let subscription = Arc::new(FrameSubscription::default());
        self.routes.attach(FrameRoute {
            sender: impl_sender.clone(),
            visible: visible.clone(),
            document,
            subscription: subscription.clone(),
            frames: self.frames.clone(),
        });
        let impl_reporter = reporter.clone();
        let widget = widget::Client {
            document,
            main: doc_sender.clone(),
            frames: self.frames.clone(),
            source: self.source.clone(),
            subscription: subscription.clone(),
            visual_properties_ack,
            viewport: params.viewport,
            scroll: window.context.options.input.scroll,
            events: window.events.clone(),
        };
        let impl_raster_executor = self.renderer.raster_executor();
        let page_allocator = window.context.memory_allocator.child_with_title("Page", &params.initial_title);
        let raster_allocator = page_allocator.child("CompositorRaster");
        let discardable_memory = window.context.discardable_memory.clone();
        let panic_reporter = reporter.clone();
        let engines = window.assembly;
        let font_render = window.context.options.fonts.render;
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
                    let mut turn = widget::run(
                        widget,
                        engines,
                        raster_allocator,
                        discardable_memory,
                        font_render,
                        impl_raster_executor,
                        impl_receiver,
                        impl_self,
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
        let doc_reporter = reporter.clone();
        let finished = reporter.clone();
        doc_queue
            .register(
                target_id,
                panic_error,
                move |doc_receiver, wake| {
                    document::run(
                        page_allocator,
                        window,
                        page_services,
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
        let page = Handle {
            terminate_script,
            selection: Default::default(),
            subscription,
            document,
            document_sender: doc_sender,
            impl_sender,
            visible,
            routes: self.routes.clone(),
            source,
            controls,
            failure,
            surface_evicted: std::cell::Cell::new(false),
            next_patch_revision: AtomicU64::new(0),
            visual_properties,
        };
        self.send_widget_geometry(&page, origin);
        Ok(page)
    }
}

// Equivalent responsibility to WebContentsImpl::RenderViewTerminated and its
// PrimaryMainFrameRenderProcessGone notification: terminate this producer,
// publish its status, leave other producers and the window event loop alive.
#[derive(Clone)]
pub(super) struct ErrorReporter {
    pub(super) terminate_script: Arc<AtomicBool>,
    document: Document,
    pub(super) url: Arc<Mutex<String>>,
    events: EventSink,
    failure: Arc<Mutex<Option<PageError>>>,
    visible: Arc<AtomicBool>,
    routes: FrameRoutes,
    document_sender: TaskRunner<Command>,
    impl_sender: TaskRunner<ImplCommand>,
}
impl ErrorReporter {
    pub(super) fn event(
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
    pub(super) fn emit(&self, error: PageError) {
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
    pub(super) fn console_message(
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
                &[("view_id", self.document.0 as f64), ("document_generation", self.document.1 as f64)],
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
        self.routes.detach(self.document);
        self.terminate_script.store(true, Ordering::Release);
        let _ = self.document_sender.send(Command::Stop);
        let _ = self.impl_sender.send(ImplCommand::Stop);
        self.emit(event);
    }
}
#[cfg(test)]
mod queue_tests {
    use super::*;
    use std::time::Duration;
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
        request.insets.safe_area =
            Some(platform::display::SafeAreaInsets { left: 48, right: 48, ..Default::default() });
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
        let initial =
            Viewport { toolbar_height: 0, toolbar_at_bottom: false, width: 800, height: 600, scale: 1.0 };
        let started = Instant::now();
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        throttle.resize(ResizeRequest::new(Viewport { width: 900, ..initial }, started));
        throttle.resize(ResizeRequest::new(
            Viewport { width: 1000, ..initial },
            started + Duration::from_millis(1),
        ));
        assert!(matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)));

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
        let initial =
            Viewport { toolbar_height: 0, toolbar_at_bottom: false, width: 800, height: 600, scale: 1.0 };
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        throttle.ack();
        throttle.resize(ResizeRequest::new(initial, Instant::now()));
        assert!(matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(!throttle.ack_pending);
    }

    #[test]
    fn shown_sync_restores_resize_dropped_while_hidden() {
        let (sender, receiver) = TaskRunner::test_channel();
        let initial =
            Viewport { toolbar_height: 0, toolbar_at_bottom: false, width: 800, height: 600, scale: 1.0 };
        let resized = Viewport { width: 1000, ..initial };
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
        throttle.resize(ResizeRequest::new(resized, started + Duration::from_millis(1)));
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
        let initial =
            Viewport { toolbar_height: 0, toolbar_at_bottom: false, width: 800, height: 600, scale: 1.0 };
        let mut throttle = VisualPropertiesThrottle::new(sender, initial, PageInsets::default());
        throttle.ack();
        for scale in [1.5, 2.0] {
            throttle.resize(ResizeRequest::new(Viewport { scale, ..initial }, Instant::now()));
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
