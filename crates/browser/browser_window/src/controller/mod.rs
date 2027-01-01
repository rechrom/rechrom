//! One window controller owns its tabs, focus, input routing and
//! Surface bindings; it never calls DOM, JS, lifecycle, paint or raster.
mod begin_frame_source;
pub(super) mod chrome;
mod color_chooser;
#[cfg(feature = "cdp")]
mod devtools_drag;
#[cfg(feature = "cdp")]
pub(super) mod devtools_host;
mod display;
mod engine;
mod favicon;
mod file_chooser;
mod routing;
mod page_dom;
mod page_error;
mod page_presentation;
mod overlays;
mod root;
mod document;
mod page;
mod widget;
pub(super) mod assembly;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
mod screencast;
mod tabs;
mod touch_selection;
mod viewport;
mod views;
mod window_compositor;
mod window_runtime;
mod window_surface;

#[cfg(feature = "devtools-panel")]
pub(super) mod tools_page;
pub(super) use begin_frame_source::OrderedBeginFrameSource;
pub(super) use engine::{
    Command, DisplayProperties, FatalError, Output, ResizeRequest, UserEvent, Viewport,
};
#[cfg(test)]
pub(super) use page_error::PageError;
pub(super) use page_presentation::Document as DocumentId;
pub(super) use views::MOUNT_POINTS;
pub(super) use window_surface::DisplayTarget;

use base_containers::FlatMap;
use crate::WindowOptions;
use browser_renderer::BrowserRenderer;
use self::{
    chrome::controls::Action as ChromeAction,
    viewport::WindowGeometry,
    routing::{InputSurfaceRouting, NativeDropRoute, SurfaceRoute},
    page_presentation::{Document, SurfaceUpdate},
    overlays::{Popup, SelectPopup, ValidationOverlay},
    root::BrowserRoot,
    page::{Event, Handle, Patch},
    views::{BrowserView, MenuKind, EMBEDDED_VIEWS},
};
use interaction::input_events::*;
use web_contents::HistoryNavigation;
use std::{
    io,
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};
mod mounted_pages;
mod sidebar;

enum Message {
    Window(Command),
    Page(Document, Event),
}

/// Collapse only the resize samples that are already adjacent in the window
/// inbox.  Chromium treats a stream of visual-properties updates as a
/// latest-value transaction, but never moves one across input or renderer
/// messages.  Keeping the first non-resize message aside preserves that same
/// ordering boundary while avoiding toolbar/page/Scene work for intermediate
/// native sizes that can no longer be presented.
fn coalesce_pending_resizes(
    first: Message,
    inbox: &mpsc::Receiver<Message>,
    pending: &mut Option<Message>,
) -> Message {
    let Message::Window(Command::Resize(mut resize)) = first else {
        return first;
    };
    loop {
        match inbox.try_recv() {
            Ok(Message::Window(Command::Resize(next)))
                if !resize.viewport.valid() || next.viewport.valid() =>
            {
                resize.merge(next)
            }
            Ok(message) => {
                *pending = Some(message);
                break;
            }
            Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
        }
    }
    Message::Window(Command::Resize(resize))
}

#[inline]
fn root_resize_changes_visual_properties(current: Viewport, requested: Viewport) -> bool {
    requested.valid() && requested != current
}

pub(crate) const TOOLBAR: Document = (0, 0);

enum HandleCapture {
    Dragging(Document),
    // Consume the remainder of a cancelled sequence even after navigation.
    Draining,
}

/// Lives on the browser sequence. The UI loop owns the corresponding
/// BrowserWindow and keeps the native PlatformWindow on the UI sequence.
pub(crate) struct Controller {
    pages: page::Host,
    mounted: FlatMap<crate::PageId, mounted_pages::Entry>,
    mounted_focus: Option<crate::PageId>,
    sidebar: sidebar::Divider,
    #[cfg(feature = "devtools-panel")]
    devtools: tools_page::Panel,
    #[cfg(feature = "cdp")]
    cdp: crate::CdpEndpoint,
    #[cfg(feature = "cdp")]
    picker: std::sync::Weak<crate::inspection::dom::Picker>,
    target_drag: Option<NativeDropRoute>,
    display: engine::DisplayProperties,
    widget_screen_origin: Option<(i32, i32, f64)>,
    viewport: Viewport,
    viewport_inset_bottom: u32,
    output: Output,
    toolbar: Option<BrowserRoot>,
    tabs: tabs::Tabs<Handle>,
    validation_overlay: Option<ValidationOverlay>,
    validation_generation: u64,
    popup: Option<Popup>,
    popup_generation: u64,
    select_popup: Option<SelectPopup>,
    select_popup_generation: u64,
    in_toolbar: bool,
    input_surfaces: InputSurfaceRouting,
    handle_capture: Option<HandleCapture>,
    text_input_owner: Option<Document>,
    active: bool,
    visible: bool,
    source: Arc<begin_frame_source::LogicalBeginFrameSource>,
    frames: mpsc::Sender<window_runtime::Command>,
    services: Arc<platform::host::WindowServices>,
    input_regions: chrome::controls::InputRegions,
    wheel_input: browser::mouse_wheel_phase_handler::MouseWheelPhaseHandler,
}

/// A live producer with permission to send window events. Provisional
/// pages have a separate commit path and never receive this role.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageSource {
    Toolbar,
    Menu,
    ActiveTab,
    BackgroundTab,
}

#[cfg(test)]
mod tests {
    use super::{
        coalesce_pending_resizes, root_resize_changes_visual_properties, Message,
    };
    use super::engine::{Command, ResizeRequest, Viewport};
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn host_coalesces_only_adjacent_resize_samples() {
        let (sender, inbox) = mpsc::channel();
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
            .send(Message::Window(Command::Resize(request(901, 1))))
            .unwrap();
        sender
            .send(Message::Window(Command::Resize(request(902, 2))))
            .unwrap();
        sender.send(Message::Window(Command::Redraw)).unwrap();
        sender
            .send(Message::Window(Command::Resize(request(903, 3))))
            .unwrap();

        let mut pending = None;
        let merged = coalesce_pending_resizes(
            Message::Window(Command::Resize(request(900, 0))),
            &inbox,
            &mut pending,
        );
        let Message::Window(Command::Resize(merged)) = merged else {
            panic!("resize must remain a resize");
        };
        assert_eq!(merged.viewport.width, 902);
        assert_eq!(merged.root_viewport.width, 902);
        assert_eq!(merged.queued_at, queued_at);
        assert_eq!(merged.samples, 3);
        assert!(matches!(
            pending.take(),
            Some(Message::Window(Command::Redraw))
        ));

        // The resize after Redraw remains queued.  Coalescing cannot move a
        // visual-properties update across an observable host message.
        let Message::Window(Command::Resize(next)) = inbox.recv().unwrap() else {
            panic!("resize after ordering boundary must remain queued");
        };
        assert_eq!(next.viewport.width, 903);
        assert_eq!(next.samples, 1);
    }

    #[test]
    fn identical_root_visual_properties_are_a_no_op() {
        let current = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 900,
            height: 700,
            scale: 2.0,
        };
        assert!(!root_resize_changes_visual_properties(current, current));
        assert!(!root_resize_changes_visual_properties(
            current,
            Viewport {
                width: 0,
                ..current
            }
        ));
        assert!(root_resize_changes_visual_properties(
            current,
            Viewport {
                width: 901,
                ..current
            }
        ));
        assert!(root_resize_changes_visual_properties(
            current,
            Viewport {
                scale: 1.0,
                ..current
            }
        ));
    }

    #[test]
    fn display_binding_remains_an_ordering_boundary_for_duplicate_resize() {
        let (sender, inbox) = mpsc::channel();
        let viewport = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 900,
            height: 700,
            scale: 2.0,
        };
        let request = ResizeRequest::new(viewport, Instant::now());
        sender
            .send(Message::Window(Command::DisplayChanged(
                viewport.virtual_display(),
            )))
            .unwrap();
        sender
            .send(Message::Window(Command::Resize(request)))
            .unwrap();

        let mut pending = None;
        let resize = coalesce_pending_resizes(
            Message::Window(Command::Resize(request)),
            &inbox,
            &mut pending,
        );
        assert!(matches!(resize, Message::Window(Command::Resize(_))));
        assert!(matches!(
            pending,
            Some(Message::Window(Command::DisplayChanged(_)))
        ));
        assert!(matches!(
            inbox.recv().unwrap(),
            Message::Window(Command::Resize(_))
        ));
    }
}

/// A native binding or offscreen target, prepared on its owning sequence.
/// The frame source, output and event receiver always travel together.
pub(super) struct Surface {
    pub(crate) services: Arc<platform::host::WindowServices>,
    pub(crate) layout: Option<crate::layout::BrowserLayout>,
    pub(crate) viewport: Viewport,
    pub(crate) output: Output,
    pub(crate) target: window_surface::DisplayTarget,
    pub(crate) frame_source: begin_frame_source::OrderedBeginFrameSource,
    pub(crate) display: engine::DisplayProperties,
}

/// The single owner of window shutdown. DevTools can clone the command
/// sender and IME callbacks borrow it weakly without extending this lifetime.
pub(super) struct Connection {
    commands: std::rc::Rc<mpsc::Sender<Command>>,
    #[cfg(feature = "cdp")]
    cdp: Option<crate::CdpEndpoint>,
}

impl Connection {
    pub(super) fn from_sender(commands: mpsc::Sender<Command>) -> Self {
        Self {
            commands: std::rc::Rc::new(commands),
            #[cfg(feature = "cdp")]
            cdp: None,
        }
    }

    #[cfg(feature = "cdp")]
    pub(super) fn cdp(&self) -> Option<&crate::CdpEndpoint> {
        self.cdp.as_ref()
    }

    #[cfg(feature = "cdp")]
    pub(super) fn report_page_error(&self, error: &page_error::PageError) {
        if let Some(cdp) = &self.cdp {
            cdp.page_error(error.json());
        }
    }

    pub(super) fn commands(&self) -> &mpsc::Sender<Command> {
        &self.commands
    }

