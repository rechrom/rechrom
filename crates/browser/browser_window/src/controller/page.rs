//! Window ownership of a Page. Connect its document and widget to the
//! same renderer, frame route and shutdown path.
pub(crate) use super::document::Command;
pub(crate) use browser_ui::Patch;
use super::{
    document,
    widget::{self, ImplCommand},
};
use crate::controller::viewport::{PageInsets, ResizeRequest, Viewport, WindowGeometry};
use crate::controller::page_error::{error_kind, panic_error, ConsoleMessage, PageError};
use window_compositor::{Document, PageFrameSink, WindowCompositor};
use browser::page::PageHostInput;
use browser_renderer::{BrowserRenderer, PageClient, TaskRunner};
use foundation::begin_frame::BeginFrameSource;
use interaction::input_events::*;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

pub(crate) use window_compositor::CONTENT_TRACE_TARGET;

/// Bound at creation so a producer can only report its own document generation.
pub(super) type EventSink = Arc<dyn Fn(Event) + Send + Sync>;

pub(crate) enum Event {
    SurfaceChanged(window_compositor::SurfaceUpdate),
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
    BrowserUI(browser_ui::Action),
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
    ControlActivated(String),
    PageClientEffect(browser::page::EventHandlerChromeEffect),
    CaptureMouseEventsToWidget(bool),
    Autoscroll(interaction::embedder::event_handler::AutoscrollHostEffect),
    TouchHandled(u32),
    TouchTextInput {
        request: u32,
        target: interaction::queries::TextInputTarget,
    },
    Feedback {
        caret: Option<browser::page::CaretRect>,
        text_input: Option<interaction::queries::TextInputState>,
    },
    BrowserLayout(browser_ui::Layout, Option<ResizeRequest>),
    Error(PageError),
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
    pub selection: crate::controller::touch_selection::TouchSelectionController,
    pub document: Document,
    endpoint: Arc<Endpoint>,
    surface_evicted: std::cell::Cell<bool>,
    next_patch_revision: AtomicU64,
}
impl Handle {
    pub fn send(&self, command: Command) {
        if let Some(error) = self.endpoint.failure.lock().unwrap().as_ref() {
            command.reject(error.unavailable());
            return;
        }
        if let Err(mpsc::SendError(command)) = self.endpoint.main.send(command) {
            command.reject("Page document executor disconnected".into());
        }
    }
    /// Only the owned arguments cross threads. Construct the Page input on
    /// its owner in the same queue slot as any other user-blocking task.
    pub(super) fn apply(&self, input: impl FnOnce() -> PageHostInput<'static> + Send + 'static) {
        self.send(Command::PageTask(Box::new(move |page| page.Apply(input()))));
    }

    pub(super) fn acknowledge_history(&self, entry: web_contents::HistoryEntry) {
        self.apply(move || PageHostInput::SessionHistoryState {
            acknowledged: entry.item,
            state: entry.state,
        });
    }

    pub fn failed(&self) -> bool {
        self.endpoint.failure.lock().unwrap().is_some()
    }
    pub fn copy_output_fence(&self) {
        if !self.failed() {
            let _ = self.endpoint.compositor.send(ImplCommand::CopyOutputFence);
        }
    }
    pub fn touch_arbitration_changed(&self, change: TouchArbitrationChange) {
        let _ = self.endpoint.compositor.send(ImplCommand::TouchArbitrationChanged(change));
    }

    pub fn mouse_leave(&self, buttons: u16, queued_at: Instant) {
        let leave = MouseEvent {
            r#type: MouseEventType::kLeave,
            position: Offset { x: -1.0, y: -1.0 },
            buttons,
            ..Default::default()
        };
        self.input(InputEvent::Mouse(leave), queued_at);
    }

    pub fn input(&self, input: InputEvent, queued_at: Instant) {
        if self.failed() {
            return;
        }
        let command = match input {
            InputEvent::Touch(touch) => {
                let pending = touch.sample_time.map(|_| self.endpoint.sink.admit_input());
                ImplCommand::Touch { touch, queued_at, pending }
            }
            InputEvent::Gesture(gesture) => ImplCommand::PageTask {
                task: browser::page::CompositorThreadTask::Gesture(gesture),
                blocking: false,
                queued_at,
            },
            InputEvent::Wheel(wheel) => ImplCommand::Wheel { wheel, queued_at, samples: 1 },
            input => {
                if matches!(input, InputEvent::Key(_)) {
                    let _ = self.endpoint.compositor.send(ImplCommand::StopFling);
                }
                self.send(Command::Input { input, queued_at });
                return;
            }
        };
        // Only sampled touches request an impl frame. Asking ProxyMain to
        // animate here would also schedule a document frame per contact.
        let sampled = matches!(command, ImplCommand::Touch { pending: Some(_), .. });
        if self.endpoint.compositor.send(command).is_ok() && sampled {
            self.endpoint.sink.request_impl_frame();
        }
    }