    pub(super) fn weak_commands(&self) -> std::rc::Weak<mpsc::Sender<Command>> {
        std::rc::Rc::downgrade(&self.commands)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

impl Connection {
    /// Connect a window to its selected browser context and renderer.
    /// Dropping the returned handle requests shutdown on the host sequence.
    pub(super) fn new(
        context: Arc<browser::BrowserContext>,
        renderer: BrowserRenderer,
        options: WindowOptions,
        target: Surface,
    ) -> io::Result<Self> {
        let WindowOptions { address, preferences, pages, raster, display: engines, max_saved_frames, scheduler } = options;
        let Surface {
            services,
            layout,
            viewport,
            output,
            target,
            frame_source,
            display,
        } = target;
        let config = assembly::DisplayConfig::new(
            &target, raster, engines, max_saved_frames,
        );
        if !viewport.valid() {
            return Err(io::Error::other("invalid window viewport"));
        }
        // A pulse must not overtake input already sent to this window. Post it
        // through the same FIFO before dispatching either cc or Viz, regardless
        // of the platform's gesture recognizer. Never wait on the clock thread.
        let (sender, receiver) = mpsc::channel();
        let queue = sender.clone();
        frame_source.order_after_input(Arc::new(move |frame| {
            let _ = queue.send(Command::BeginFrame(frame));
        }))?;

        let routes: page::FrameRoutes = Arc::new(Mutex::new(Default::default()));
        let ticks = routes.clone();
        let compositor_source = frame_source.GetFrameSource(1)?;
        compositor_source.SetClient(Arc::new(move |frame| {
            let targets: Vec<_> = ticks
                .lock()
                .unwrap()
                .values()
                .filter(|route| route.visible())
                .cloned()
                .collect();
            for route in targets {
                route.begin_frame(frame);
            }
        }))?;
        // Input is routed on receipt; compositor pulses and window draw deadlines
        // are separate phases of the common physical clock.
        frame_source
            .GetFrameSource(0)?
            .SetClient(Arc::new(|_| {}))?;
        let initialize_input = context.options.presentation_thread.clone();
        #[cfg(feature = "cdp")]
        let mailbox = matches!(target, window_surface::DisplayTarget::Window(_))
            .then(|| output.mailbox.clone());
        let frames = window_runtime::spawn(
            context.options.presentation_thread.clone(),
            context.options.fonts.render,
            context.memory_allocator.child("WindowRaster"),
            config,
            scheduler,
            target,
            output.clone(),
            frame_source.GetFrameSource(2)?,
        )?;
        let (messages, inbox) = mpsc::channel();
        let events_sender = messages.clone();
        let events: Arc<dyn Fn(Document, Event) + Send + Sync> = Arc::new(move |document, event| {
            let _ = events_sender.send(Message::Page(document, event));
        });
        std::thread::Builder::new()
            .name("browser-host-input".into())
            .spawn(move || {
                // Browser IO-thread role: Chromium starts it as kPresentation
                // because its IPCs gate display work
                // (content/browser/scheduler/browser_task_executor.cc:300-303).
                initialize_input();
                while let Ok(command) = receiver.recv() {
                    let stop = matches!(command, Command::Stop);
                    if messages.send(Message::Window(command)).is_err() || stop {
                        break;
                    }
                }
            })?;
        let source = compositor_source;
        // BrowserView constructs the initial TabView before its first layout. Keep
        // the same ownership boundary here: the toolbar parser receives the first
        // tab in its initial document, so startup metadata changes update existing
        // nodes instead of replacing an empty connected subtree asynchronously.
        let tabs = tabs::Tabs::new();
        let handle = Self::from_sender(sender);
        #[cfg(feature = "cdp")]
        let (handle, cdp) = {
            let mut handle = handle;
            let cdp = crate::CdpEndpoint::new(
                handle.commands().clone(), viewport, mailbox, &tabs.active, &address, layout.is_some(),
            );
            handle.cdp = Some(cdp.clone());
            (handle, cdp)
        };
        let initialize_host = context.options.presentation_thread.clone();
        let scroll = context.options.input.scroll;
        let pages = page::Host {
            renderer,
            routes,
            source: source.clone(),
            frames: frames.clone(),
            window: document::Window {
                assembly: pages,
                preferences,
                context,
                services: services.clone(),
                events,
            },
        };
        let toolbar = layout
            .map(|layout| BrowserRoot::new(&pages, layout, &tabs, viewport, &display))
            .transpose()?;
        std::thread::Builder::new()
            .name("browser-host".into())
            .spawn(move || {
                initialize_host();
                let _trace_scope = browser_tracing::scope(browser_tracing::Context {
                    target_id: 1,
                    ..Default::default()
                });
                let window = Controller {
                    pages,
                    mounted: FlatMap::new(),
                    mounted_focus: None,
                    sidebar: Default::default(),
                    #[cfg(feature = "devtools-panel")]
                    devtools: Default::default(),
                    #[cfg(feature = "cdp")]
                    cdp,
                    #[cfg(feature = "cdp")]
                    picker: Default::default(),
                    target_drag: None,
                    display,
                    widget_screen_origin: None,
                    viewport,
                    viewport_inset_bottom: 0,
                    output,
                    toolbar,
                    tabs,
                    validation_overlay: None,
                    validation_generation: 0,
                    popup: None,
                    popup_generation: 0,
                    select_popup: None,
                    select_popup_generation: 0,
                    in_toolbar: false,
                    input_surfaces: InputSurfaceRouting::default(),
                    handle_capture: None,
                    text_input_owner: None,
                    active: true,
                    visible: true,
                    source,
                    frames,
                    wheel_input: browser::mouse_wheel_phase_handler::MouseWheelPhaseHandler::new(
                        scroll,
                    ),
                    services,
                    input_regions: Default::default(),
                };
                window.run(address, inbox);
            })?;
        Ok(handle)
    }
}

impl Controller {
    fn run(mut self, address: String, inbox: mpsc::Receiver<Message>) {
        // WebContentsImpl::DidStartNavigation (web_contents_impl.cc:7874-7888):
        // only a browser-initiated startup blank page or our NTP gets
        // initial address focus. Renderer-opened blank tabs stay in content.
        let focus_address = matches!(address.as_str(), "about:home" | "about:blank");
        if let Err(error) = self.navigate(
            loader::network::URLRequest {
                url: address,
                ..Default::default()
            },
            true,
            focus_address,
        ) {
            self.output.message(error);
        }
        let mut pending_message = None;
        loop {
            let now = Instant::now();
            self.expire_validation_message(now);
            // Wake even when all tabs are idle. The context owns a single
            // deadline across windows. Only sample host facts when due.
            let context = &self.pages.window.context;
            let memory_deadline = context.discardable_memory.as_ref().and_then(|memory| {
                memory.maintain_if_due(now, || (context.options.memory)().pressure)
            });
            let paint_deadline = self.toolbar.as_ref().and_then(BrowserRoot::paint_deadline);
            if paint_deadline.is_some_and(|deadline| now >= deadline) {
                self.scene();
                continue;
            }
            let message = if let Some(message) = pending_message.take() {
                message
            } else if let Some(deadline) = self
                .wheel_input
                .pending_wheel_end_deadline()
                .into_iter()
                .chain(paint_deadline)
                .chain(memory_deadline)
                .chain(
                    self.validation_overlay
                        .as_ref()
                        .and_then(|overlay| overlay.hiding_deadline),
                )
                .min()
            {
                match inbox.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(message) => message,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(command) =
                            self.wheel_input.take_due_wheel_end(Instant::now())
                        {
                            if let Err(error) = self.command(Command::Input(command)) {
                                self.output.message(error);
                            }
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match inbox.recv() {
                    Ok(message) => message,
                    Err(_) => break,
                }
            };
            let message = coalesce_pending_resizes(message, &inbox, &mut pending_message);
            if matches!(&message, Message::Window(Command::Stop)) {
                break;
            }
            let result = match message {
                Message::Window(command) => self.command(command),
                Message::Page(document, event) => self.event(document, event),
            };
            if let Err(error) = result {
                self.output.message(error);
            }
        }
        let _ = self.frames.send(window_runtime::Command::Display(
            display::Message::Stop,
        ));
    }

    fn send_widget_geometry(&self, page: &Handle, origin: Offset) {
        let Some((x, y, scale)) = self.widget_screen_origin else {
            return;
        };
        page.send(page::Command::ContextMenuWidgetGeometry(
            interaction::embedder::event_handler::NativeContextMenuWidgetGeometry {
                screen_origin_dip: gfx::Point::new(
                    x.saturating_add(origin.x.round() as i32),
                    y.saturating_add(origin.y.round() as i32),
                ),
                blink_to_dip_scale: (1.0 / scale) as f32,
            },
        ));
    }

    fn publish_widget_screen_geometry(&self) {
        if self.widget_screen_origin.is_none() {
            return;
        }
        if let Some(toolbar) = &self.toolbar {
            self.send_widget_geometry(&toolbar.page, Offset::default());
        }
        for tab in self.tabs.ordered() {
            for page in tab.pages() {
                self.send_widget_geometry(page, self.content_origin());
            }
        }
        for entry in self.mounted.values() {
            if let Some(layout) = entry.layout {
                self.send_widget_geometry(&entry.page, layout.geometry.origin);
            }
        }
        if let Some(popup) = &self.popup {
            self.send_widget_geometry(&popup.page, self.viewport.overlay_origin());
        }
    }

    fn geometry(&self) -> WindowGeometry {
        WindowGeometry {
            root: self.viewport,
            safe_area: self.display.safe_area,
            toolbar_padding: self.toolbar.as_ref().map_or(0, |root| {
                u32::from(root.view.layout.navigation.padding)
            }),
            keyboard: self.viewport_inset_bottom,
        }
    }

    fn tab_viewport(&self) -> Option<Viewport> {
        match &self.toolbar {
            Some(root) => root.content_geometry.map(|box_| box_.viewport),
            None => Some(self.viewport.overlay()),
        }
    }

    fn make_page(
        &self,
        document: Document,
        viewport: Viewport,
        request: loader::network::URLRequest,
        url: String,
        initial_title: String,
        controls: bool,
        transparent: bool,
    ) -> io::Result<Handle> {
        let _trace = browser_tracing::span("browser", "Host.CreatePage");
        // The tab's SessionStorageNamespaceImpl (NavigationControllerImpl
        // owns it per WebContents): each Page the tab creates shares it.
        let tab = self.tabs.get(document.0);
        let geometry = self.geometry();
        let (origin, insets) = if controls {
            (self.viewport.overlay_origin(), geometry.overlay_insets())
        } else {
            let origin = self.content_origin();
            (origin, geometry.tab_insets(viewport, origin))
        };
        let page = Handle::new(&self.pages, page::Params {
            #[cfg(feature = "cdp")]
            inspector: tab.map(|tab| tab.inspector.clone()).unwrap_or_default(),
            session_storage: tab.map(|tab| tab.contents.session_storage().clone()),
            load_favicon: tab.is_some(),
            document,
            url,
            initial_title,
            viewport,
            request,
            screen: self.display.screen,
            insets,
            controls,
            transparent,
        })?;
        self.send_widget_geometry(&page, origin);
        Ok(page)
    }

    fn make_overlay(
        &self,
        document: Document,
        url: &str,
        title: &str,
        html: String,
    ) -> io::Result<Handle> {
        self.make_page(
            document,
            self.viewport.overlay(),
            loader::network::URLRequest {
                url: engine::data_url(&html),
                ..Default::default()
            },
            url.into(),
            title.into(),
            true,
            true,
        )
    }

    /// BrowserView paint order. Input remains routed to the child widget
    /// and copy requests fence the same set of producers as the root.
    fn child_views(&self) -> [Option<&Handle>; EMBEDDED_VIEWS.len()] {
        let active = self.tabs.active.contents.primary_page();
        let owner = active.map(|page| page.document);
        [
            active,
            self.popup.as_ref().map(|p| &p.page),
            self.select_popup.as_ref().filter(|p| Some(p.owner) == owner).map(|p| &p.page),
            self.validation_overlay.as_ref().filter(|p| Some(p.owner) == owner).map(|p| &p.page),
        ]
    }

    fn overlay_pages(&self) -> impl Iterator<Item = &Handle> {
        [
            self.popup.as_ref().map(|popup| &popup.page),
            self.select_popup.as_ref().map(|popup| &popup.page),
            self.validation_overlay.as_ref().map(|overlay| &overlay.page),
        ].into_iter().flatten()
    }

    fn scene(&mut self) {
        #[cfg(feature = "cdp")]
        self.cdp.update(&self.tabs.active);
        let children = self.child_views().map(|page| page.map(|p| p.document));
        let mut scene = root::compose(
            self.geometry(),
            self.toolbar.as_mut(),
            &self.tabs,
            &mut self.mounted,
            children,
            &self.input_regions.drag,
        );
        #[cfg(feature = "devtools-panel")]
        if let Some(root) = &self.toolbar {
            self.devtools.sync_loading(&root.page, |id| {
                self.mounted.get(&id).is_some_and(|entry| entry.surface.is_some())
            });
        }
        scene.selection_target = self.selection_target();
        if let Some(HandleCapture::Dragging(captured)) = self.handle_capture {
            if scene.selection_target.map(|r| r.document) != Some(captured) {
                if let Some(page) = self.input_surface(captured) {
                    page.selection.cancel();
                }
                self.handle_capture = Some(HandleCapture::Draining);
            }
        }
        let _ = self.frames.send(window_runtime::Command::Display(display::Message::Scene(scene)));
        // Cross-thread frame delivery starts only after embedding metadata is
        // enqueued, so a fast new producer cannot be pruned as an orphan.
        for entry in self.mounted.values() {
            entry.page.visible(self.visible && entry.layout.is_some());
        }
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.visible(self.visible);
        }
        // A provisional frame needs BeginMainFrame to commit even before
        // its surface can replace the previous primary frame.
        for page in self.tabs.active.pages() {
            page.visible(self.visible);
        }
        for page in self.overlay_pages() {
            page.visible(self.visible);
        }
    }
    fn refresh_interaction_text_settings(&mut self) -> io::Result<()> {
        // Platform settings may have changed while the application was in the
        // background. Query on activation, outside the pointer/input hot path.
        let settings = self.services.locale.text_settings()?;
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.send(page::Command::InteractionTextSettings(settings.clone()));
        }
        for tab in self.tabs.ordered() {
            for page in tab.pages() {
                page.send(page::Command::InteractionTextSettings(settings.clone()));
            }
        }
        if let Some(popup) = &self.popup {
            popup
                .page
                .send(page::Command::InteractionTextSettings(settings));
        }
        Ok(())
    }
    fn active_pages(&mut self) {
        self.set_active_pages();
        self.update_address_focus();
    }
    fn update_address_focus(&mut self) {
        if let Some(toolbar) = &self.toolbar {
            self.patch_toolbar(vec![toolbar.view.address_focus(&self.tabs.active)]);
        }
    }
    fn clear_text_input(&mut self) {
        if self.text_input_owner.take().is_some() {
            (self.output.notify)(UserEvent::TextInputChanged { caret: None, state: None });
        }
    }
    fn set_active_pages(&mut self) {
        // TextInputManager::UpdateTextInputState / Unregister
        // (text_input_manager.cc:275-296,480-495). Do not wait for the
        // new widget to publish an editor: it may still be loading.
        let focused = if let Some(id) = self.mounted_focus {
            self.mounted.get(&id).map(|entry| entry.page.document)
        } else if self.tabs.active.omnibox.focused {
            Some(TOOLBAR)
        } else {
            self.tabs.active.contents.primary_page().map(|page| page.document)
        };
        if self.text_input_owner != focused {
            self.clear_text_input();
        }
        for (&id, entry) in self.mounted.iter() {
            entry.page.send(page::Command::Active(self.active && self.mounted_focus == Some(id)));
        }
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.send(page::Command::Active(self.active && self.mounted_focus.is_none() && self.tabs.active.omnibox.focused));
        }
        if let Some(page) = self.tabs.active.contents.primary_page() {
            page.send(page::Command::Active(
                self.active && self.mounted_focus.is_none() && !self.tabs.active.omnibox.focused,
            ));
        }
    }
    fn address(&mut self) {
        if self.toolbar.is_some() {
            self.patch_toolbar(vec![BrowserView::address(&self.tabs.active)]);
        }
    }
    fn refresh(&mut self) {
        if let Some(surface) = &mut self.toolbar {
            let patches = surface.view.update(&self.tabs);
            self.patch_toolbar(patches);
        }
    }
    fn patch_toolbar(&mut self, patches: Vec<Patch>) {
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.patches(patches);
        }
    }
    /// Commit the browser-owned state for one user action as one toolbar
    /// mutation batch. The toolbar Page still runs its normal lifecycle, but
    /// the root scene no longer waits through several intermediate toolbar
    /// frames before it can expose an already-ready tab Surface.
    fn sync_toolbar(&mut self) {
        self.set_active_pages();
        if let Some(surface) = &mut self.toolbar {
            let patches = surface.view.sync(&self.tabs);
            self.patch_toolbar(patches);
        }
    }
    fn navigate(
        &mut self,
        request: loader::network::URLRequest,
        record: bool,
        focus_address: bool,
    ) -> io::Result<()> {
        self.navigate_tab(self.tabs.active.id, request, record, focus_address)
    }

    fn navigate_tab(
        &mut self,
        tab_id: u64,
        request: loader::network::URLRequest,
        record: bool,
        focus_address: bool,
    ) -> io::Result<()> {
        crate::normalize_address(&request.url)?;
        let Some(tab) = self.tabs.get_mut(tab_id) else { return Ok(()) };
        let intent = tabs::NavigationIntent { record, focus_address };
        let Some(request) = tab.prepare_navigation(request, intent) else { return Ok(()) };
        self.navigate_prepared(tab_id, request, intent)
    }
    fn continue_prepared_navigation(
        &mut self,
        document: Document,
        token: Option<u64>,
    ) -> io::Result<()> {
        let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
        let Some((request, intent)) = tab.contents.resume_navigation(document.1, token) else {
            return Ok(());
        };
        self.navigate_prepared(document.0, request, intent)
    }

    fn navigate_prepared(
        &mut self,
        tab_id: u64,
        mut request: loader::network::URLRequest,
        mut intent: tabs::NavigationIntent,
    ) -> io::Result<()> {
        let _trace = browser_tracing::span("browser", "Host.Navigate");
        let location = crate::normalize_address(&request.url)?;
        // Selection can change while the outgoing document saves its state.
        let active = self.tabs.active.id == tab_id;
        let Some(tab) = self.tabs.get_mut(tab_id) else { return Ok(()) };
        // A touch-first new tab should open without summoning the keyboard.
        let expandable = self.toolbar.as_ref().is_some_and(|bar| bar.view.expandable());
        intent.focus_address &= active && self.toolbar.is_some() && !expandable;
        let document = tab.begin_navigation(&mut request, &location, intent, expandable);

        // Publish the pending entry before starting a potentially slow producer.
        if active {
            self.dismiss_popup();
            self.dismiss_validation_message();
            self.sync_toolbar();
        } else {
            self.refresh();
        }
        self.scene();
        if active {
            (self.output.notify)(UserEvent::Location(location));
        }
        let Some(viewport) = self.tab_viewport() else {
            // The root is already visible and can lay out an empty slot.
            // Keep the pending navigation without inventing a first viewport.
            return self.tabs.get_mut(tab_id).unwrap().contents
                .defer_pending_request(document.1, request)
                .map_err(|_| io::Error::other("navigation no longer pending"));
        };
        self.start_pending_page(document, viewport, request)
    }

    fn start_pending_page(
        &mut self,
        document: Document,
        viewport: Viewport,
        request: loader::network::URLRequest,
    ) -> io::Result<()> {
        let (tab_id, generation) = document;
        let active = self.tabs.active.id == tab_id;
        let tab = self.tabs.get(tab_id).expect("pending tab");
        let page = match self.make_page(
            document,
            viewport,
            request,
            tab.contents.status.location.clone(),
            tab.contents.status.title.clone(),
            false,
            std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() == Ok("1"),
        ) {
            Ok(page) => page,
            Err(error) => {
                self.cancel_pending_navigation(tab_id);
                return Err(error);
            }
        };
        self.tabs.get_mut(tab_id).expect("tab is owned by this sequence")
            .attach_pending(generation, page, viewport, active)?;
        if active {
            self.set_active_pages();
        }
        self.scene();
        Ok(())
    }
    fn show(&mut self) {
        self.dismiss_popup();
        // BrowserView::OnActiveTabChanged (browser_view.cc:1975-2097)
        // restores focus together with the tab's saved edit state.
        self.tabs.active.omnibox.restore();
        // WasShown synchronizes even if a hidden widget dropped a pending
        // resize. The widget's visual-properties throttle deduplicates it.
        self.sync_tab_geometry();
        self.sync_toolbar();
        self.scene();
        (self.output.notify)(UserEvent::Location(self.tabs.active.contents.status.location.clone()));
    }
    fn hide(&mut self) {
        #[cfg(feature = "devtools-panel")]
        self.devtools.close();
        self.mounted_focus = None;
        self.dismiss_validation_message();
        if let Some(page) = self.tabs.active.contents.primary_page() {
            self.input_surfaces.SurfaceRemoved(page.document);
        }
        self.tabs.active.hide();
    }
    fn activate(&mut self, id: u64) {
        let _trace = browser_tracing::span("browser", "Host.ActivateTab");
        if id == self.tabs.active.id {
            return;
        }
        if self.tabs.get(id).is_some() {
            self.hide();
            self.tabs.activate(id);
            self.show();
        }
    }
    fn new_tab(&mut self, request: loader::network::URLRequest, focus: bool) -> io::Result<()> {
        let _trace = browser_tracing::span("browser", "Host.NewTab");
        crate::normalize_address(&request.url)?;
        self.hide();
        self.tabs.add();
        self.navigate(request, true, focus)
    }
    fn new_background_tab(&mut self, request: loader::network::URLRequest) -> io::Result<u64> {
        crate::normalize_address(&request.url)?;
        let id = self.tabs.add_background();
        self.navigate_tab(id, request, true, false)?;
        Ok(id)
    }

    fn navigate_from_page(
        &mut self,
        source: Document,
        request: browser::page::NavigationRequest,
    ) -> io::Result<()> {
        use browser::page::NavigationTarget;
        use interaction::embedder::navigation::NavigationPolicy;
        let host = request.host;
        if host.as_ref().is_some_and(|host| host.policy == NavigationPolicy::kNavigationPolicyDownload) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the browser host has no download service",
            ));
        }
        let destination = if let Some(id) = host.as_ref().and_then(|host| host.auxiliary_target) {
            let Some(tab_id) = self.tabs.take_target(source, id) else { return Ok(()) };
            tab_id
        } else if let Some(id) = self.tabs.target(source, &request.target) {
            // Selection may have changed since the source dispatched this navigation.
            let Some(tab) = self.tabs.get_mut(id) else { return Ok(()) };
            tab.contents.navigation_host = host;
            id
        } else {
            self.new_tab(request.request, false)?;
            if let NavigationTarget::Named(name) = request.target {
                self.tabs.active.contents.name = name;
            }
            self.tabs.active.contents.navigation_host = host;
            return Ok(());
        };
        self.navigate_tab(destination, request.request, !request.replace_history, false)
    }

    fn reserve_auxiliary_navigation_target(
        &mut self,
        source: Document,
        lookup: browser::page::AuxiliaryNavigationTargetRequest,
    ) -> io::Result<bool> {
        use browser::page::NavigationTarget;
        use interaction::embedder::navigation::NavigationPolicy::*;
        let Some(metadata) = lookup.request.host else {
            return Ok(false);
        };
        let background = match metadata.policy {
            kNavigationPolicyCurrentTab | kNavigationPolicyNewForegroundTab => false,
            kNavigationPolicyNewBackgroundTab => true,
            // This embedding has no corresponding native target service.
            // Return rejection to the source continuation instead of silently
            // changing a window, download or PiP request into a tab.
            _ => return Ok(false),
        };
        let existing = if metadata.policy == kNavigationPolicyCurrentTab && !metadata.noopener {
            self.tabs.target(source, &lookup.request.target)
        } else {
            None
        };
        let tab_id = if let Some(id) = existing {
            id
        } else {
            // An auxiliary context has an actual initial empty document.
            // Its eventual destination is loaded only after the originating
            // Page resumes its source navigation continuation.
            let blank = loader::network::URLRequest {
                url: "about:blank".into(),
                ..Default::default()
            };
            let id = if background {
                self.new_background_tab(blank)?
            } else {
                self.new_tab(blank, false)?;
                self.tabs.active.id
            };
            if !metadata.noopener {
                if let NavigationTarget::Named(name) = lookup.request.target {
                    let tab = self.tabs.get_mut(id).expect("new browsing context");
                    tab.contents.name = name;
                }
            }
            id
        };
        self.tabs.reserve_target(lookup.request_id, source, tab_id, metadata);
        Ok(true)
    }
    fn close(&mut self, id: u64) -> io::Result<()> {
        if self.tabs.is_only(id) && self.toolbar.as_ref().is_some_and(|root| root.view.layout.replace_last_tab) {
            // Drop the old WebContents and its history just like any other
            // closed tab. Never stop a single-window host on its last close.
            self.new_tab(loader::network::URLRequest {
                url: "about:home".into(),
                ..Default::default()
            }, false)?;
        }
        if let Some(document) = self.tabs.get(id)
            .and_then(|tab| tab.contents.primary_page())
            .map(|page| page.document)
        {
            self.input_surfaces.SurfaceRemoved(document);
        }
        let closing_window = self.tabs.is_only(id);
        let selection_changed = self.tabs.close(id);
        if closing_window {
            (self.output.notify)(UserEvent::CloseWindow);
        } else if selection_changed {
            self.show();
        } else {
            self.refresh();
            self.scene();
        }
        Ok(())
    }
    fn history(&mut self, delta: isize) -> io::Result<()> {
        self.history_for(self.tabs.active.id, delta)
    }
    fn history_for(&mut self, tab_id: u64, delta: isize) -> io::Result<()> {
        let Some(action) = self.tabs.get(tab_id)
            .and_then(|tab| tab.contents.controller.go_to_offset(delta))
        else { return Ok(()) };
        self.apply_history_navigation(tab_id, action)
    }

    fn reload(&mut self) -> io::Result<()> {
        let tab = &self.tabs.active;
        let action = tab.contents.controller.reload(&tab.contents.status.location);
        self.apply_history_navigation(tab.id, action)
    }

    fn apply_history_navigation(&mut self, tab_id: u64, action: HistoryNavigation) -> io::Result<()> {
        match action {
            HistoryNavigation::CancelPending => {
                self.cancel_pending_navigation(tab_id);
            }
            HistoryNavigation::Traverse(entry) => {
                self.cancel_pending_navigation(tab_id);
                if let Some(page) = self.tabs.get(tab_id).and_then(|tab| tab.contents.primary_page()) {
                    page.send(page::Command::TraverseHistory(entry));
                }
            }
            HistoryNavigation::Load { request, cancel_pending } => {
                if cancel_pending {
                    self.cancel_pending_navigation(tab_id);
                }
                self.navigate_tab(tab_id, *request, false, false)?;
            }
        }
        Ok(())
    }
    fn commit_history(
        &mut self,
        document: Document,
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    ) {
        let Some(tab) = self.tabs.get_mut(document.0) else { return };
        let commit = tab.contents.commit_history(item, load_type);
        let token = tab.contents.retarget_preparation(document.1);
        self.publish_history(document.0, commit);
        // The replacement Page must save the new entry, even if the old
        // producer was already preparing a subsequent navigation.
        if let Some(token) = token {
            if let Some(page) = self.tabs.primary_page(document) {
                page.send(page::Command::PrepareNavigation { token });
            }
        }
    }

    fn publish_history(&mut self, tab_id: u64, commit: web_contents::HistoryCommit) {
        if let Some(page) = self.tabs.get(tab_id).and_then(|tab| tab.contents.primary_page()) {
            page.send(page::Command::SessionHistoryState(commit.entry));
        }
        self.publish_tab_status(tab_id, commit.location_changed);
    }

    fn publish_tab_status(&mut self, tab_id: u64, location_changed: bool) {
        if location_changed {
            let Some(tab) = self.tabs.get_mut(tab_id) else { return };
            // A hidden tab still updates its own omnibox selection.
            let update_address = tab.omnibox.location_changed();
            if self.tabs.active.id == tab_id {
                if update_address {
                    self.address();
                }
                (self.output.notify)(UserEvent::Location(self.tabs.active.contents.status.location.clone()));
            }
        }
        self.refresh();
        self.scene();
    }

    fn cancel_pending_navigation(&mut self, tab_id: u64) -> bool {
        let cancelled_preparation = self.tabs.get_mut(tab_id)
            .is_some_and(|tab| tab.contents.cancel_preparation());
        self.discard_pending_navigation(tab_id) || cancelled_preparation
    }
    fn discard_pending_navigation(&mut self, tab_id: u64) -> bool {
        if !self.tabs.get_mut(tab_id).is_some_and(tabs::Tab::discard_pending) {
            return false;
        }
        if self.tabs.active.id == tab_id {
            self.sync_toolbar();
            (self.output.notify)(UserEvent::Location(self.tabs.active.contents.status.location.clone()));
        } else {
            self.refresh();
        }
        self.scene();
        true
    }
    fn focus_address(&mut self) {
        if self.toolbar.is_none() {
            return;
        }
        self.dismiss_validation_message();
        self.input_surfaces.ReleaseMouseCapture();
        self.dismiss_popup();
        self.mounted_focus = None;
        self.tabs.active.omnibox.focus_all();
        self.active_pages();
        self.patch_toolbar(vec![Patch::FocusAddress]);
        self.scene();
    }
    fn focus_contents(&mut self) {
        if !self.tabs.active.omnibox.focused {
            return;
        }
        if self.toolbar.as_ref().is_some_and(|bar| bar.view.expandable()) {
            // Discard the mobile draft when the reader returns to the site.
            self.cancel_edit();
        } else {
            self.tabs.active.omnibox.focused = false;
            self.active_pages();
            self.patch_toolbar(vec![Patch::BlurAddress]);
            self.scene();
        }
    }
    fn cancel_edit(&mut self) {
        self.tabs.active.omnibox.reset(false);
        self.sync_toolbar();
        self.scene();
    }
    fn dismiss_validation_message(&mut self) {
        if self.validation_overlay.take().is_some() {
            self.scene();
        }
    }
    fn validation_message(
        &mut self,
        document: Document,
        update: browser::page::ValidationMessageUpdate,
    ) -> io::Result<()> {
        use browser::page::ValidationMessageUpdate;
        match update {
            ValidationMessageUpdate::Hide { control, immediate } => {
                if let Some(overlay) = self.validation_overlay.as_mut()
                    .filter(|overlay| overlay.matches(document, control))
                {
                    if immediate {
                        self.dismiss_validation_message();
                    } else {
                        overlay.start_hiding(self.viewport.overlay());
                    }
                }
            }
            ValidationMessageUpdate::Show {
                control,
                anchor,
                message,
            } => {
                if !self
                    .tabs
                    .active.contents.primary_page()
                    .is_some_and(|page| page.document == document)
                    || self.tabs.active.omnibox.focused
                    || !self.active
                {
                    return Ok(());
                }
                if self
                    .validation_overlay
                    .as_ref()
                    .is_some_and(|overlay| overlay.hiding_deadline.is_some())
                {
                    self.validation_overlay.take();
                }
                if let Some(overlay) = self.validation_overlay.as_mut()
                    .filter(|overlay| overlay.matches(document, control))
                {
                    overlay.update(anchor, message, self.viewport.overlay());
                } else {
                    self.validation_generation += 1;
                    let page = self.make_overlay(
                        (u64::MAX - 1, self.validation_generation),
                        "browser://validation-message",
                        "Validation message",
                        chrome::validation_bubble_document(&message),
                    )?;
                    self.validation_overlay = Some(ValidationOverlay::new(
                        document, page, control, anchor, message,
                    ));
                }
                self.scene();
            }
        }
        Ok(())
    }
    fn expire_validation_message(&mut self, now: Instant) {
        if self.validation_overlay.as_ref().is_some_and(|overlay| {
            overlay
                .hiding_deadline
                .is_some_and(|deadline| deadline <= now)
        }) {
            self.dismiss_validation_message();
        }
    }
    fn popup(&mut self, kind: MenuKind) -> io::Result<()> {
        self.dismiss_validation_message();
        if self.viewport.toolbar_at_bottom {
            if let Some(root) = &mut self.toolbar {
                root.menu = (root.menu != Some(kind)).then_some(kind);
            }
            self.scene();
            return Ok(());
        }
        if self.popup.take().is_some() {
            self.scene();
            return Ok(());
        }
        let Some(toolbar) = &self.toolbar else { return Ok(()) };
        let menu = toolbar.view.menu(
            kind, &self.tabs, self.viewport.logical_width(),
        );
        self.popup_generation += 1;
        let page = self.make_overlay(
            (u64::MAX, self.popup_generation),
            "browser://popup",
            match kind {
                MenuKind::Browser => "Browser menu",
                MenuKind::Tabs => "Tab menu",
                MenuKind::Site => "Site information",
            },
            chrome::popup_document(&menu.rows, menu.width, menu.x, menu.row_height),
        )?;
        self.popup = Some(Popup::new(page, kind, menu));
        self.scene();
        Ok(())
    }
    fn stop_loading(&mut self) -> io::Result<()> {
        if !self.cancel_pending_navigation(self.tabs.active.id) {
            if let Some(page) = self.tabs.active.contents.primary_page() {
                page.send(page::Command::StopLoading);
            }
        }
        Ok(())
    }

    fn action(&mut self, id: &str) -> io::Result<()> {
        match id {
            "cancel" => {
                self.cancel_edit();
                Ok(())
            }
            "clear" => {
                self.tabs.active.omnibox.clear();
                self.sync_toolbar();
                self.scene();
                Ok(())
            }
            "forward" => self.history(1),
            "reload" if self.tabs.active.contents.status.loading => self.stop_loading(),
            "reload" => self.reload(),
            "home" => self.navigate(
                loader::network::URLRequest {
                    url: "about:home".into(),
                    ..Default::default()
                },
                true,
                false,
            ),
            "newtab" => self.new_tab(
                loader::network::URLRequest {
                    url: "about:home".into(),
                    ..Default::default()
                },
                true,
            ),
            "close" => {
                self.close(self.tabs.active.id)?;
                Ok(())
            }
            #[cfg(feature = "devtools-panel")]
            "devtools" => self.command(Command::ToggleDevTools),
            "menu" => self.popup(MenuKind::Browser),
            "tabsearch" => self.popup(MenuKind::Tabs),
            "site" => self.popup(MenuKind::Site),
            id if id.starts_with("close-") => {
                if let Ok(id) = id[6..].parse() {
                    self.close(id)?;
                }
                Ok(())
            }
            id if id.starts_with("activate-") || id.starts_with("tab-") => {
                if let Some(id) = id.split_once('-').and_then(|(_, id)| id.parse().ok()) {
                    self.activate(id);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn sync_tab_geometry(&mut self) {
        if let Some(viewport) = self.tab_viewport() {
            self.resize_tab(ResizeRequest::new(self.viewport, Instant::now()), viewport);
        }
    }

    fn resize_tab(&mut self, resize: ResizeRequest, viewport: Viewport) {
        let insets = self.geometry().tab_insets(viewport, self.content_origin());
        self.tabs.active.resize(resize.for_page(viewport, insets));
    }

    fn apply_content_layout(&mut self, geometry: chrome::web_contents::Geometry, resize: Option<ResizeRequest>) {
        let Some(root) = &mut self.toolbar else { return };
        let previous = root.content_geometry.replace(geometry);
        if previous.map(|g| g.origin) != Some(geometry.origin) {
            self.publish_widget_screen_geometry();
        }
        let viewport = geometry.viewport;
        if previous == Some(geometry) {
            return;
        }
        let resize = resize.unwrap_or_else(|| ResizeRequest::new(self.viewport, Instant::now()));
        self.resize_tab(resize, viewport);
        if previous.is_some() {
            return;
        }

        // A navigation can arrive before initial layout or during a root resize.
        // Closing a tab or cancelling the navigation drops its saved request.
        for (document, request) in self.tabs.take_pending_requests() {
            if let Err(error) = self.start_pending_page(document, viewport, request) {
                self.output.message(error);
            }
        }
    }

    fn resize_surfaces(&mut self, resize: ResizeRequest) {
        let (_scope, mut trace) = engine::trace_resize(&resize);
        let viewport = resize.viewport;
        if !root_resize_changes_visual_properties(self.viewport, viewport) {
            trace.set("accepted", 0.0);
            trace.set(
                "duplicate",
                (viewport.valid() && viewport == self.viewport) as u8 as f64,
            );
            return;
        }
        let previous_toolbar = self.viewport.widget();
        self.viewport = viewport;
        self.close_select_popup(Some(interaction::embedder::popup::PopupMenuClose::Cancel));
        if let (Some(toolbar), Some(popup)) = (&self.toolbar, &mut self.popup) {
            popup.reposition(&toolbar.view, viewport);
        }
        if let Some(popup) = &self.popup {
            popup.page.resize(self.geometry().resize_overlay(resize));
        }
        if let Some(toolbar) = &mut self.toolbar {
            if viewport.widget() != previous_toolbar {
                toolbar.content_geometry = None;
                toolbar.resize(resize, &self.display);
            }
        } else {
            // Content-only windows have no parent layout.
            self.resize_tab(resize, self.viewport.overlay());
        }
        if let Some(overlay) = &self.validation_overlay {
            overlay.page.resize(self.geometry().resize_overlay(resize));
        }
        // Publish the new root immediately. Its next layout sizes the tab.
        self.scene();
        trace.set("accepted", 1.0);
    }

    fn set_visible(&mut self, visible: bool) {
        // WebContentsImpl::UpdateVisibilityAndNotifyPageAndView
        // (web_contents_impl.cc:5187). Retain each WebContents and
        // both committed and provisional widgets across suspension.
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            // WasHidden drops any unacknowledged widget resize.
            self.sync_tab_geometry();
        } else {
            self.source.set_paused(true);
        }
        let _ = self.frames.send(window_runtime::Command::Display(
            display::Message::Visibility(visible),
        ));
        self.scene();
        if visible {
            self.source.set_paused(false);
        }
    }

    fn set_active(&mut self, active: bool) -> io::Result<()> {
        if active {
            self.refresh_interaction_text_settings()?;
        } else if let Some(end) = self.wheel_input.focus_lost() {
            self.input(end, Instant::now(), 1)?;
        }
        self.active = active;
        if !active {
            self.reset_divider();
            self.input_surfaces.ReleaseMouseCapture();
            if self.in_toolbar {
                // Button::OnMouseCaptureLost (button.cc:527-537).
                self.leave_hovered_page(0, Instant::now());
            }
            self.dismiss_popup();
            self.dismiss_validation_message();
            self.scene();
        }
        self.active_pages();
        self.scene();
        Ok(())
    }

    fn insets_changed(&mut self) {
        self.sync_tab_geometry();
        if self.viewport.toolbar_at_bottom {
            self.scene();
        }
    }

    fn display_changed(&mut self, next: DisplayProperties) {
        let previous = self.display.screen;
        let insets_changed = self.display.safe_area != next.safe_area;
        self.display = next;
        if previous.display_id != next.screen.display_id
            || previous.refresh_rate_millihertz != next.screen.refresh_rate_millihertz
        {
            self.source.update_display(next.screen);
        }
        // Screen characteristics are global. Local viewport geometry
        // follows the active slot, including the provisional Page.
        let resize = ResizeRequest::new(self.viewport, Instant::now());
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.send(page::Command::ScreenInfo(next.screen));
            if insets_changed {
                toolbar.resize(resize, &next);
            }
        }
        for tab in self.tabs.ordered() {
            for page in tab.pages() {
                page.send(page::Command::ScreenInfo(next.screen));
            }
        }
        for page in self.overlay_pages() {
            page.send(page::Command::ScreenInfo(next.screen));
            if insets_changed {
                page.resize(self.geometry().resize_overlay(resize));
            }
        }
        if insets_changed {
            self.insets_changed();
        }
    }

    fn active_page_command(&self, command: page::Command) {
        match self.tabs.active.contents.primary_page() {
            Some(page) => page.send(command),
            None => command.reject("No active Page".into()),
        }
    }

    fn copy_output(
        &self,
        expected_viewport: Viewport,
        target: engine::CopyOutputTarget,
        reply: mpsc::Sender<Result<engine::CopyOutputResult, String>>,
    ) -> io::Result<()> {
        let pages: Vec<&Handle> = match target {
            engine::CopyOutputTarget::Page => self
                .tabs
                .active
                .contents
                .primary_page()
                .into_iter()
                .collect(),
            engine::CopyOutputTarget::Toolbar => {
                let Some(root) = &self.toolbar else {
                    let _ = reply.send(Err("no toolbar in this window".into()));
                    return Ok(());
                };
                vec![&root.page]
            }
            engine::CopyOutputTarget::Root => self
                .toolbar
                .iter()
                .map(|root| &root.page)
                .chain(self.child_views().into_iter().flatten())
                .chain(
                    self.mounted
                        .values()
                        .filter(|m| m.layout.is_some())
                        .map(|m| &m.page),
                )
                .collect(),
        };
        // Register the display-side minimum before asking any Page to
        // advance. The window-runtime channel therefore observes this
        // barrier before the resulting CompositorFrames, even though
        // each Page producer remains independently sequenced.
        self.frames
            .send(window_runtime::Command::Display(
                display::Message::CopyOutput {
                    expected_viewport,
                    target,
                    fresh_documents: pages.iter().map(|p| p.document).collect(),
                    reply,
                },
            ))
            .map_err(|_| io::Error::other("Display stopped"))?;
        for page in pages {
            page.copy_output_fence();
        }
        Ok(())
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::BrowserMessage(message) => {
                if let Some(root) = &self.toolbar {
                    root.page.send(page::Command::BrowserHost(
                        chrome::browser_host::Input::Message(message),
                    ));
                }
            }
            #[cfg(feature = "devtools-panel")]
            Command::DevToolsClient(html) => self.devtools.set_client(html),
            #[cfg(feature = "devtools-panel")]
            Command::ToggleDevTools => {
                if self.panel_open() || self.popup.is_some() || self.select_popup.is_some() {
                    self.dismiss_popup();
                }
                if let Some(root) = &self.toolbar {
                    if let Err(error) = self.devtools.toggle(&self.cdp, &root.page) {
                        self.output.message(error);
                    }
                }
                self.scene();
            }
            Command::Page(request) => {
                #[cfg(feature = "devtools-panel")]
                if let crate::mount::Request::Close(id) = &request {
                    self.devtools.closed(*id);
                }
                if let Err(error) = self.page_request(request) {
                    self.output.message(error);
                }
            }
            #[cfg(feature = "cdp")]
            Command::ForTab(id, command) => {
                if id == self.tabs.active.id {
                    self.command(*command)?;
                }
            }
            Command::Navigate(url) => self.navigate(
                loader::network::URLRequest {
                    url,
                    ..Default::default()
                },
                true,
                false,
            )?,
            Command::Reload => self.reload()?,
            Command::SystemBack => {
                if self.panel_open() || self.popup.is_some() || self.select_popup.is_some() {
                    self.dismiss_popup();
                    self.scene();
                } else if self.tabs.active.omnibox.focused {
                    self.cancel_edit();
                } else if let Some(action) = self.tabs.active.contents.controller.go_to_offset(-1) {
                    self.apply_history_navigation(self.tabs.active.id, action)?;
                } else {
                    self.close(self.tabs.active.id)?;
                }
            }
            Command::Back => self.history(-1)?,
            Command::Forward => self.history(1)?,
            Command::NewTab => self.new_tab(
                loader::network::URLRequest {
                    url: "about:home".into(),
                    ..Default::default()
                },
                true,
            )?,
            Command::CloseActiveTab => self.close(self.tabs.active.id)?,
            Command::CycleTab(delta) => self.activate(self.tabs.cycle_target(delta)),
            Command::FocusAddress => self.focus_address(),
            Command::SetVisible(visible) => self.set_visible(visible),
            Command::SetActive(active) => self.set_active(active)?,
            Command::Resize(resize) => self.resize_surfaces(resize),
            Command::WidgetScreenOrigin {
                x_dip,
                y_dip,
                scale,
            } => {
                if !scale.is_finite() || scale <= 0.0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid native window scale",
                    ));
                }
                self.widget_screen_origin = Some((x_dip, y_dip, scale));
                self.publish_widget_screen_geometry();
            }
            Command::ViewportInsetBottom(px) => {
                self.viewport_inset_bottom = px;
                self.insets_changed();
            }
            Command::DisplayChanged(next) => self.display_changed(next),
            Command::Redraw => {
                // Exposure reuses the existing child surfaces.
                let _ = self
                    .frames
                    .send(window_runtime::Command::Display(display::Message::Redraw));
            }
            #[cfg(feature = "cdp")]
            Command::Pick(picker) => {
                if let Some(old) = self.picker.upgrade() {
                    old.input(crate::inspection::dom::Pick::Cancel);
                }
                self.picker = picker;
            }
            #[cfg(feature = "cdp")]
            Command::Highlight(highlight) => {
                if let Some(root) = &self.toolbar {
                    root.highlight(highlight);
                }
            }
            #[cfg(feature = "cdp")]
            Command::Inspect { command, reply } => {
                self.active_page_command(page::Command::Inspect { command, reply });
            }
            Command::EvaluateInAllFrames { source, reply } => {
                self.active_page_command(page::Command::EvaluateInAllFrames { source, reply });
            }
            #[cfg(feature = "cdp")]
            Command::SetFileInputFiles { request, reply } => {
                self.active_page_command(page::Command::SetFileInputFiles { request, reply });
            }
            Command::CopyOutput {
                expected_viewport,
                target,
                reply,
            } => {
                self.copy_output(expected_viewport, target, reply)?;
            }
            Command::TargetDrag(target) => self.target_drag(target),
            Command::Input(input) => self.input(input, Instant::now(), 1)?,
            Command::TouchArbitrationChanged(change) => {
                if let Some(route) = self.input_surfaces.TouchArbitrationChanged(change) {
                    if let Some(page) = self.input_surface(route.document) {
                        page.touch_arbitration_changed(change);
                    }
                }
            }
            Command::Wheel(sample) => {
                let _scope = engine::trace_wheel(&sample);
                let queued_at = sample.observed_at;
                for input in self.wheel_input.accept_wheel_sample(sample, Instant::now()) {
                    self.input(input, queued_at, 1)?;
                }
            }
            Command::QueuedInput {
                input,
                queued_at,
                samples,
            } => self.input(input, queued_at, samples)?,
            Command::BeginFrame(frame) => self.source.dispatch_queued(frame),
            Command::Wake(_) | Command::Stop => {}
        }
        Ok(())
    }

    fn panel_open(&self) -> bool {
        self.toolbar.as_ref().is_some_and(|root| root.menu.is_some())
    }

    fn dismiss_popup(&mut self) {
        if let Some(root) = &mut self.toolbar {
            root.menu = None;
        }
        if let Some(popup) = self.popup.take() {
            self.input_surfaces.SurfaceRemoved(popup.page.document);
        }
        // The browser closing every popup widget cancels a select popup too
        // (WebViewImpl::CancelPagePopup → InternalPopupMenu::CancelPopup).
        self.close_select_popup(Some(interaction::embedder::popup::PopupMenuClose::Cancel));
    }
    /// WebViewImpl::OpenPagePopup for the InternalPopupMenu of `owner`'s
    /// select: the popup Page is built from the request's values
    /// (InternalPopupMenu::WriteDocument) and placed at its anchor.
    fn open_select_popup(
        &mut self,
        owner: Document,
        request: &interaction::embedder::popup::PopupMenuRequest,
    ) -> io::Result<()> {
        use interaction::embedder::popup::PopupMenuClose;
        let active = self
            .tabs
            .active.contents.primary_page()
            .is_some_and(|page| page.document == owner);
        if !active || self.tabs.active.omnibox.focused || !self.active {
            // Only the shown, focused content Page owns a popup widget.
            self.send_popup_close(owner, request.document, request.select, PopupMenuClose::Cancel);
            return Ok(());
        }
        self.dismiss_validation_message();
        if let Some(popup) = self.popup.take() {
            self.input_surfaces.SurfaceRemoved(popup.page.document);
        }
        self.close_select_popup(Some(PopupMenuClose::Cancel));
        let layout = chrome::select_popup_layout(
            request,
            self.viewport.logical_width(),
            self.viewport.content_height(),
        );
        self.select_popup_generation += 1;
        let page = match self.make_overlay(
            (u64::MAX - 2, self.select_popup_generation),
            "browser://select-popup",
            "Select menu",
            chrome::select_popup_document(request, &layout),
        ) {
            Ok(page) => page,
            Err(error) => {
                self.send_popup_close(owner, request.document, request.select, PopupMenuClose::Cancel);
                return Err(error);
            }
        };
        self.select_popup = Some(SelectPopup::new(owner, page, request, layout));
        self.scene();
        Ok(())
    }
    /// The popup widget goes away. `notify` is how its PagePopupClient hears
    /// it (InternalPopupMenu::SetValueAndClosePopup / CancelPopup); None when
    /// the owner Page closed it itself (WebViewImpl::ClosePagePopup).
    fn close_select_popup(&mut self, notify: Option<interaction::embedder::popup::PopupMenuClose>) {
        let Some(popup) = self.select_popup.take() else {
            return;
        };
        self.input_surfaces.SurfaceRemoved(popup.page.document);
        if let Some(close) = notify {
            self.send_popup_close(popup.owner, popup.document, popup.select, close);
        }
        self.scene();
    }
    fn send_popup_close(
        &self,
        owner: Document,
        document: u128,
        select: u64,
        close: interaction::embedder::popup::PopupMenuClose,
    ) {
        if let Some(page) = self.tabs.primary_page(owner) {
            page.send(page::Command::PopupMenuDidClose {
                document,
                select,
                close,
            });
        }
    }
    fn content_origin(&self) -> Offset {
        self.toolbar
            .as_ref()
            .and_then(|root| root.content_geometry)
            .map_or_else(|| self.viewport.overlay_origin(), |geometry| geometry.origin)
    }

    fn surface_route(&self, document: Document) -> Option<SurfaceRoute> {
        if let Some(id) = crate::PageId::from_document(document) {
            let layout = self.mounted.get(&id)?.layout?;
            return Some(SurfaceRoute { document, origin: layout.geometry.origin });
        }
        self.input_surface(document).map(|_| SurfaceRoute {
            document,
            origin: if document == TOOLBAR {
                Offset::default()
            } else if self
                .tabs
                .active
                .contents
                .primary_page()
                .is_some_and(|p| p.document == document)
            {
                self.content_origin()
            } else {
                self.viewport.overlay_origin()
            },
        })
    }

    // InputRouterImpl stays inactive for the replacement while the visible
    // pixels still belong to the old widget. Browser controls remain live.
    fn interactive_content(&self) -> Option<&Handle> {
        let page = self.tabs.active.contents.primary_page()?;
        (!self.toolbar.as_ref().is_some_and(|root| root.holding(page.document))).then_some(page)
    }

    fn popup_route(&self, point: Offset) -> Option<SurfaceRoute> {
        let content_origin = self.viewport.overlay_origin();
        if let Some(popup) = &self.select_popup {
            if popup.contains(point, self.viewport) {
                return Some(SurfaceRoute {
                    document: popup.page.document,
                    origin: content_origin,
                });
            }
        }
        if let Some(popup) = &self.popup {
            if popup.contains(point, self.viewport) {
                return Some(SurfaceRoute {
                    document: popup.page.document,
                    origin: content_origin,
                });
            }
        }
        None
    }

    // Resolve the first contact in this host turn. Waiting for the browser
    // Document here would let BeginFrame overtake the original touch packet.
    fn input_surface_at(&self, point: Offset) -> Option<SurfaceRoute> {
        if let Some(route) = self.popup_route(point) {
            return Some(route);
        }
        if let Some(route) = self.mounted_at(point) {
            return Some(route);
        }
        if let Some(root) = &self.toolbar {
            let Some(route) = self.input_regions.content_at(point) else {
                return self.surface_route(TOOLBAR);
            };
            let page = self.interactive_content()?;
            // A resize can change the LocalSurfaceId and invalidate the
            // pending layout size without replacing the input producer.
            // Never retarget the old hit region to a different document.
            if route.document != page.document
                || root.shown_document() != Some(route.document)
            {
                return None;
            }
            return Some(route);
        }
        self.interactive_content().map(|page| SurfaceRoute {
            document: page.document,
            origin: self.content_origin(),
        })
    }

    fn input_surface(&self, document: Document) -> Option<&Handle> {
        if let Some(id) = crate::PageId::from_document(document) {
            return self.mounted.get(&id).filter(|entry| entry.layout.is_some()).map(|entry| &entry.page);
        }
        if document == TOOLBAR {
            return self.toolbar.as_ref().map(|toolbar| &toolbar.page);
        }
        if let Some(popup) = &self.popup {
            if document == popup.page.document {
                return Some(&popup.page);
            }
        }
        if let Some(popup) = &self.select_popup {
            if document == popup.page.document {
                return Some(&popup.page);
            }
        }
        self.tabs
            .active.contents.primary_page()
            .filter(|page| page.document == document)
    }

    fn route_typed_surface_input(
        &mut self,
        mut input: InputEvent,
        queued_at: Instant,
        samples: usize,
        hit: Option<SurfaceRoute>,
    ) {
        let Some((route, initial)) = self.input_surfaces.Route(&mut input, hit) else {
            return;
        };
        if self.input_surface(route.document).is_none() {
            self.input_surfaces.SurfaceRemoved(route.document);
            return;
        }
        let pressed = matches!(&input, InputEvent::Pointer(event) if event.r#type == PointerEventType::kDown)
            || matches!(&input, InputEvent::Touch(event) if event.r#type == TouchEventType::kStart);
        // A select popup widget closes when input lands outside it: a press
        // or wheel elsewhere in the browser cancels it. A press on its owner
        // Page reaches that Page, whose widget cancels it
        // (WebFrameWidgetImpl::HandleMouseDown).
        let wheel = matches!(&input, InputEvent::Wheel(_));
        let cancel_select_popup = self.select_popup.as_ref().is_some_and(|select_popup| {
            route.document != select_popup.page.document
                && (wheel || (pressed && route.document != select_popup.owner))
        });
        if cancel_select_popup {
            self.close_select_popup(Some(interaction::embedder::popup::PopupMenuClose::Cancel));
        }
        let popup = self.popup.as_ref().map(|popup| popup.page.document);
        if pressed && popup != Some(route.document) {
            if popup.is_some() {
                self.dismiss_popup();
            }
            if route.document != TOOLBAR {
                self.focus_contents();
            }
            if popup.is_some() {
                self.scene();
            }
        }
        if let Some(page) = self.input_surface(route.document) {
            page.input(input, queued_at, samples);
            if let Some(change) = initial {
                // The recognizer now exists. This precedes the first move
                // on the same ordered compositor input channel.
                page.touch_arbitration_changed(change);
            }
        }
    }

    fn target_drag(&mut self, target: platform::host::drag::Target) {
        let hit = self.input_surface_at(Offset {
            x: target.position.0.into(),
            y: target.position.1.into(),
        });
        let previous = self.target_drag.take();
        self.target_drag =
            NativeDropRoute::dispatch(previous, target, hit, |document, target, action| {
                if let Some(page) = self.input_surface(document) {
                    page.send(page::Command::SystemDragTarget { target, action });
                } else {
                    target
                        .operation
                        .store(0, std::sync::atomic::Ordering::Release);
                }
            });
    }

    fn selection_target(&self) -> Option<SurfaceRoute> {
        if !self.active
            || !self.visible
            || self.popup.is_some()
            || self.select_popup.is_some()
            || self.panel_open()
        {
            return None;
        }
        let document = if self.tabs.active.omnibox.focused && self.toolbar.is_some() {
            TOOLBAR
        } else {
            self.interactive_content()?.document
        };
        self.surface_route(document)
    }

    // RenderWidgetHostViewAndroid::OnTouchEvent / ShouldRouteEvents
    // (render_widget_host_view_android.cc:1558-1588,1728-1733). A handle
    // sequence never enters the Page's touch / gesture recognizer.
    fn handle_selection_touch(&mut self, event: &TouchEvent, first: Option<Offset>) -> bool {
        if self.handle_capture.is_none() && first.is_none() {
            return false;
        }
        let target = self.selection_target().and_then(|route| {
            self.input_surface(route.document).map(|page| (route, page))
        });
        let scale = self.viewport.scale;
        if let Some(capture) = &self.handle_capture {
            if let Some((route, page)) = target.filter(|(route, _)| {
                matches!(capture, HandleCapture::Dragging(doc) if *doc == route.document)
            }) {
                if let Some(edit) = page.selection.update_drag(event, route.origin, scale) {
                    page.send(page::Command::SelectionHandle(edit));
                }
            }
            let ended = event.r#type == TouchEventType::kEnd
                && event.points.iter().all(|p| {
                    matches!(p.state, TouchPointState::kReleased | TouchPointState::kCancelled)
                });
            if ended || event.r#type == TouchEventType::kCancel {
                self.handle_capture = None;
            }
            return true;
        }
        let (Some((route, page)), Some(first)) = (target, first) else {
            return false;
        };
        if route.document != TOOLBAR
            && (first.y < self.viewport.content_top_dip()
                || first.y >= self.viewport.content_top_dip() + self.viewport.content_height())
        {
            return false;
        }
        let Some(start) = page.selection.begin(event, route.origin, scale) else {
            return false;
        };
        if let touch_selection::DragStart::Range(edit) = start {
            page.send(page::Command::SelectionHandle(edit));
        }
        self.handle_capture = Some(HandleCapture::Dragging(route.document));
        true
    }

    fn input(&mut self, input: InputEvent, queued_at: Instant, samples: usize) -> io::Result<()> {
        if self.divider_input(&input) {
            return Ok(());
        }
        let point = self.input_surfaces.HitTestPoint(&input);
        if let InputEvent::Touch(touch) = &input {
            if self.handle_selection_touch(touch, point) {
                return Ok(());
            }
        }
        let hit = point.and_then(|point| self.input_surface_at(point));
        match input {
            InputEvent::Mouse(event) => self.mouse_input(event, hit, queued_at, samples),
            InputEvent::Key(_) | InputEvent::TextInput(_) | InputEvent::Composition(_) => {
                self.keyboard_input(input, queued_at, samples)?;
            }
            InputEvent::Focus(_) => {
                if let Some(page) = self.focused_page() {
                    page.input(input, queued_at, samples);
                }
            }
            InputEvent::Pointer(_)
            | InputEvent::Touch(_)
            | InputEvent::Gesture(_)
            | InputEvent::Wheel(_) => {
                self.route_typed_surface_input(input, queued_at, samples, hit);
            }
        }
        Ok(())
    }

    fn focused_page(&self) -> Option<&Handle> {
        if self.tabs.active.omnibox.focused {
            self.toolbar.as_ref().map(|root| &root.page)
        } else {
            self.interactive_content()
        }
    }

    fn keyboard_input(
        &mut self,
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    ) -> io::Result<()> {
        let down = match &input {
            InputEvent::Key(key) => {
                #[cfg(feature = "cdp")]
                if key.key == "Escape" {
                    if let Some(picker) = self.picker.upgrade() {
                        picker.input(crate::inspection::dom::Pick::Cancel);
                        return Ok(());
                    }
                }
                (key.r#type == KeyEventType::kDown).then_some(key)
            }
            _ => None,
        };
        #[cfg(feature = "devtools-panel")]
        if let Some(key) = down.filter(|key| key.key == "F12") {
            if !key.repeat {
                self.command(Command::ToggleDevTools)?;
            }
            return Ok(());
        }
        if let Some(entry) = self.mounted_focus.and_then(|id| self.mounted.get(&id)) {
            entry.page.input(input, queued_at, samples);
            return Ok(());
        }
        if self.panel_open() {
            if down.is_some_and(|key| key.key == "Escape") {
                self.dismiss_popup();
                self.scene();
            } else if let Some(root) = &self.toolbar {
                root.page.input(input, queued_at, samples);
            }
            return Ok(());
        }
        if let Some(popup) = &mut self.select_popup {
            // WebFrameWidgetImpl::HandleKeyEvent / HandleCharEvent. The
            // popup consumes the whole sequence, including text and IME.
            if let Some(close) = down.and_then(|key| popup.key_down(key)) {
                self.close_select_popup(Some(close));
            }
            return Ok(());
        }
        if let InputEvent::Key(key) = &input {
            let current = self
                .popup
                .as_ref()
                .map(|popup| popup.page.document)
                .or_else(|| self.focused_page().map(|page| page.document));
            let Some(target) = self.input_surfaces.Keyboard(key, current) else {
                return Ok(());
            };
            // A Char can arrive after RawKeyDown changed the active tab.
            if Some(target) != current {
                if let Some(origin) = self
                    .input_surface(target)
                    .or_else(|| self.tabs.background_page(target))
                {
                    origin.input(input, queued_at, samples);
                }
                return Ok(());
            }
        }
        if let Some(popup) = &mut self.popup {
            if let Some(key) = down {
                if key.key == "Escape" {
                    self.dismiss_popup();
                    self.scene();
                    return Ok(());
                }
                if popup.move_focus(key) {
                    return Ok(());
                }
                if key.key == "Enter" {
                    if let Some(action) = popup.selected_action().map(str::to_owned) {
                        self.dismiss_popup();
                        self.scene();
                        return self.action(&action);
                    }
                }
            }
            popup.page.input(input, queued_at, samples);
        } else if let Some(page) = self.focused_page() {
            page.input(input, queued_at, samples);
        }
        Ok(())
    }

    fn mouse_input(
        &mut self,
        mut event: MouseEvent,
        hit: Option<SurfaceRoute>,
        queued_at: Instant,
        samples: usize,
    ) {
        #[cfg(feature = "cdp")]
        if let Some(picker) = self.picker.upgrade() {
            use crate::inspection::dom::Pick;
            if let Some(route) = hit.filter(|route| {
                self.interactive_content()
                    .is_some_and(|p| p.document == route.document)
            }) {
                let point = route.local(event.position);
                // Consume the release too, so no part of the click reaches the page.
                picker.input(if event.r#type == MouseEventType::kUp {
                    Pick::Select(point.x, point.y)
                } else {
                    Pick::Hover(point.x, point.y)
                });
                return;
            }
            picker.input(Pick::Leave);
        }
        let pressed = event.r#type == MouseEventType::kDown;
        if pressed {
            let focus = hit.and_then(|route| crate::PageId::from_document(route.document));
            if self.mounted_focus != focus {
                self.mounted_focus = focus;
                self.set_active_pages();
            }
        }
        if let Some(popup) = &mut self.select_popup {
            if popup.route_mouse(&mut event, self.viewport) {
                popup
                    .page
                    .input(InputEvent::Mouse(event), queued_at, samples);
                return;
            }
            // Presses on the owner reach its widget, which cancels the popup.
            if pressed && hit.is_none_or(|route| route.document == TOOLBAR) {
                self.close_select_popup(Some(interaction::embedder::popup::PopupMenuClose::Cancel));
            }
        }
        if let Some(route) = self.input_surfaces.MouseCapture(&event, hit) {
            if let Some(page) = self.input_surface(route.document) {
                event.position = route.local(event.position);
                page.input(InputEvent::Mouse(event), queued_at, samples);
            } else {
                self.input_surfaces.SurfaceRemoved(route.document);
            }
            return;
        }
        if let Some(popup) = &self.popup {
            if popup.contains(event.position, self.viewport) {
                event.position.y -= self.viewport.content_top_dip();
                popup
                    .page
                    .input(InputEvent::Mouse(event), queued_at, samples);
                return;
            }
            if pressed {
                self.dismiss_popup();
                self.scene();
            }
        }
        if let Some(route) = hit.filter(|route| route.document.0 == crate::mount::MOUNTED) {
            if let Some(page) = self.input_surface(route.document) {
                event.position = route.local(event.position);
                page.input(InputEvent::Mouse(event), queued_at, samples);
            }
            return;
        }

        let toolbar = if event.r#type == MouseEventType::kLeave {
            self.in_toolbar
        } else {
            let Some(route) = hit else { return };
            route.document == TOOLBAR
        };
        // Toolbar focus is reported by the Page after resolving the control.
        if pressed && !toolbar {
            self.focus_contents();
        }
        if self.in_toolbar != toolbar {
            self.leave_hovered_page(event.buttons, queued_at);
            self.in_toolbar = toolbar;
        }
        if toolbar {
            if let Some(root) = &self.toolbar {
                root.page
                    .input(InputEvent::Mouse(event), queued_at, samples);
            }
        } else if let Some(page) = self.interactive_content() {
            let origin = hit.map_or_else(|| self.content_origin(), |route| route.origin);
            event.position.x -= origin.x;
            event.position.y -= origin.y;
            page.input(InputEvent::Mouse(event), queued_at, samples);
        }
    }

    fn leave_hovered_page(&self, buttons: u16, queued_at: Instant) {
        let previous = if self.in_toolbar {
            self.toolbar.as_ref().map(|root| &root.page)
        } else {
            self.tabs.active.contents.primary_page()
        };
        if let Some(page) = previous {
            let leave = MouseEvent {
                r#type: MouseEventType::kLeave,
                position: Offset { x: -1.0, y: -1.0 },
                buttons,
                ..Default::default()
            };
            page.input(InputEvent::Mouse(leave), queued_at, 1);
        }
    }

    fn event(&mut self, document: Document, event: Event) -> io::Result<()> {
        // Surface and selection changes also come from mounted Pages.
        match event {
            Event::TopFixedColor(color) => {
                if let Some(root) = &mut self.toolbar {
                    root.top_fixed_color(document, color);
                }
                return Ok(());
            }
            Event::Selection(handles) => {
                if let Some(page) = self.input_surface(document).or_else(|| self.tabs.primary_page(document)) {
                    page.selection.update(handles);
                }
                return Ok(());
            }
            Event::SurfaceChanged(update) => {
                self.surface_changed(document, update);
                return Ok(());
            }
            _ => {}
        }
        if let Some(id) = crate::PageId::from_document(document) {
            self.mounted_event(id, event);
            return Ok(());
        }

        // The outgoing producer can still complete UpdateState or release
        // its own navigation after failure. Its identity is checked by WebContents.
        match &event {
            Event::NavigationPrepared { token } => {
                return self.continue_prepared_navigation(document, Some(*token));
            }
            Event::Error(error) if error.terminal => {
                self.continue_prepared_navigation(document, None)?;
            }
            Event::OpenPopupMenu(request) => return self.open_select_popup(document, request),
            Event::ClosePopupMenu { document: owner, select } => {
                if self.select_popup.as_ref().is_some_and(|popup| {
                    popup.owner == document && popup.document == *owner && popup.select == *select
                }) {
                    self.close_select_popup(None);
                }
                return Ok(());
            }
            _ => {}
        }
        if let Event::HistoryStateUpdated(item) = event {
            if let Some(tab) = self.tabs.get_mut(document.0) {
                tab.contents.controller.update_history_state(item);
            }
            return Ok(());
        }
        if self.select_popup.as_ref().is_some_and(|popup| popup.page.document == document) {
            self.select_popup_event(event);
            return Ok(());
        }
        if self.tabs.get(document.0).and_then(|tab| tab.contents.pending_generation()) == Some(document.1) {
            self.pending_event(document, event);
            return Ok(());
        }

        // These notifications retain their document identity across replacement.
        match event {
            Event::ValidationMessageVisibility(visibility) => overlays::announce_validation(document, &visibility),
            Event::ValidationBubbleSize { width, height } => {
                if let Some(overlay) = &mut self.validation_overlay {
                    overlay.measured(document, (width, height), self.viewport.overlay());
                }
            }
            Event::TouchDisposition { unique_touch_event_id, consumed } => {
                if consumed {
                    self.input_surfaces.HandledTouchStartOrFirstTouchMove(document, unique_touch_event_id);
                }
            }
            Event::Error(error) => {
                let terminal = error.terminal;
                (self.output.notify)(UserEvent::PageError(error));
                if terminal {
                    self.page_failed(document);
                }
            }
            event => {
                if let Some(source) = self.event_source(document, &event) {
                    return self.live_event(source, document, event);
                }
            }
        }
        Ok(())
    }

    fn surface_changed(&mut self, document: Document, update: SurfaceUpdate) {
        if let SurfaceUpdate::Evicted(_) = update {
            if let Some(entry) = crate::PageId::from_document(document).and_then(|id| self.mounted.get(&id)) {
                entry.page.surface_evicted();
            }
            if let Some(page) = self.tabs.primary_page(document) {
                page.surface_evicted();
            }
        }
        if self.toolbar.as_mut()
            .is_some_and(|root| root.surface_changed(document, update, &self.tabs))
        {
            self.scene();
        }
    }

    fn select_popup_event(&mut self, event: Event) {
        use interaction::embedder::popup::PopupMenuClose;
        match event {
            // PagePopupController::setValueAndClosePopup of a picked
            // entry (listPicker's mouseup on an option).
            Event::ControlActivated { target } => {
                if let Some(list_index) = target
                    .as_deref()
                    .and_then(chrome::select_popup_list_index)
                {
                    self.close_select_popup(Some(PopupMenuClose::SetValue {
                        list_index,
                        is_keyboard_event: false,
                    }));
                }
            }
            Event::CursorChanged(cursor) => {
                (self.output.notify)(UserEvent::CursorChanged(cursor));
            }
            Event::Error(error) => {
                let terminal = error.terminal;
                (self.output.notify)(UserEvent::PageError(error));
                if terminal {
                    self.close_select_popup(Some(PopupMenuClose::Cancel));
                }
            }
            _ => {}
        }
    }

    fn page_failed(&mut self, document: Document) {
        if self.text_input_owner == Some(document) {
            self.clear_text_input();
        }
        if document == TOOLBAR {
            self.input_regions = Default::default();
        }
        if self.validation_overlay.as_ref().is_some_and(|overlay| {
            overlay.owner == document || overlay.page.document == document
        }) {
            self.dismiss_validation_message();
        }
        if self
            .select_popup
            .as_ref()
            .is_some_and(|popup| popup.owner == document)
        {
            self.close_select_popup(None);
        }
        self.input_surfaces.SurfaceRemoved(document);
        if self
            .popup
            .as_ref()
            .is_some_and(|p| p.page.document == document)
        {
            self.dismiss_popup();
            self.scene();
        }
        if self.tabs.fail_primary(document) {
            self.refresh();
            self.scene();
        }
    }

    /// Until commit only completion, failure and cancellation can affect
    /// the provisional Page. The commit itself then updates joint history.
    fn pending_event(&mut self, document: Document, event: Event) {
        match event {
            Event::HistoryCommitted { item, load_type } => {
                let Some(commit) = self.tabs.commit_pending(document, &item.url) else { return };
                let active = self.tabs.active.id == document.0;
                if let Some(previous) = commit.previous {
                    if let Some(root) = self.toolbar.as_mut().filter(|_| active) {
                        root.commit_navigation(previous.document, document, commit.hold_previous);
                    }
                    self.input_surfaces.SurfaceRemoved(previous.document);
                }
                if active {
                    self.set_active_pages();
                } else if let Some(page) = self.tabs.primary_page(document) {
                    page.send(page::Command::Active(false));
                }
                self.commit_history(document, item, load_type);
            }
            Event::Error(error) => {
                let terminal = error.terminal;
                (self.output.notify)(UserEvent::PageError(error));
                if terminal {
                    self.discard_pending_navigation(document.0);
                }
            }
            Event::Status { loading: false, .. } => {
                self.discard_pending_navigation(document.0);
            }
            _ => {}
        }
    }

    fn event_source(&self, document: Document, event: &Event) -> Option<PageSource> {
        let (source, page) = if document == TOOLBAR {
            (PageSource::Toolbar, &self.toolbar.as_ref()?.page)
        } else if let Some(popup) = self.popup.as_ref().filter(|popup| popup.page.document == document) {
            (PageSource::Menu, &popup.page)
        } else {
            let page = self.tabs.primary_page(document)?;
            let source = if self.tabs.active.id == document.0 {
                PageSource::ActiveTab
            } else {
                PageSource::BackgroundTab
            };
            (source, page)
        };
        // The producer can fail after it queued a valid history commit.
        (!page.failed() || matches!(event, Event::HistoryCommitted { .. })).then_some(source)
    }

    fn live_event(&mut self, source: PageSource, document: Document, event: Event) -> io::Result<()> {
        let toolbar = source == PageSource::Toolbar;
        let active = source == PageSource::ActiveTab;
        match event {
            Event::ValidationMessage(update) => self.validation_message(document, update)?,
            Event::CaptureMouseEventsToWidget(capture) => {
                if let Some(route) = self.surface_route(document) {
                    self.input_surfaces
                        .CaptureMouseEventsToWidget(route, capture && self.active);
                }
            }
            Event::AuxiliaryNavigationTarget(lookup) => {
                let request_id = lookup.request_id;
                let result = if matches!(source, PageSource::Toolbar | PageSource::Menu) {
                    Ok(false)
                } else {
                    self.reserve_auxiliary_navigation_target(document, lookup)
                };
                let accepted = result.as_ref().is_ok_and(|accepted| *accepted);
                if let Some(source) = self.input_surface(document).or_else(|| self.tabs.background_page(document)) {
                    source.send(page::Command::CompleteAuxiliaryNavigationTarget {
                        request_id,
                        accepted,
                    });
                }
                result?;
            }
            Event::CursorChanged(cursor) => {
                let owns_cursor = match source {
                    PageSource::Toolbar => self.in_toolbar,
                    PageSource::Menu => true,
                    PageSource::ActiveTab => !self.in_toolbar,
                    PageSource::BackgroundTab => false,
                };
                if owns_cursor {
                    (self.output.notify)(UserEvent::CursorChanged(cursor));
                }
            }
            Event::StartSystemDrag(mut start) => {
                if source != PageSource::BackgroundTab {
                    if let Some(route) = self.surface_route(document) {
                        start.origin = (route.origin.x, route.origin.y);
                    }
                    (self.output.notify)(UserEvent::StartSystemDrag(start));
                } else {
                    start.fail(platform::host::drag::Failure::BusyOrUnavailable);
                }
            }
            Event::Autoscroll(effect) => {
                let gestures = self.input_surfaces.Autoscroll(document, effect);
                if let Some(page) = self.input_surface(document).or_else(|| self.tabs.background_page(document)) {
                    for gesture in gestures {
                        page.input(InputEvent::Gesture(gesture), Instant::now(), 1);
                    }
                }
            }
            Event::EventHandlerChrome(effect) => {
                self.input_surfaces.EventHandlerChrome(document, effect)
            }
            Event::TouchTextInput { request, target } if source != PageSource::BackgroundTab => {
                (self.output.notify)(UserEvent::TouchTextInput { request, target });
            }
            Event::Feedback {
                mut caret,
                text_input,
            } => {
                if self.mounted_focus.is_none() && ((toolbar && self.tabs.active.omnibox.focused)
                    || (active && !self.tabs.active.omnibox.focused))
                {
                    if !toolbar {
                        if let Some(rect) = &mut caret {
                            let origin = self.content_origin();
                            rect.x += origin.x;
                            rect.y += origin.y;
                        }
                    }
                    self.text_input_owner = text_input.as_ref().map(|_| document);
                    (self.output.notify)(UserEvent::TextInputChanged {
                        caret,
                        state: text_input,
                    });
                }
            }
            event => match source {
                PageSource::ActiveTab | PageSource::BackgroundTab => return self.tab_event(document, event),
                PageSource::Toolbar | PageSource::Menu => return self.controls_event(source, event),
            },
        }
        Ok(())
    }

    fn tab_event(&mut self, document: Document, event: Event) -> io::Result<()> {
        let active = self.tabs.active.id == document.0;
        match event {
            Event::HistoryNavigation(delta) => {
                self.history_for(document.0, delta as isize)?;
            }
            Event::HistoryCommitted { item, load_type } => self.commit_history(document, item, load_type),
            Event::ChildHistoryCommitted { item, load_type } => {
                let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
                if let Some(commit) = tab.contents.commit_child_history(item, load_type) {
                    self.publish_history(document.0, commit);
                }
            }
            Event::LoadProgress(progress) => {
                let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
                let visible = tab.contents.update_load_progress(progress);
                if active {
                    if let (Some(chrome), Some(status)) = (&mut self.toolbar, visible) {
                        chrome.update_progress(status);
                    }
                }
            }
            Event::Favicon(icon) => {
                // The Page identity check above rejects retired generations.
                let tab = self.tabs.get_mut(document.0).expect("current tab document");
                if tab.favicon.is_some() || icon.is_some() {
                    tab.favicon = icon;
                    self.refresh();
                    self.scene();
                }
            }
            Event::Status { url, title, loading } => {
                let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
                let changed = match tab.contents.update_primary_status(url, title, loading) {
                    web_contents::StatusChange::Outgoing => return Ok(()),
                    web_contents::StatusChange::Updated => false,
                    web_contents::StatusChange::LocationChanged => true,
                };
                self.publish_tab_status(document.0, changed);
            }
            Event::DropNavigate(request) => {
                if request.foreground {
                    self.new_tab(request.request, false)?;
                } else {
                    self.new_background_tab(request.request)?;
                }
            }
            Event::Navigate(request) => {
                self.navigate_from_page(document, request)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn controls_event(&mut self, source: PageSource, event: Event) -> io::Result<()> {
        let toolbar = source == PageSource::Toolbar;
        match event {
            Event::BrowserLayout { viewport, content, mounts, regions, resize } if toolbar => {
                // Check every layout, including CSS-only commits that carry
                // no resize acknowledgement, against the current root widget.
                if viewport != self.viewport.widget() {
                    return Ok(());
                }
                if let Some(content) = content {
                    self.apply_content_layout(content, resize);
                }
                self.apply_mounted_layout(&mounts, resize);
                self.input_regions = regions;
                self.scene();
            }
            Event::BrowserMessage(message) if toolbar => {
                (self.output.notify)(UserEvent::BrowserMessage(message));
            }
            #[cfg(feature = "devtools-panel")]
            Event::DevToolsReply { request, ready } if toolbar => {
                if let Err(error) = self.devtools.reply(request, ready, &self.cdp) {
                    self.output.message(error);
                }
                self.scene();
            }
            Event::WebContents(owner, command) if toolbar => {
                use chrome::web_contents::Command;
                let tab = &self.tabs.active;
                if owner != (tab.id, tab.contents.document_generation()) {
                    return Ok(());
                }
                let dismiss = self.panel_open();
                if dismiss {
                    self.dismiss_popup();
                }
                match command {
                    Command::Back => self.history(-1)?,
                    Command::Forward => self.history(1)?,
                    Command::Reload => self.reload()?,
                    Command::Stop => self.stop_loading()?,
                    Command::Navigate(input) => self.navigate(
                        loader::network::URLRequest {
                            url: chrome::omnibox::destination_for_input(input),
                            ..Default::default()
                        },
                        true,
                        false,
                    )?,
                }
                if dismiss {
                    self.scene();
                }
            }
            Event::ControlActivated { target } => {
                if toolbar && target.as_deref() == Some("address") {
                    // A recognized tap has no preceding native mouse-down.
                    // Select on first activation only, preserving later caret taps.
                    if !self.tabs.active.omnibox.focused {
                        self.focus_address();
                    }
                } else if let Some(action) = target {
                    let action = action.strip_prefix("panel-").unwrap_or(&action);
                    let dismiss = !toolbar || (self.panel_open()
                        && !matches!(action, "tabsearch" | "menu" | "site"));
                    if dismiss {
                        self.dismiss_popup();
                    }
                    self.action(action)?;
                    if dismiss {
                        self.scene();
                    }
                }
            }
            Event::Chrome(ChromeAction::TabPressed(id)) if toolbar => self.activate(id),
            Event::Chrome(ChromeAction::TabCloseRequested(id)) if toolbar => self.close(id)?,
            Event::Chrome(ChromeAction::Omnibox(owner, action)) if toolbar => {
                use chrome::omnibox::Action;
                // This toolbar is shared by all WebContents. A queued edit
                // belongs to the document displayed when it was dispatched.
                let selected = owner.0 == self.tabs.active.id;
                let Some(tab) = self.tabs.get_mut(owner.0) else {
                    return Ok(());
                };
                if tab.contents.document_generation() != owner.1 {
                    return Ok(());
                }
                match action {
                    Action::Changed(text, selection) => {
                        let acquired = !tab.omnibox.focused;
                        tab.omnibox.changed(&tab.contents.status.location, text, selection);
                        if selected && acquired {
                            self.dismiss_validation_message();
                            self.active_pages();
                            self.scene();
                        }
                    }
                    Action::Revert
                        if selected && self.toolbar.as_ref().is_some_and(|t| t.view.expandable()) =>
                    {
                        self.cancel_edit();
                    }
                    Action::Revert => {
                        tab.omnibox.reset(true);
                        if selected {
                            self.address();
                            self.scene();
                        }
                    }
                    Action::Blur if selected => self.focus_contents(),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}