    pub fn surface_evicted(&self) {
        // The Display callback can race a rapid switch back to this tab.
        if self.endpoint.sink.visible() {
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
        let changed = self.endpoint.sink.set_visible(visible);
        if changed {
            let changed_at = Instant::now();
            self.apply(move || PageHostInput::Visibility(visible, changed_at));
        }
        if !visible {
            self.endpoint.visual_properties.lock().unwrap().hidden();
        }
        if visible && changed {
            self.endpoint.sink.request_begin_frame();
        }
    }
    pub fn resize(&self, resize: ResizeRequest) {
        if self.failed() {
            return;
        }
        self.endpoint.visual_properties.lock().unwrap().resize(resize);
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
        let count = patches.len() as u64;
        let previous = self.next_patch_revision.fetch_add(count, Ordering::AcqRel);
        let batch = patches.into_iter().enumerate()
            .map(|(i, patch)| (Some(previous + i as u64 + 1), patch))
            .collect();
        self.send(Command::Patch(batch));
        previous + count
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // Let an in-flight document turn finish its commit. The renderer
        // stops the compositor only after the document has detached.
        self.endpoint.stop_document();
    }
}
/// All Pages use the window's renderer, frame sink and engine selection.
pub(super) struct Host {
    pub commands: mpsc::Sender<super::Command>,
    pub renderer: BrowserRenderer,
    pub compositor: WindowCompositor,
    pub window: document::Window,
    pub widget_screen_origin: Option<(i32, i32, f64)>,
}

/// Only a WebContents supplies a storage namespace and inspection target.
pub(super) struct TabServices {
    pub session_storage: Arc<browser::page::SessionStorageNamespace>,
    #[cfg(feature = "cdp")]
    pub inspector: Arc<crate::inspection::Inspector>,
}

pub(super) struct Params {
    pub tab: Option<TabServices>,
    pub controls: Option<browser_ui::NativeScript>,
    pub preferences: browser::PagePreferences,
    pub document: Document,
    pub url: String,
    pub initial_title: String,
    pub viewport: Viewport,
    pub request: loader::network::URLRequest,
    pub screen: platform::display::ScreenInfo,
    pub insets: PageInsets,
    pub transparent: bool,
}

impl Host {
    /// The embedding owns the CSS viewport of a browser UI slot. Mobile
    /// viewport negotiation inside it would rescale its input coordinates.
    pub fn html_params(
        &self,
        document: Document,
        url: impl Into<String>,
        title: impl Into<String>,
        html: &str,
        viewport: Viewport,
        screen: platform::display::ScreenInfo,
        insets: PageInsets,
    ) -> Params {
        Params {
            tab: None,
            controls: None,
            preferences: browser::PagePreferences {
                touch_zoom: false,
                viewport_enabled: false,
                viewport_meta_enabled: false,
                main_frame_clips_content: true,
                ..self.window.preferences
            },
            document,
            url: url.into(),
            initial_title: title.into(),
            viewport,
            request: loader::network::URLRequest {
                url: browser_ui::data_url(html),
                ..Default::default()
            },
            screen,
            insets,
            // BrowserUI paints the backdrop below the toolbar and overlays.
            // A mounted Page paints its own background inside its slot.
            transparent: document.0 != crate::mount::MOUNTED,
        }
    }

    pub fn send_widget_geometry(&self, page: &Handle, origin: Offset) {
        let Some((x, y, scale)) = self.widget_screen_origin else {
            return;
        };
        let geometry = interaction::embedder::event_handler::NativeContextMenuWidgetGeometry {
            screen_origin_dip: gfx::Point::new(
                x.saturating_add(origin.x.round() as i32),
                y.saturating_add(origin.y.round() as i32),
            ),
            blink_to_dip_scale: (1.0 / scale) as f32,
        };
        page.apply(move || PageHostInput::ContextMenuWidgetGeometry(geometry));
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
            self.html_params(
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
        let viewport = params.viewport;
        let insets = params.insets;
        let url = params.url.clone();
        let scroll = window.context.options.input.scroll;
        let page_allocator = window.context.memory_allocator.child_with_title("Page", &params.initial_title);
        let discardable_memory = window.context.discardable_memory.clone();
        let engines = window.assembly;
        let font_render = window.context.options.fonts.render;
        let target_id = match document.0 {
            0 => window_compositor::TOOLBAR_TRACE_TARGET,
            crate::mount::MOUNTED => browser_tracing::UNTRACED_TARGET,
            _ => CONTENT_TRACE_TARGET,
        };
        let endpoint = self.renderer.start_page(
            document.0,
            target_id,
            page_allocator,
            |main, compositor| {
                let ticks = compositor.clone();
                let sink = self.compositor.attach(document, move |frame| {
                    let _ = ticks.send(ImplCommand::Tick(frame));
                });
                let commands = self.commands.clone();
                let events = Arc::new(move |event| {
                    let _ = commands.send(super::Command::PageEvent(document, event));
                });
                let visual_properties = Arc::new(Mutex::new(VisualPropertiesThrottle::new(
                    main.clone(), viewport, insets,
                )));
                Endpoint {
                    main,
                    compositor,
                    sink,
                    events,
                    viewport,
                    scroll,
                    visual_properties,
                    terminate_script: Arc::new(AtomicBool::new(false)),
                    url: Mutex::new(url),
                    failure: Mutex::new(None),
                }
            },
            move |client, queue, executor, raster| {
                widget::run(client, engines, raster, discardable_memory, font_render, executor, queue)
            },
            move |client, sequence, page| {
                document::run(page, window, page_services, params, sequence, client)
            },
        )?;
        endpoint.sink.request_begin_frame();
        let page = Handle {
            selection: Default::default(),
            document,
            endpoint,
            surface_evicted: std::cell::Cell::new(false),
            next_patch_revision: AtomicU64::new(0),
        };
        self.send_widget_geometry(&page, origin);
        Ok(page)
    }
}

/// One connection per document generation, shared by the window handle,
/// the document owner and its compositor. Only the handle owns normal shutdown.
pub(super) struct Endpoint {
    pub main: TaskRunner<Command>,
    pub compositor: TaskRunner<ImplCommand>,
    pub sink: Arc<PageFrameSink>,
    pub events: EventSink,
    pub viewport: Viewport,
    pub scroll: platform::ScrollPreferences,
    pub terminate_script: Arc<AtomicBool>,
    url: Mutex<String>,
    failure: Mutex<Option<PageError>>,
    visual_properties: Arc<Mutex<VisualPropertiesThrottle>>,
}

impl Endpoint {
    pub(super) fn document(&self) -> Document {
        self.sink.document()
    }

    pub(super) fn commit_url(&self, url: &str) {
        if !url.starts_with("data:") {
            *self.url.lock().unwrap() = url.into();
        }
    }

    pub(super) fn emit(&self, event: Event) {
        (self.events)(event);
    }

    pub(super) fn post(&self, message: browser::page::CompositorMessage) {
        let _ = self.main.send(Command::Compositor(message));
    }

    fn stop_document(&self) {
        self.sink.detach();
        // Stop cannot preempt an executing script. Signal just this Page's
        // VM, then let its owner perform teardown after the turn unwinds.
        self.terminate_script.store(true, Ordering::Release);
        let _ = self.main.send(Command::Stop);
    }

    pub(super) fn visual_properties_ack(&self) -> Arc<dyn Fn() + Send + Sync> {
        // A submitted frame can outlive its Page. Retain only the throttle.
        let properties = self.visual_properties.clone();
        Arc::new(move || properties.lock().unwrap().ack())
    }

    pub(super) fn error(
        &self,
        stage: &'static str,
        kind: &'static str,
        message: String,
        resource_url: Option<String>,
    ) -> PageError {
        PageError {
            document: self.document(),
            url: self.url.lock().unwrap().clone(),
            stage,
            kind,
            terminal: false,
            message,
            resource_url,
            stack: None,
        }
    }
    pub(super) fn report(&self, error: PageError) {
        if browser_tracing::enabled() {
            browser_tracing::instant_with_text(
                "error",
                "PageError",
                &format!("{}: {}", error.stage, error.message),
                &[
                    ("view_id", self.document().0 as f64),
                    ("document_generation", self.document().1 as f64),
                    ("terminal", error.terminal as u8 as f64),
                ],
            );
        }
        self.emit(Event::Error(error));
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
            document: self.document(),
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
                &[("view_id", self.document().0 as f64), ("document_generation", self.document().1 as f64)],
            );
        }
        message.emit_stderr();
    }
}

impl PageClient for Endpoint {
    const PANIC_ERROR: fn(Box<dyn std::any::Any + Send>) -> io::Error = panic_error;

    fn after_detach() {
        foundation::CollectLayoutHeapAfterDetach();
    }

    fn failed(&self, stage: &'static str, error: io::Error) {
        let stage = match stage {
            "compositor" if crate::controller::page_error::is_raster_error(&error) => "raster",
            _ => stage,
        };
        let mut event = self.error(stage, error_kind(&error), error.to_string(), None);
        event.terminal = true;
        let mut failure = self.failure.lock().unwrap();
        if failure.is_some() {
            return;
        }
        *failure = Some(event.clone());
        drop(failure);
        self.stop_document();
        let _ = self.compositor.send(ImplCommand::Stop);
        self.report(event);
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

        // BrowserUI accepts the new root viewport while the renderer still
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
