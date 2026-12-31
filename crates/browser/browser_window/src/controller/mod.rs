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
mod input_surface_routing;
mod page_dom;
mod page_error;
mod page_presentation;
mod page_runtime;
pub(super) mod presentation_runtime;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
mod screencast;
mod tabs;
mod touch_selection;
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
    engine::PageInsets,
    input_surface_routing::{InputSurfaceRouting, SurfaceRoute},
    page_presentation::{Document, Placement, Scene, SurfaceUpdate, Thumbnail},
    page_runtime::{self as page, Event, Handle, Patch},
    views::{BrowserView, FrameLayout, Menu, MenuKind, Panel, EMBEDDED_VIEWS},
};
use interaction::input_events::*;
use web_contents::HistoryNavigation;
use navigation_history::FrameLoadType;
use std::{
    io,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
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

// Project the window edges onto the embedded widget, then expose only
// the safe area still inside its layout viewport. Like WKWebViewIOS.mm
// _computedUnobscuredSafeAreaInset and Blink Page::UpdateSafeAreaInsetWithBrowserControls,
// subtract permanent obstructions once. The keyboard only clips the visual viewport.
fn embedded_insets(
    root: Viewport,
    child: Viewport,
    origin: Offset,
    reserved: browser::page::ViewportInsets,
    safe_area: Option<platform::display::SafeAreaInsets>,
) -> PageInsets {
    let px = |dip: f64| (dip * root.scale).round() as i64;
    let left = px(origin.x);
    let top = px(origin.y);
    let right = i64::from(root.width) - left - i64::from(child.width);
    let bottom = i64::from(root.height) - top - i64::from(child.height);
    let overlap = |inset: u32, gap: i64, extent: u32| {
        (i64::from(inset) - gap.max(0)).clamp(0, i64::from(extent)) as u32
    };
    let mut viewport = browser::page::ViewportInsets::default();
    viewport.top = overlap(reserved.top, top, child.height);
    viewport.bottom = overlap(reserved.bottom, bottom, child.height);
    viewport.occluded = overlap(reserved.bottom.saturating_add(reserved.occluded), bottom, child.height)
        .saturating_sub(viewport.bottom);
    let safe_area = safe_area.map(|safe| {
        let remaining = |dip: u32, gap: i64, extent: u32| {
            let pixels = overlap(px(f64::from(dip)) as u32, gap, extent);
            (f64::from(pixels) / child.scale).round() as u32
        };
        let height = viewport.layout_height(child.height);
        platform::display::SafeAreaInsets {
            top: remaining(safe.top, top + i64::from(viewport.top), height),
            bottom: remaining(safe.bottom, bottom + i64::from(viewport.bottom), height),
            left: remaining(safe.left, left, child.width),
            right: remaining(safe.right, right, child.width),
        }
    });
    PageInsets { viewport, safe_area }
}

struct Popup {
    page: Handle,
    kind: MenuKind,
    x: f64,
    width: f64,
    height: f64,
    actions: Vec<String>,
    selected: Option<usize>,
}

impl Popup {
    fn contains(&self, point: Offset, viewport: Viewport) -> bool {
        let y = point.y - viewport.content_top_dip();
        point.x >= self.x && point.x < self.x + self.width
            && y >= 0.0 && y < self.height.min(viewport.content_height())
    }
}
/// The popup widget of a content Page's `<select>` (WebPagePopupImpl for an
/// InternalPopupMenu): an independent Page built from the PopupMenuRequest
/// values, placed over the content viewport. Keys go to it while it is
/// shown (WebFrameWidgetImpl::HandleKeyEvent's popup routing); its close
/// returns to the owner Page as `Command::PopupMenuDidClose`.
struct SelectPopup {
    owner: Document,
    document: u128,
    select: u64,
    page: Handle,
    /// The list box rect in content-viewport CSS pixels.
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    /// Each option entry's list index and whether it can be picked.
    options: Vec<(i32, bool)>,
    /// The highlighted entry of `options`.
    highlighted: Option<usize>,
    /// A mouse press started in the popup and is not released yet.
    pressed: bool,
}
/// Non-interactive browser UI. Its independent Page never receives author
/// input or shares DOM state with the anchored document.
struct ValidationOverlay {
    owner: Document,
    control: u64,
    anchor: browser::page::ValidationMessageRect,
    size: Option<(f64, f64)>,
    hiding_deadline: Option<Instant>,
    message: Arc<[u16]>,
    page: Handle,
}
struct NativeDropRoute {
    data: Arc<interaction::embedder::drag::WebDragData>,
    route: Option<SurfaceRoute>,
    last: platform::host::drag::Target,
}
pub(crate) const TOOLBAR: Document = (0, 0);

struct BrowserRoot {
    page: Handle,
    view: BrowserView,
    surfaces: FlatMap<Document, viz::adapter::SurfaceId>,
    thumbnails: FlatMap<Document, Thumbnail>,
    menu: Option<MenuKind>,
    panel: Arc<Panel>,
    dock_bottom: Option<u32>,
    top_colors: FlatMap<Document, u32>,
    load_progress: Option<u8>,
    // Only the active main view can inherit a committed predecessor's pixels.
    paint_holding: Option<(Document, Instant)>,
    // Last usable layout of the main slot. This belongs to the browser
    // Page, independently of which tab currently supplies its pixels.
    content_geometry: Option<chrome::web_contents::Geometry>,
    target: Option<chrome::web_contents::Target>,
    bindings: [Option<(Document, viz::adapter::SurfaceId)>; EMBEDDED_VIEWS.len()],
}

impl BrowserRoot {
    // RenderFrameHostManager::CommitPending / RenderWidgetHostImpl::
    // InitializePaintHolding. Start at commit, never during the request.
    fn commit_navigation(&mut self, previous: Document, next: Document, allowed: bool) {
        // blink/common/widget/constants.cc, kNewContentRenderingDelay.
        const NEW_CONTENT_RENDERING_DELAY: Duration = Duration::from_secs(4);
        self.paint_holding = (allowed && self.bindings[0].is_some_and(|(doc, _)| doc == previous)
            && !self.surfaces.contains_key(&next))
            .then(|| (next, Instant::now() + NEW_CONTENT_RENDERING_DELAY));
    }

    fn update_progress(&mut self, status: &web_contents::PageStatus) {
        if !self.view.layout.navigation.at_bottom {
            return;
        }
        let next = status.loading.then_some(status.load_progress);
        if self.load_progress != next {
            self.load_progress = next;
            self.page.visual_patch(BrowserView::load_progress(next));
        }
    }

    /// Keep the previous Surface during a same-tab navigation, but never
    /// show another tab's pixels or resurrect a dismissed overlay.
    fn embed(
        &mut self,
        documents: [Option<Document>; EMBEDDED_VIEWS.len()],
        mounted: &mut FlatMap<crate::PageId, mounted_pages::Entry>,
        tabs: &tabs::Tabs<Handle>,
        viewport: Viewport,
        dock_bottom: u32,
    ) -> u64 {
        self.update_progress(&tabs.active.contents.status);
        // A tab change, the new frame or the deadline releases this fallback.
        // Unrelated toolbar changes must never renew the deadline.
        self.paint_holding = self.paint_holding.filter(|(target, deadline)| {
            Some(*target) == documents[0] && !self.surfaces.contains_key(target)
                && Instant::now() < *deadline
        });
        let mut patches = Vec::new();
        if viewport.toolbar_at_bottom && self.dock_bottom != Some(dock_bottom) {
            self.dock_bottom = Some(dock_bottom);
            let bottom = f64::from(dock_bottom) / viewport.scale;
            for (id, offset) in [("navigation", bottom), ("panel", bottom + viewport.toolbar_dip())] {
                patches.push(Patch::Attribute {
                    id: id.into(),
                    name: "style".into(),
                    value: Some(format!("bottom:{offset}px")),
                });
            }
        }
        let previous_document = self.bindings[0].map(|(doc, _)| doc);
        for ((binding, id), document) in self.bindings.iter_mut().zip(EMBEDDED_VIEWS).zip(documents) {
            let next = document.and_then(|doc| {
                self.surfaces.get(&doc).map(|&surface| (doc, surface))
                    .or_else(|| binding.filter(|_| {
                        self.paint_holding.is_some_and(|(target, _)| target == doc)
                    }))
            });
            let surface = next.map(|(_, surface)| surface);
            if id == EMBEDDED_VIEWS[0] {
                // Navigation targets the selected WebContents even when paint
                // holding still shows its predecessor or it has no frame yet.
                let tab = &tabs.active;
                if self.target.map(|t| t.page_id) != Some(tab.page_id) {
                    patches.push(mounted_pages::attribute("content", Some(tab.page_id)));
                }
                let target = chrome::web_contents::Target {
                    page_id: tab.page_id,
                    document: (tab.id, tab.contents.document_generation()),
                    loading: tab.contents.status.loading,
                };
                if self.target != Some(target) || *binding != next {
                    self.target = Some(target);
                    patches.push(Patch::WebContents { target, binding: next });
                }
            } else if *binding != next {
                patches.push(Patch::Embed { id: id.into(), surface });
            }
            *binding = next;
        }
        for (&page_id, entry) in mounted.iter_mut() {
            let Some(layout) = entry.layout else { continue };
            let surface = self.surfaces.get(&entry.page.document).copied();
            if surface != entry.surface {
                entry.surface = surface;
                patches.push(Patch::MountedSurface { element: layout.element, page_id, surface });
            }
        }
        // Follow the surface that is actually shown, including paint holding.
        let shown = self.bindings[0].map(|(doc, _)| doc);
        if viewport.toolbar_at_bottom && shown != previous_document {
            let color = shown.and_then(|doc| self.top_colors.get(&doc).copied());
            patches.push(BrowserView::top_inset(color));
        }
        let next = self.menu.map_or_else(Panel::default, |kind| {
            self.view.panel(kind, tabs, viewport, &self.thumbnails)
        });
        if *self.panel != next {
            self.panel = Arc::new(next);
            patches.push(Patch::Panel(self.panel.clone()));
        }
        self.page.patches(patches)
    }
}

enum HandleCapture {
    Dragging(Document),
    // Consume the remainder of a cancelled sequence even after navigation.
    Draining,
}

/// Lives on the browser sequence. The UI loop owns the corresponding
/// BrowserWindow and keeps the native PlatformWindow on the UI sequence.
pub(crate) struct Controller {
    compositor: crate::CompositorFactories,
    mounted: FlatMap<crate::PageId, mounted_pages::Entry>,
    mounted_focus: Option<crate::PageId>,
    sidebar: sidebar::Divider,
    #[cfg(feature = "devtools-panel")]
    devtools: tools_page::Panel,
    #[cfg(feature = "cdp")]
    cdp: crate::CdpEndpoint,
    #[cfg(feature = "cdp")]
    picker: std::sync::Weak<crate::inspection::dom::Picker>,
    renderer: BrowserRenderer,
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
    routes: page::FrameRoutes,
    source: Arc<begin_frame_source::LogicalBeginFrameSource>,
    frames: mpsc::Sender<window_runtime::Command>,
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    context: Arc<browser::BrowserContext>,
    preferences: browser::PagePreferences,
    services: Arc<platform::host::WindowServices>,
    input_regions: chrome::controls::InputRegions,
    wheel_input: browser::mouse_wheel_phase_handler::MouseWheelPhaseHandler,
    next_navigation_preparation: u64,
    navigation_preparations: FlatMap<u64, NavigationPreparation>,
    auxiliary_navigation_targets: FlatMap<u64, AuxiliaryNavigationTarget>,
}

/// The host reserves an actual browsing context before the source anchor
/// continuation resumes. A later navigation consumes this exact target;
/// neither phase reconstructs the destination from a URL or a tab selection.
struct AuxiliaryNavigationTarget {
    source: Document,
    tab_id: u64,
    host: browser::page::NavigationHostMetadata,
}

/// The host retains the UI continuation while the outgoing document
/// publishes UpdateState. Only an acknowledgement token crosses to that Page.
struct NavigationPreparation {
    document: Document,
    token: u64,
    request: loader::network::URLRequest,
    record: bool,
    focus_address: bool,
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
    fn embedded_insets_follow_all_four_edges_and_widget_origin() {
        use platform::display::SafeAreaInsets;
        use super::{embedded_insets, Offset};

        let root = Viewport::for_content(402, 874, 3., 0);
        let safe = SafeAreaInsets { top: 62, bottom: 34, left: 48, right: 44 };
        let child = Viewport::for_content(362, 794, 3., 0);
        let local = |x, y| embedded_insets(root, child, Offset { x, y }, Default::default(), Some(safe));
        assert_eq!(local(0., 0.).safe_area, Some(SafeAreaInsets {
            top: 62, bottom: 0, left: 48, right: 4,
        }));
        assert_eq!(local(10., 20.).safe_area, Some(SafeAreaInsets {
            top: 42, bottom: 0, left: 38, right: 14,
        }));
        assert_eq!(local(40., 80.).safe_area, Some(SafeAreaInsets {
            top: 0, bottom: 34, left: 8, right: 44,
        }));
    }

    #[test]
    fn embedded_insets_consume_controls_once_and_keep_keyboard_out_of_layout() {
        use browser::page::ViewportInsets;
        use platform::display::SafeAreaInsets;
        use super::{embedded_insets, Offset};

        let root = Viewport::for_content(402, 874, 3., 0);
        let safe = Some(SafeAreaInsets { top: 62, bottom: 34, ..Default::default() });
        let reserved = ViewportInsets { top: 186, bottom: 270, occluded: 600 };
        let full = embedded_insets(root, root, Offset::default(), reserved, safe);
        assert_eq!(full.safe_area, Some(SafeAreaInsets::default()));
        assert_eq!(full.viewport.layout_height(root.height), 722 * 3);
        assert_eq!(full.viewport.occluded, 600);
        let child = Viewport::for_content(402, 722, 3., 0);
        let inset = embedded_insets(root, child, Offset { x: 0., y: 62. }, reserved, safe);
        assert_eq!(inset.viewport, ViewportInsets { occluded: 600, ..Default::default() });
        assert_eq!(inset.safe_area, full.safe_area);
        let keyboard = ViewportInsets { occluded: 600, ..Default::default() };
        assert_eq!(embedded_insets(root, root, Offset::default(), keyboard, safe).safe_area, safe);
    }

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
        let WindowOptions { address, preferences, compositor, display: engines, max_saved_frames, scheduler } = options;
        let Surface {
            services,
            layout,
            viewport,
            output,
            target,
            frame_source,
            display,
        } = target;
        let config = presentation_runtime::Config::new(
            &target, compositor, engines, max_saved_frames,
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
        let toolbar = if let Some(layout) = layout {
            let view = BrowserView::new(layout, &tabs);
            let toolbar_document = view.document();
            let page = page::spawn(&renderer, page::Params {
                #[cfg(feature = "cdp")]
                inspector: Default::default(),
                document: TOOLBAR,
                url: "browser://toolbar".into(),
                initial_title: "Browser controls".into(),
                viewport: viewport.widget(),
                request: loader::network::URLRequest {
                    url: engine::data_url(&toolbar_document),
                    ..Default::default()
                },
                scripting: false,
                preferences,
                screen: display.screen,
                insets: PageInsets { safe_area: display.safe_area, ..Default::default() },
                page_services: services.page_services()?,
                compositor: config.compositor,
                context: context.clone(),
                services: services.clone(),
                session_storage: None,
                load_favicon: false,
                // BrowserView owns the tab-strip/navigation backdrops in the root Viz
                // frame. The BrowserView Page draws controls and embeds remote
                // views above those quads, so its own background must preserve alpha.
                transparent: true,
                controls: true,
                source: source.clone(),
                routes: routes.clone(),
                frames: frames.clone(),
                events: events.clone(),
            })?;
            Some(BrowserRoot {
                page,
                view,
                surfaces: FlatMap::new(),
                thumbnails: FlatMap::new(),
                menu: None,
                panel: Arc::default(),
                dock_bottom: None,
                top_colors: FlatMap::new(),
                load_progress: None,
                paint_holding: None,
                content_geometry: None,
                target: None,
                bindings: Default::default(),
            })
        } else {
            None
        };
        std::thread::Builder::new()
            .name("browser-host".into())
            .spawn(move || {
                (context.options.presentation_thread)();
                let _trace_scope = browser_tracing::scope(browser_tracing::Context {
                    target_id: 1,
                    ..Default::default()
                });
                let window = Controller {
                    compositor: config.compositor,
                    mounted: FlatMap::new(),
                    mounted_focus: None,
                    sidebar: Default::default(),
                    #[cfg(feature = "devtools-panel")]
                    devtools: Default::default(),
                    #[cfg(feature = "cdp")]
                    cdp,
                    #[cfg(feature = "cdp")]
                    picker: Default::default(),
                    renderer,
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
                    routes,
                    source,
                    frames,
                    events,
                    wheel_input: browser::mouse_wheel_phase_handler::MouseWheelPhaseHandler::new(
                        context.options.input.scroll,
                    ),
                    context,
                    preferences,
                    services,
                    input_regions: Default::default(),
                    next_navigation_preparation: 0,
                    navigation_preparations: FlatMap::new(),
                    auxiliary_navigation_targets: FlatMap::new(),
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
            (self.output.notify)(UserEvent::Message(error.to_string()));
        }
        let mut pending_message = None;
        loop {
            let now = Instant::now();
            self.expire_validation_message(now);
            let paint_deadline = self.toolbar.as_ref()
                .and_then(|root| root.paint_holding.map(|(_, deadline)| deadline));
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
                                (self.output.notify)(UserEvent::Message(error.to_string()));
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
                (self.output.notify)(UserEvent::Message(error.to_string()));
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
            for page in tab
                .contents
                .primary_page()
                .into_iter()
                .chain(tab.contents.pending_page())
            {
                self.send_widget_geometry(page, self.content_origin());
            }
        }
        for entry in self.mounted.values() {
            if let Some(layout) = entry.layout {
                self.send_widget_geometry(&entry.page, layout.geometry.origin);
            }
        }
        if let Some(popup) = &self.popup {
            self.send_widget_geometry(&popup.page, self.overlay_origin());
        }
    }
    // The painted controls end at the safe edge. The row already includes
    // bottom padding, which becomes the gap above a docked keyboard.
    fn resting_dock_bottom(&self) -> u32 {
        let safe = self.display.safe_area.map_or(0, |s| s.bottom);
        let padding = self.toolbar.as_ref().map_or(0, |root| {
            u32::from(root.view.layout.navigation.padding)
        });
        let offset = f64::from(safe.saturating_sub(padding)) * self.viewport.scale;
        offset.round() as u32
    }

    fn dock_bottom(&self) -> u32 {
        self.viewport_inset_bottom.max(self.resting_dock_bottom())
    }

    fn content_inset_bottom(&self) -> u32 {
        if self.viewport.toolbar_at_bottom {
            self.dock_bottom().saturating_add(self.viewport.toolbar_pixels())
        } else {
            self.viewport_inset_bottom
        }
    }

    fn overlay_viewport(&self) -> Viewport {
        Viewport { height: self.viewport.page_pixels(), ..self.viewport.widget() }
    }

    fn tab_viewport(&self) -> Option<Viewport> {
        match &self.toolbar {
            Some(root) => root.content_geometry.map(|box_| box_.viewport),
            None => Some(self.overlay_viewport()),
        }
    }

    fn tab_insets(&self, viewport: Viewport) -> PageInsets {
        let mut reserved = browser::page::ViewportInsets::default();
        if self.viewport.toolbar_at_bottom {
            let safe_top = self.display.safe_area.map_or(0, |s| s.top);
            reserved.top = (f64::from(safe_top) * self.viewport.scale).round() as u32;
            reserved.bottom = self.resting_dock_bottom().saturating_add(self.viewport.toolbar_pixels());
        }
        reserved.occluded = self.content_inset_bottom().saturating_sub(reserved.bottom);
        embedded_insets(self.viewport, viewport, self.content_origin(), reserved, self.display.safe_area)
    }

    fn overlay_insets(&self) -> PageInsets {
        embedded_insets(
            self.viewport, self.overlay_viewport(), self.overlay_origin(),
            Default::default(), self.display.safe_area,
        )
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
        let tab = self
            .tabs
            .ordered()
            .into_iter()
            .find(|tab| tab.id == document.0);
        let page = page::spawn(&self.renderer, page::Params {
            #[cfg(feature = "cdp")]
            inspector: tab.map(|tab| tab.inspector.clone()).unwrap_or_default(),
            session_storage: tab.map(|tab| tab.contents.session_storage().clone()),
            load_favicon: tab.is_some(),
            document,
            url,
            initial_title,
            viewport,
            request,
            scripting: (!controls || document.0 == crate::mount::MOUNTED) && self.context.script.is_some(),
            preferences: self.preferences,
            screen: self.display.screen,
            insets: if controls { self.overlay_insets() } else { self.tab_insets(viewport) },
            page_services: self.services.page_services()?,
            compositor: self.compositor,
            context: self.context.clone(),
            services: self.services.clone(),
            controls,
            transparent,
            source: self.source.clone(),
            routes: self.routes.clone(),
            frames: self.frames.clone(),
            events: self.events.clone(),
        })?;
        self.send_widget_geometry(&page, if controls { self.overlay_origin() } else { self.content_origin() });
        Ok(page)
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

    fn scene(&mut self) {
        #[cfg(feature = "cdp")]
        self.cdp.update(&self.tabs.active);
        let viewport = self.viewport;
        let FrameLayout { root, content, background: mut browser_root } =
            FrameLayout::new(viewport, self.toolbar.as_ref().map(|surface| &surface.view));
        if std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() == Ok("1") {
            // Preserve the toolbar's explicit opaque quads while leaving the
            // content area behind a transparent Page unfilled. This mirrors
            // DevTools' transparent default-background override for raster
            // parity diagnostics.
            browser_root.background_color = [0; 4];
        }
        let mut live_documents = Vec::new();
        let mut background_documents = Vec::new();
        for tab in self.tabs.ordered() {
            if let Some(page) = tab.contents.primary_page() {
                live_documents.push(page.document);
                if tab.id != self.tabs.active.id {
                    background_documents.push(page.document);
                }
            }
            if let Some(page) = tab.contents.pending_page() {
                live_documents.push(page.document);
            }
        }
        let children = self.child_views().map(|page| page.map(|p| p.document));
        live_documents.extend(children.iter().skip(1).flatten().copied());
        for entry in self.mounted.values() {
            live_documents.push(entry.page.document);
            if entry.layout.is_none() {
                background_documents.push(entry.page.document);
            }
        }
        let mut placements = Vec::new();
        let mut embedded = Vec::new();
        let dock_bottom = self.dock_bottom();
        let mut root_revision = 0;
        if let Some(chrome) = &mut self.toolbar {
            let document = chrome.page.document;
            live_documents.push(document);
            placements.push(Placement { document, destination: root });
            chrome.top_colors.retain(|doc, _| live_documents.contains(doc));
            chrome.surfaces.retain(|doc, _| live_documents.contains(doc));
            chrome.thumbnails.retain(|doc, _| live_documents.contains(doc));
            root_revision = chrome.embed(children, &mut self.mounted, &self.tabs, viewport, dock_bottom);
            #[cfg(feature = "devtools-panel")]
            self.devtools.sync_loading(&chrome.page, |id| {
                self.mounted.get(&id).is_some_and(|entry| entry.surface.is_some())
            });
            embedded.extend(self.mounted.values().filter_map(|entry| {
                entry.layout?;
                Some((entry.page.document, entry.surface?))
            }));
            embedded.extend(chrome.bindings.iter().flatten().copied());
        } else {
            // Content-only windows have no BrowserView Page to embed into.
            placements.extend(children.into_iter().flatten().map(|document| {
                Placement { document, destination: content }
            }));
        }
        let selection_target = self.selection_target();
        if let Some(HandleCapture::Dragging(captured)) = self.handle_capture {
            if selection_target.map(|r| r.document) != Some(captured) {
                if let Some(page) = self.input_surface(captured) {
                    page.selection.cancel();
                }
                self.handle_capture = Some(HandleCapture::Draining);
            }
        }
        let _ = self.frames.send(window_runtime::Command::Display(
            display::Message::Scene(Scene {
                selection_target,
                viewport,
                browser_root,
                active_document: children[0],
                placements,
                embedded,
                live_documents,
                background_documents,
                tab_switcher_open: self.toolbar.as_ref().is_some_and(|root| root.menu == Some(MenuKind::Tabs)),
                metadata: self.input_regions.drag.clone(),
                root_revision,
            }),
        ));
        // Cross-thread frame delivery starts only after embedding metadata is
        // enqueued, so a fast new producer cannot be pruned as an orphan.
        for entry in self.mounted.values() {
            entry.page.visible(self.visible && entry.layout.is_some());
        }
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.visible(self.visible);
        }
        if let Some(page) = self.tabs.active.contents.primary_page() {
            page.visible(self.visible);
        }
        // A provisional main frame is not embedded until HistoryCommitted,
        // but Chromium still treats its RenderWidget as shown so it can run
        // the BeginMainFrame that produces that commit.  Leaving it hidden
        // consumes the initial physical pulse while cc is waiting on main;
        // the committed replacement can then never publish its first frame.
        if let Some(page) = self.tabs.active.contents.pending_page() {
            page.visible(self.visible);
        }
        if let Some(popup) = &self.popup {
            popup.page.visible(self.visible);
        }
        if let Some(popup) = &self.select_popup {
            popup.page.visible(self.visible);
        }
        if let Some(overlay) = &self.validation_overlay {
            overlay.page.visible(self.visible);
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
            for page in tab.contents.primary_page().into_iter().chain(tab.contents.pending_page()) {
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
        let Some(tab) = self.tabs.get(tab_id) else { return Ok(()) };
        let Some(page) = tab.contents.primary_page().filter(|page| !page.failed()) else {
            return self.navigate_prepared(tab_id, request, record, focus_address);
        };
        self.next_navigation_preparation += 1;
        let token = self.next_navigation_preparation;
        self.navigation_preparations.insert(
            tab_id,
            NavigationPreparation {
                document: page.document,
                token,
                request,
                record,
                focus_address,
            },
        );
        page.send(page::Command::PrepareNavigation { token });
        Ok(())
    }
    fn continue_prepared_navigation(
        &mut self,
        document: Document,
        token: Option<u64>,
    ) -> io::Result<()> {
        if !self
            .navigation_preparations
            .get(&document.0)
            .is_some_and(|preparation| {
                preparation.document == document
                    && token.is_none_or(|token| token == preparation.token)
            })
        {
            return Ok(());
        }
        let preparation = self.navigation_preparations.remove(&document.0).unwrap();
        self.navigate_prepared(
            document.0,
            preparation.request,
            preparation.record,
            preparation.focus_address,
        )
    }

    fn navigate_prepared(
        &mut self,
        tab_id: u64,
        mut request: loader::network::URLRequest,
        record: bool,
        focus_address: bool,
    ) -> io::Result<()> {
        let _trace = browser_tracing::span("browser", "Host.Navigate");
        let location = crate::normalize_address(&request.url)?;
        // Selection can change while the outgoing document saves its state.
        let active = self.tabs.active.id == tab_id;
        let Some(tab) = self.tabs.get_mut(tab_id) else { return Ok(()) };
        tab.contents.controller.prepare_navigation(
            &mut request,
            if record { FrameLoadType::Standard } else { FrameLoadType::ReplaceCurrentItem },
        );
        let generation = tab.contents.begin_navigation(
            &request, location.clone(), location_title(&location),
        );
        // A touch-first new tab should open without summoning the keyboard.
        let expandable = self.toolbar.as_ref().is_some_and(|bar| bar.view.expandable());
        tab.omnibox.reset(active && focus_address && self.toolbar.is_some() && !expandable);
        request.url = match location.as_str() {
            "about:home" => engine::home_url(!expandable),
            "about:blank" => engine::data_url("<!doctype html><html><body></body></html>"),
            _ => location.clone(),
        };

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
            (self.output.notify)(UserEvent::Location(location.clone()));
        }
        let Some(viewport) = self.tab_viewport() else {
            // The root is already visible and can lay out an empty slot.
            // Keep the pending navigation without inventing a first viewport.
            self.tabs.get_mut(tab_id).unwrap().awaiting_layout = Some(request);
            return Ok(());
        };
        self.start_pending_page((tab_id, generation), viewport, request)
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
        if !active {
            page.visible(false);
            page.send(page::Command::Active(false));
        }
        let tab = self.tabs.get_mut(tab_id).expect("tab is owned by this sequence");
        tab.viewport = Some(viewport);
        tab.contents.attach_pending_page(generation, page)
            .map_err(|_| io::Error::other("navigation no longer pending"))?;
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
            page.visible(false);
            page.send(page::Command::Active(false));
        }
        if let Some(page) = self.tabs.active.contents.pending_page() {
            page.visible(false);
            page.send(page::Command::Active(false));
        }
    }
    fn activate(&mut self, id: u64) {
        let _trace = browser_tracing::span("browser", "Host.ActivateTab");
        if id == self.tabs.active.id {
            return;
        }
        if self.tabs.background.iter().any(|t| t.id == id) {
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
    fn new_background_tab(&mut self, request: loader::network::URLRequest) -> io::Result<()> {
        crate::normalize_address(&request.url)?;
        let id = self.tabs.add_background();
        self.navigate_tab(id, request, true, false)
    }

    fn reserve_auxiliary_navigation_target(
        &mut self,
        source: Document,
        lookup: browser::page::AuxiliaryNavigationTargetRequest,
    ) -> io::Result<bool> {
        use browser::page::NavigationTarget;
        use interaction::embedder::navigation::NavigationPolicy::*;
        let Some(mut metadata) = lookup.request.host else {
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
            match &lookup.request.target {
                NavigationTarget::Named(name) => self
                    .tabs
                    .ordered()
                    .into_iter()
                    .find(|tab| tab.contents.name == *name)
                    .map(|tab| tab.id),
                NavigationTarget::SelfFrame | NavigationTarget::Parent | NavigationTarget::Top => {
                    Some(source.0)
                }
                NavigationTarget::NewContext => None,
            }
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
                self.new_background_tab(blank)?;
                self.tabs.background.last().expect("new background tab").id
            } else {
                self.new_tab(blank, false)?;
                self.tabs.active.id
            };
            if !metadata.noopener {
                if let NavigationTarget::Named(name) = lookup.request.target {
                    let tab = if self.tabs.active.id == id {
                        &mut self.tabs.active
                    } else {
                        self.tabs
                            .background
                            .iter_mut()
                            .find(|tab| tab.id == id)
                            .unwrap()
                    };
                    tab.contents.name = name;
                }
            }
            id
        };
        metadata.auxiliary_target = Some(lookup.request_id);
        let tab = if self.tabs.active.id == tab_id {
            &mut self.tabs.active
        } else {
            self.tabs
                .background
                .iter_mut()
                .find(|tab| tab.id == tab_id)
                .expect("reserved browsing context exists")
        };
        tab.contents.navigation_host = Some(metadata.clone());
        self.auxiliary_navigation_targets.insert(
            lookup.request_id,
            AuxiliaryNavigationTarget {
                source,
                tab_id,
                host: metadata,
            },
        );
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
        self.navigation_preparations.remove(&id);
        self.auxiliary_navigation_targets
            .retain(|_, target| target.source.0 != id && target.tab_id != id);
        if let Some(document) = self
            .tabs
            .ordered()
            .into_iter()
            .find(|tab| tab.id == id)
            .and_then(|tab| tab.contents.primary_page())
            .map(|page| page.document)
        {
            self.input_surfaces.SurfaceRemoved(document);
        }
        if self.tabs.is_only(id) {
            (self.output.notify)(UserEvent::CloseWindow);
            return Ok(());
        }
        if self.tabs.close(id) {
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
    fn history_committed(&mut self, tab_id: u64, commit: web_contents::HistoryCommit) {
        let active = self.tabs.active.id == tab_id;
        let Some(tab) = self.tabs.get_mut(tab_id) else { return };
        if let Some(page) = tab.contents.primary_page() {
            page.send(page::Command::SessionHistoryState(commit.entry));
        }
        if commit.location_changed && tab.omnibox.location_changed() && active {
            self.address();
        }
        if active && commit.location_changed {
            (self.output.notify)(UserEvent::Location(self.tabs.active.contents.status.location.clone()));
        }
        self.refresh();
        self.scene();
    }

    fn cancel_pending_navigation(&mut self, tab_id: u64) -> bool {
        let cancelled_preparation = self.navigation_preparations.remove(&tab_id).is_some();
        self.discard_pending_navigation(tab_id) || cancelled_preparation
    }
    fn discard_pending_navigation(&mut self, tab_id: u64) -> bool {
        let Some(tab) = self.tabs.get_mut(tab_id) else { return false };
        let Some(generation) = tab.contents.pending_generation() else {
            return false;
        };
        if let Some(page) = tab.contents.pending_page() {
            page.send(page::Command::StopLoading);
        }
        tab.awaiting_layout = None;
        tab.contents.discard_pending_navigation(generation);
        if let Some(page) = tab.contents.primary_page() {
            page.send(page::Command::StopLoading);
        }
        tab.contents.status.loading = false;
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
                if self
                    .validation_overlay
                    .as_ref()
                    .is_some_and(|overlay| overlay.owner == document && overlay.control == control)
                {
                    if immediate {
                        self.dismiss_validation_message();
                    } else {
                        self.start_hiding_validation_message();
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
                let viewport = self.overlay_viewport();
                if let Some(overlay) = self
                    .validation_overlay
                    .as_mut()
                    .filter(|overlay| overlay.owner == document && overlay.control == control)
                {
                    overlay.anchor = anchor;
                    let mut patches = overlay.size.map_or_else(Vec::new, |size| {
                        chrome::validation_bubble_position(anchor, size, viewport)
                    });
                    if overlay.message != message {
                        patches.push(Patch::Text {
                            id: "main-message".into(),
                            value: String::from_utf16_lossy(&message),
                        });
                        overlay.message = message;
                    }
                    overlay.page.patches(patches);
                } else {
                    self.validation_generation += 1;
                    let html = chrome::validation_bubble_document(&message);
                    let page = self.make_page(
                        (u64::MAX - 1, self.validation_generation),
                        self.overlay_viewport(),
                        loader::network::URLRequest {
                            url: engine::data_url(&html),
                            ..Default::default()
                        },
                        "browser://validation-message".into(),
                        "Validation message".into(),
                        true,
                        true,
                    )?;
                    self.validation_overlay = Some(ValidationOverlay {
                        owner: document,
                        control,
                        anchor,
                        size: None,
                        hiding_deadline: None,
                        message,
                        page,
                    });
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
    fn start_hiding_validation_message(&mut self) {
        let height = self.overlay_viewport().height as f64 / self.viewport.scale;
        if let Some(overlay) = self.validation_overlay.as_mut() {
            if overlay.hiding_deadline.is_some() {
                return;
            }
            let bottom = overlay.size.is_some_and(|(_, bubble_height)| {
                height - overlay.anchor.y - overlay.anchor.height < bubble_height
            });
            overlay.page.patch(Patch::Attribute {
                id: "container".into(),
                name: "class".into(),
                value: Some(
                    if bottom {
                        "hiding bottom-arrow"
                    } else {
                        "hiding"
                    }
                    .into(),
                ),
            });
            // ValidationMessageClientImpl::HideValidationMessage's reset
            // timer equals the source #container.hiding opacity transition.
            overlay.hiding_deadline = Some(Instant::now() + Duration::from_micros(133_330));
        }
    }
    fn validation_bubble_size(&mut self, document: Document, size: (f64, f64)) {
        let viewport = self.overlay_viewport();
        if let Some(overlay) = self.validation_overlay.as_mut().filter(|overlay| {
            overlay.page.document == document && overlay.hiding_deadline.is_none()
        }) {
            overlay.size = Some(size);
            overlay
                .page
                .patches(chrome::validation_bubble_position(
                    overlay.anchor,
                    size,
                    viewport,
                ));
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
        let Menu { rows, width, x, row_height } = toolbar.view.menu(
            kind, &self.tabs, self.viewport.logical_width(),
        );
        self.popup_generation += 1;
        let page = self.make_page(
            (u64::MAX, self.popup_generation),
            self.overlay_viewport(),
            loader::network::URLRequest {
                url: engine::data_url(&chrome::popup_document(&rows, width, x, row_height)),
                ..Default::default()
            },
            "browser://popup".into(),
            match kind {
                MenuKind::Browser => "Browser menu",
                MenuKind::Tabs => "Tab menu",
                MenuKind::Site => "Site information",
            }.into(),
            true,
            true,
        )?;
        self.popup = Some(Popup {
            page,
            kind,
            x,
            width,
            height: rows.len() as f64 * f64::from(row_height) + 18.0,
            actions: rows.iter().map(|r| r.0.clone()).collect(),
            selected: None,
        });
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
        let resize = resize.for_page(viewport, self.tab_insets(viewport));
        let tab = &mut self.tabs.active;
        let contents = &tab.contents;
        for page in contents.primary_page().into_iter().chain(contents.pending_page()) {
            page.resize(resize);
        }
        tab.viewport = Some(resize.viewport);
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
        let pending: Vec<_> = std::iter::once(&mut self.tabs.active)
            .chain(&mut self.tabs.background)
            .filter_map(|tab| {
                let document = (tab.id, tab.contents.pending_generation()?);
                Some((document, tab.awaiting_layout.take()?))
            })
            .collect();
        for (document, request) in pending {
            if let Err(error) = self.start_pending_page(document, viewport, request) {
                (self.output.notify)(UserEvent::Message(error.to_string()));
            }
        }
    }

    fn resize_surfaces(&mut self, resize: ResizeRequest) {
        let viewport = resize.viewport;
        let previous_toolbar = self.viewport.widget();
        self.viewport = viewport;
        self.close_select_popup(Some(interaction::embedder::popup::PopupMenuClose::Cancel));
        // Keep the open browser menu and its input region anchored together.
        // The page owns the current selection and scroll position.
        if let (Some(toolbar), Some(popup)) = (&self.toolbar, &mut self.popup) {
            let (x, width) = toolbar.view.menu_bounds(popup.kind, viewport.logical_width());
            if (popup.x, popup.width) != (x, width) {
                popup.x = x;
                popup.width = width;
                popup.page.patch(Patch::Attribute {
                    id: "popup".into(),
                    name: "style".into(),
                    value: Some(format!("left:{x}px;width:{width}px")),
                });
            }
        }
        if let Some(popup) = &self.popup {
            popup.page.resize(resize.for_page(self.overlay_viewport(), self.overlay_insets()));
        }
        if let Some(toolbar) = &mut self.toolbar {
            if viewport.widget() != previous_toolbar {
                toolbar.content_geometry = None;
                toolbar.page.resize(resize.for_page(viewport.widget(), PageInsets {
                    safe_area: self.display.safe_area, ..Default::default()
                }));
            }
        } else {
            // Content-only windows have no parent layout.
            self.resize_tab(resize, self.overlay_viewport());
        }
        if let Some(overlay) = &self.validation_overlay {
            overlay.page.resize(resize.for_page(self.overlay_viewport(), self.overlay_insets()));
        }
        // Publish the new root immediately. Its next layout sizes the tab.
        self.scene();
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::BrowserMessage(message) => {
                if let Some(root) = &self.toolbar {
                    root.page.send(page::Command::BrowserHost(
                        chrome::browser_host::Input::Message(message),
                    ));
                }
                Ok(())
            }
            #[cfg(feature = "devtools-panel")]
            Command::DevToolsClient(html) => {
                self.devtools.set_client(html);
                Ok(())
            }
            #[cfg(feature = "devtools-panel")]
            Command::ToggleDevTools => {
                if self.panel_open() || self.popup.is_some() || self.select_popup.is_some() {
                    self.dismiss_popup();
                }
                if let Some(root) = &self.toolbar {
                    if let Err(error) = self.devtools.toggle(&self.cdp, &root.page) {
                        (self.output.notify)(UserEvent::Message(error.to_string()));
                    }
                }
                self.scene();
                Ok(())
            }
            Command::Page(request) => {
                #[cfg(feature = "devtools-panel")]
                if let crate::mount::Request::Close(id) = &request {
                    self.devtools.closed(*id);
                }
                if let Err(error) = self.page_request(request) {
                    (self.output.notify)(UserEvent::Message(error.to_string()));
                }
                Ok(())
            }
            #[cfg(feature = "cdp")]
            Command::ForTab(id, command) => {
                if id == self.tabs.active.id {
                    self.command(*command)
                } else {
                    Ok(())
                }
            }
            Command::Navigate(url) => self.navigate(
                loader::network::URLRequest {
                    url,
                    ..Default::default()
                },
                true,
                false,
            ),
            Command::Reload => self.reload(),
            Command::SystemBack => {
                if self.panel_open() || self.popup.is_some() || self.select_popup.is_some() {
                    self.dismiss_popup();
                    self.scene();
                } else if self.tabs.active.omnibox.focused {
                    self.cancel_edit();
                } else if let Some(action) = self.tabs.active.contents.controller.go_to_offset(-1) {
                    return self.apply_history_navigation(self.tabs.active.id, action);
                } else {
                    self.close(self.tabs.active.id)?;
                }
                Ok(())
            }
            Command::Back => self.history(-1),
            Command::Forward => self.history(1),
            Command::NewTab => self.new_tab(
                loader::network::URLRequest {
                    url: "about:home".into(),
                    ..Default::default()
                },
                true,
            ),
            Command::CloseActiveTab => {
                self.close(self.tabs.active.id)?;
                Ok(())
            }
            Command::CycleTab(delta) => {
                let tabs = self.tabs.ordered();
                let i = tabs
                    .iter()
                    .position(|t| t.id == self.tabs.active.id)
                    .unwrap();
                let id = tabs[(i as isize + delta).rem_euclid(tabs.len() as isize) as usize].id;
                self.activate(id);
                Ok(())
            }
            Command::FocusAddress => {
                self.focus_address();
                Ok(())
            }
            Command::SetVisible(visible) => {
                // WebContentsImpl::UpdateVisibilityAndNotifyPageAndView
                // (web_contents_impl.cc:5187). Retain each WebContents and
                // both committed and provisional widgets across suspension.
                if self.visible != visible {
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
                Ok(())
            }
            Command::SetActive(active) => {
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
                        if let Some(toolbar) = &self.toolbar {
                            toolbar.page.input(
                                InputEvent::Mouse(MouseEvent {
                                    r#type: MouseEventType::kLeave,
                                    position: Offset { x: -1., y: -1. },
                                    ..Default::default()
                                }),
                                Instant::now(),
                                1,
                            );
                        }
                    }
                    self.dismiss_popup();
                    self.dismiss_validation_message();
                    self.scene();
                }
                self.active_pages();
                self.scene();
                Ok(())
            }
            Command::Resize(resize) => {
                let _scope = browser_tracing::scope(browser_tracing::Context {
                    target_id: 1,
                    task_id: resize.trace_id(),
                    ..Default::default()
                });
                let started = Instant::now();
                browser_tracing::interval(
                    "resize",
                    "ResizeHostQueue",
                    resize.queued_at,
                    started,
                    &[("samples", resize.samples as f64)],
                );
                let mut trace = browser_tracing::span("resize", "Host.Resize");
                let viewport = resize.viewport;
                trace.set("samples", resize.samples as f64);
                trace.set("width", viewport.width as f64);
                trace.set("height", viewport.height as f64);
                trace.set("device_scale", viewport.scale);
                if root_resize_changes_visual_properties(self.viewport, viewport) {
                    self.resize_surfaces(resize);
                    trace.set("accepted", 1.0);
                } else {
                    trace.set("accepted", 0.0);
                    trace.set(
                        "duplicate",
                        (viewport.valid() && viewport == self.viewport) as u8 as f64,
                    );
                }
                Ok(())
            }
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
                Ok(())
            }
            Command::ViewportInsetBottom(px) => {
                self.viewport_inset_bottom = px;
                self.sync_tab_geometry();
                if self.viewport.toolbar_at_bottom {
                    self.scene();
                }
                Ok(())
            }
            Command::DisplayChanged(next) => {
                let previous = self.display.screen;
                let insets_changed = self.display.safe_area != next.safe_area;
                self.display = next;
                if previous.display_id != next.screen.display_id ||
                    previous.refresh_rate_millihertz != next.screen.refresh_rate_millihertz {
                    self.source.update_display(next.screen);
                }
                // Screen characteristics are global. Local viewport geometry
                // follows the active slot, including the provisional Page.
                let resize = ResizeRequest::new(self.viewport, Instant::now());
                if let Some(toolbar) = &self.toolbar {
                    toolbar.page.send(page::Command::ScreenInfo(next.screen));
                    if insets_changed {
                        toolbar.page.resize(resize.for_page(self.viewport.widget(), PageInsets {
                            safe_area: next.safe_area, ..Default::default()
                        }));
                    }
                }
                for tab in self.tabs.ordered() {
                    for page in tab.contents.primary_page().into_iter().chain(tab.contents.pending_page()) {
                        page.send(page::Command::ScreenInfo(next.screen));
                    }
                }
                for page in [
                    self.popup.as_ref().map(|popup| &popup.page),
                    self.select_popup.as_ref().map(|popup| &popup.page),
                    self.validation_overlay.as_ref().map(|overlay| &overlay.page),
                ].into_iter().flatten() {
                    page.send(page::Command::ScreenInfo(next.screen));
                    if insets_changed {
                        page.resize(resize.for_page(self.overlay_viewport(), self.overlay_insets()));
                    }
                }
                if insets_changed {
                    self.sync_tab_geometry();
                    if self.viewport.toolbar_at_bottom {
                        self.scene();
                    }
                }
                Ok(())
            }
            Command::Redraw => {
                // Exposing or replacing the native surface does not change
                // the browser scene. Its existing child surfaces are reusable.
                let _ = self.frames.send(window_runtime::Command::Display(
                    display::Message::Redraw,
                ));
                Ok(())
            }
            #[cfg(feature = "cdp")]
            Command::Pick(picker) => {
                if let Some(old) = self.picker.upgrade() {
                    old.input(crate::inspection::dom::Pick::Cancel);
                }
                self.picker = picker;
                Ok(())
            }
            #[cfg(feature = "cdp")]
            Command::Highlight(highlight) => {
                if let Some(root) = &self.toolbar {
                    // The workspace starts at the page viewport. Keep the
                    // overlay out of content layout, hit testing and script.
                    let style = highlight.map_or_else(|| "display:none".into(), |h| {
                        let [x,y,x2,y2,_,_,x4,y4] = h.quad;
                        let [r,g,b,a] = h.rgba;
                        let width = (x2-x).hypot(y2-y).max(0.01);
                        let height = (x4-x).hypot(y4-y).max(0.01);
                        format!("position:absolute;pointer-events:none;z-index:1;left:{x}px;top:{y}px;width:{width}px;height:{height}px;background:rgba({r},{g},{b},{});transform-origin:0 0;transform:matrix({},{},{},{},0,0)",
                            a as f32 / 255.,(x2-x)/width,(y2-y)/width,(x4-x)/height,(y4-y)/height)
                    });
                    root.page.patch(Patch::Attribute {
                        id: "inspector-highlight".into(),
                        name: "style".into(),
                        value: Some(style),
                    });
                }
                Ok(())
            }
            #[cfg(feature = "cdp")]
            Command::Inspect { command, reply } => {
                if let Some(page) = self.tabs.active.contents.primary_page() {
                    page.send(page::Command::Inspect { command, reply });
                } else {
                    let _ = reply.send(Err("No active Page".into()));
                }
                Ok(())
            }
            Command::EvaluateInAllFrames { source, reply } => {
                if let Some(page) = self.tabs.active.contents.primary_page() {
                    page.send(page::Command::EvaluateInAllFrames { source, reply });
                } else {
                    let _ = reply.send(Err("No active Page".into()));
                }
                Ok(())
            }
            #[cfg(feature = "cdp")]
            Command::SetFileInputFiles { request, reply } => {
                if let Some(page) = self.tabs.active.contents.primary_page() {
                    page.send(page::Command::SetFileInputFiles { request, reply });
                } else {
                    let _ = reply.send(Err("No active Page".into()));
                }
                Ok(())
            }
            Command::CopyOutput {
                expected_viewport,
                target,
                reply,
            } => {
                let pages: Vec<&Handle> = match target {
                    engine::CopyOutputTarget::Page => {
                        self.tabs.active.contents.primary_page().into_iter().collect()
                    }
                    engine::CopyOutputTarget::Toolbar => {
                        let Some(root) = &self.toolbar else {
                            let _ = reply.send(Err("no toolbar in this window".into()));
                            return Ok(());
                        };
                        vec![&root.page]
                    }
                    engine::CopyOutputTarget::Root => self.toolbar.iter()
                        .map(|root| &root.page)
                        .chain(self.child_views().into_iter().flatten())
                        .chain(self.mounted.values().filter(|m| m.layout.is_some()).map(|m| &m.page))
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
            Command::TargetDrag(target) => {
                let hit = self.input_surface_at(Offset {
                    x: target.position.0.into(),
                    y: target.position.1.into(),
                });
                self.target_drag(target, hit);
                Ok(())
            }
            Command::Input(input) => self.input(input, Instant::now(), 1),
            Command::TouchArbitrationChanged(change) => {
                if let Some(route) = self.input_surfaces.TouchArbitrationChanged(change) {
                    if let Some(page) = self.input_surface(route.document) {
                        page.touch_arbitration_changed(change);
                    }
                }
                Ok(())
            }
            Command::Wheel(sample) => {
                let (delta_x, delta_y) = (sample.delta.x, sample.delta.y);
                // MouseWheelPhaseHandler's accepted sample is the common
                // native/replay boundary.  Timestamp it with the platform
                // observation rather than this owner-task dequeue so the
                // frame-aligned queue and eventual presentation retain one
                // input identity across threads.
                let input_id = browser_tracing::instant_id(sample.observed_at);
                let _input_scope = browser_tracing::enabled().then(|| {
                    browser_tracing::scope(browser_tracing::Context {
                        target_id: 1,
                        input_id,
                        ..Default::default()
                    })
                });
                browser_tracing::instant_at(
                    "input",
                    "WheelSample",
                    sample.observed_at,
                    &[
                        ("delta_x", delta_x),
                        ("delta_y", delta_y),
                        (
                            "phase",
                            sample
                                .native
                                .as_ref()
                                .map_or(0.0, |event| event.phase as f64),
                        ),
                        (
                            "momentum_phase",
                            sample
                                .native
                                .as_ref()
                                .map_or(0.0, |event| event.momentum_phase as f64),
                        ),
                        ("position_x", sample.position.x),
                        ("position_y", sample.position.y),
                        ("scale_factor", sample.scale),
                        (
                            "precise",
                            sample.precise
                                as u8 as f64,
                        ),
                    ],
                );
                browser_tracing::instant(
                    "input",
                    "WheelDispatched",
                    &[
                        ("delta_x", delta_x),
                        ("delta_y", delta_y),
                        (
                            "phase",
                            sample
                                .native
                                .as_ref()
                                .map_or(0.0, |event| event.phase as f64),
                        ),
                        (
                            "momentum_phase",
                            sample
                                .native
                                .as_ref()
                                .map_or(0.0, |event| event.momentum_phase as f64),
                        ),
                    ],
                );
                let queued_at = sample.observed_at;
                for input in self.wheel_input.accept_wheel_sample(sample, Instant::now()) {
                    self.input(input, queued_at, 1)?;
                }
                Ok(())
            }
            Command::QueuedInput {
                input,
                queued_at,
                samples,
            } => self.input(input, queued_at, samples),
            Command::BeginFrame(frame) => {
                self.source.dispatch_queued(frame);
                Ok(())
            }
            Command::Wake(_) | Command::Stop => Ok(()),
        }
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
        let page = match self.make_page(
            (u64::MAX - 2, self.select_popup_generation),
            self.overlay_viewport(),
            loader::network::URLRequest {
                url: engine::data_url(&chrome::select_popup_document(request, &layout)),
                ..Default::default()
            },
            "browser://select-popup".into(),
            "Select menu".into(),
            true,
            true,
        ) {
            Ok(page) => page,
            Err(error) => {
                self.send_popup_close(owner, request.document, request.select, PopupMenuClose::Cancel);
                return Err(error);
            }
        };
        let options: Vec<(i32, bool)> = request
            .items
            .iter()
            .filter(|item| item.item_type == interaction::embedder::popup::PopupMenuItemType::Option)
            .map(|item| (item.list_index, !item.disabled))
            .collect();
        let highlighted = options
            .iter()
            .position(|(index, enabled)| *enabled && *index == request.selected_index);
        if let Some(i) = highlighted {
            page.patch(Patch::Focus {
                id: chrome::select_popup_option_id(options[i].0),
            });
        }
        self.select_popup = Some(SelectPopup {
            owner,
            document: request.document,
            select: request.select,
            page,
            x: layout.x,
            y: layout.y,
            width: layout.width,
            height: layout.height,
            options,
            highlighted,
            pressed: false,
        });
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
        let page = self
            .tabs
            .ordered()
            .into_iter()
            .find_map(|tab| tab.contents.primary_page().filter(|page| page.document == owner));
        if let Some(page) = page {
            page.send(page::Command::PopupMenuDidClose {
                document,
                select,
                close,
            });
        }
    }
    /// listPicker's keyboard handling in the popup (ListPicker
    /// _handleKeyDown): move the highlight over the selectable options,
    /// accept it with Enter / Tab / F4 / Alt+Arrow, cancel with Escape.
    fn select_popup_key(&mut self, key: &str, alt: bool) {
        use interaction::embedder::popup::PopupMenuClose;
        let close = {
            let Some(popup) = self.select_popup.as_ref() else {
                return;
            };
            let accept = popup.highlighted.map_or(PopupMenuClose::Cancel, |i| {
                PopupMenuClose::SetValue {
                    list_index: popup.options[i].0,
                    is_keyboard_event: true,
                }
            });
            match key {
                "Escape" => Some(PopupMenuClose::Cancel),
                "Enter" | "Tab" | "F4" => Some(accept),
                "ArrowUp" | "ArrowDown" if alt => Some(accept),
                _ => None,
            }
        };
        if let Some(close) = close {
            self.close_select_popup(Some(close));
            return;
        }
        let Some(popup) = self.select_popup.as_mut() else {
            return;
        };
        let enabled: Vec<usize> = popup
            .options
            .iter()
            .enumerate()
            .filter(|(_, (_, enabled))| *enabled)
            .map(|(i, _)| i)
            .collect();
        if enabled.is_empty() {
            return;
        }
        let current = popup
            .highlighted
            .and_then(|i| enabled.iter().position(|&e| e == i));
        let page_step = 10usize;
        let next = match (key, current) {
            ("ArrowDown", Some(c)) => Some((c + 1).min(enabled.len() - 1)),
            ("ArrowUp", Some(c)) => Some(c.saturating_sub(1)),
            ("ArrowDown" | "ArrowUp" | "Home", None) | ("Home", Some(_)) => Some(0),
            ("End", _) => Some(enabled.len() - 1),
            ("PageDown", c) => Some(c.map_or(0, |c| (c + page_step).min(enabled.len() - 1))),
            ("PageUp", c) => Some(c.map_or(0, |c| c.saturating_sub(page_step))),
            _ => None,
        };
        if let Some(next) = next {
            let i = enabled[next];
            popup.highlighted = Some(i);
            popup.page.patch(Patch::Focus {
                id: chrome::select_popup_option_id(popup.options[i].0),
            });
        }
    }
    /// The popup Page's rect in window CSS pixels.
    fn select_popup_contains(&self, point: Offset) -> bool {
        self.select_popup.as_ref().is_some_and(|popup| {
            point.x >= popup.x
                && point.x < popup.x + popup.width
                && point.y >= self.viewport.content_top_dip() + popup.y
                && point.y < self.viewport.content_top_dip() + popup.y + popup.height
        })
    }
    fn content_origin(&self) -> Offset {
        self.toolbar
            .as_ref()
            .and_then(|root| root.content_geometry)
            .map_or_else(|| self.overlay_origin(), |geometry| geometry.origin)
    }

    fn overlay_origin(&self) -> Offset {
        Offset {
            x: 0.,
            y: self.viewport.content_top_dip(),
        }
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
                self.overlay_origin()
            },
        })
    }

    // InputRouterImpl stays inactive for the replacement while the visible
    // pixels still belong to the old widget. Browser controls remain live.
    fn interactive_content(&self) -> Option<&Handle> {
        let page = self.tabs.active.contents.primary_page()?;
        let holding = self.toolbar.as_ref().and_then(|root| root.paint_holding);
        (!holding.is_some_and(|(target, _)| target == page.document)).then_some(page)
    }

    fn popup_route(&self, point: Offset) -> Option<SurfaceRoute> {
        let content_origin = self.overlay_origin();
        if self.select_popup_contains(point) {
            if let Some(popup) = &self.select_popup {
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
                || root.bindings[0].map(|(doc, _)| doc) != Some(route.document)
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
        use input_surface_routing::{TranslateGesture, TranslatePointer, TranslateTouch};
        let (route, initial) = match &input {
            InputEvent::Wheel(event) => (self.input_surfaces.Wheel(event, hit), None),
            InputEvent::Pointer(event) => (self.input_surfaces.Pointer(event, hit), None),
            InputEvent::Touch(event) => self.input_surfaces.Touch(event, hit),
            InputEvent::Gesture(event) => (self.input_surfaces.Gesture(event, hit), None),
            _ => unreachable!(),
        };
        let Some(route) = route else {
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
        if pressed {
            let popup = self.popup.as_ref().map(|popup| popup.page.document);
            if popup != Some(route.document) {
                let mut scene_changed = false;
                if let Some(document) = popup {
                    self.input_surfaces.SurfaceRemoved(document);
                    self.dismiss_popup();
                    scene_changed = true;
                }
                if route.document != TOOLBAR {
                    self.focus_contents();
                }
                if scene_changed {
                    self.scene();
                }
            }
        }
        // Full-window content shares the platform coordinate space. Move
        // its packet untouched, including all coalesced and predicted samples.
        if route.origin != Offset::default() {
            match &mut input {
                InputEvent::Wheel(event) => {
                    event.position.x -= route.origin.x;
                    event.position.y -= route.origin.y;
                }
                InputEvent::Pointer(event) => TranslatePointer(event, route.origin),
                InputEvent::Touch(event) => TranslateTouch(event, route.origin),
                InputEvent::Gesture(event) => TranslateGesture(event, route.origin),
                _ => unreachable!(),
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

    fn send_target_drag(
        &self,
        route: SurfaceRoute,
        target: platform::host::drag::Target,
        action: interaction::mutation::DragTargetAction,
    ) {
        let mut target = target.for_request();
        target.position.0 -= route.origin.x as f32;
        target.position.1 -= route.origin.y as f32;
        if let Some(page) = self.input_surface(route.document) {
            page.send(page::Command::SystemDragTarget { target, action });
        } else {
            target
                .operation
                .store(0, std::sync::atomic::Ordering::Release);
        }
    }
    fn target_drag(&mut self, target: platform::host::drag::Target, hit: Option<SurfaceRoute>) {
        use interaction::mutation::DragTargetAction as A;
        use platform::host::drag::Phase as P;
        if target.phase == P::Enter {
            if let Some(old) = self.target_drag.take() {
                if let Some(route) = old.route {
                    self.send_target_drag(route, old.last, A::Leave);
                }
            }
            let Some(data) = target.data.clone() else {
                target
                    .operation
                    .store(0, std::sync::atomic::Ordering::Release);
                return;
            };
            self.target_drag = Some(NativeDropRoute {
                data,
                route: None,
                last: target.clone(),
            });
        }
        let Some(mut session) = self.target_drag.take() else {
            target
                .operation
                .store(0, std::sync::atomic::Ordering::Release);
            return;
        };
        if target.phase == P::Leave {
            if let Some(route) = session.route {
                self.send_target_drag(route, target, A::Leave);
            }
            return;
        }
        if session.route != hit {
            if let Some(route) = session.route {
                self.send_target_drag(route, target.clone(), A::Leave);
            }
            if let Some(route) = hit {
                self.send_target_drag(
                    route,
                    target.clone(),
                    A::Enter {
                        data: session.data.clone(),
                        source_operations: target.source_operations,
                    },
                );
            }
            session.route = hit;
        } else if target.phase == P::Over {
            if let Some(route) = hit {
                self.send_target_drag(
                    route,
                    target.clone(),
                    A::Update {
                        source_operations: target.source_operations,
                    },
                );
            }
        }
        if target.phase == P::Drop {
            if let Some(route) = hit {
                let operation = match target.operation.load(std::sync::atomic::Ordering::Acquire) {
                    1 => interaction::mutation::DragOperation::Copy,
                    2 => interaction::mutation::DragOperation::Link,
                    16 => {
                        interaction::mutation::DragOperation::Move
                    }
                    _ => interaction::mutation::DragOperation::None,
                };
                self.send_target_drag(route, target, A::Drop { operation });
            }
        } else {
            session.last = target;
            self.target_drag = Some(session);
        }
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

    fn input(&mut self, mut input: InputEvent, queued_at: Instant, samples: usize) -> io::Result<()> {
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
        #[cfg(feature = "cdp")]
        if let Some(picker) = self.picker.upgrade() {
            use crate::inspection::dom::Pick;
            match &input {
                InputEvent::Key(key) if key.key == "Escape" => {
                    picker.input(Pick::Cancel);
                    return Ok(());
                }
                InputEvent::Mouse(e) => {
                    let content = hit.filter(|route| self.interactive_content().is_some_and(|p| p.document == route.document));
                    if let Some(route) = content {
                        let x = e.position.x - route.origin.x;
                        let y = e.position.y - route.origin.y;
                        // Take the release as well, so no part of the click reaches the page.
                        picker.input(if e.r#type == MouseEventType::kUp { Pick::Select(x,y) } else { Pick::Hover(x,y) });
                        return Ok(());
                    }
                    picker.input(Pick::Leave);
                }
                _ => {}
            }
        }
        #[cfg(feature = "devtools-panel")]
        if let InputEvent::Key(key) = &input {
            if key.r#type == KeyEventType::kDown && key.key == "F12" {
                if !key.repeat {
                    self.command(Command::ToggleDevTools)?;
                }
                return Ok(());
            }
        }
        if matches!(&input, InputEvent::Mouse(e) if e.r#type == MouseEventType::kDown) {
            let focus = hit.and_then(|route| crate::PageId::from_document(route.document));
            if self.mounted_focus != focus {
                self.mounted_focus = focus;
                self.set_active_pages();
            }
        }
        if matches!(&input, InputEvent::Key(_) | InputEvent::TextInput(_) | InputEvent::Composition(_)) {
            if let Some(entry) = self.mounted_focus.and_then(|id| self.mounted.get(&id)) {
                entry.page.input(input, queued_at, samples);
                return Ok(());
            }
        }
        if self.panel_open() && matches!(&input, InputEvent::Key(_) | InputEvent::TextInput(_) | InputEvent::Composition(_)) {
            if matches!(&input, InputEvent::Key(e) if e.r#type == KeyEventType::kDown && e.key == "Escape") {
                self.dismiss_popup();
                self.scene();
            } else if let Some(root) = &self.toolbar {
                root.page.input(input, queued_at, samples);
            }
            return Ok(());
        }
        if self.select_popup.is_some() {
            match &mut input {
                // WebFrameWidgetImpl::HandleKeyEvent / HandleCharEvent
                // (web_frame_widget_impl.cc:1075-1086,1431-1435): while a
                // popup is open it processes the keys, not the page; the
                // list picker handles them (select_popup_key).
                InputEvent::Key(e) => {
                    if e.r#type == KeyEventType::kDown {
                        let key = e.key.clone();
                        let alt = e.modifiers.alt;
                        self.select_popup_key(&key, alt);
                    }
                    return Ok(());
                }
                InputEvent::Composition(_) | InputEvent::TextInput(_) => return Ok(()),
                InputEvent::Mouse(e) => {
                    // The popup widget takes the pointer over it, and a
                    // press that started in it until its release.
                    let inside = self.select_popup_contains(e.position);
                    let pressed_in_popup =
                        self.select_popup.as_ref().is_some_and(|popup| popup.pressed);
                    let to_popup = match e.r#type {
                        MouseEventType::kDown => inside,
                        MouseEventType::kUp => pressed_in_popup,
                        _ => pressed_in_popup || (inside && e.buttons == 0),
                    };
                    if to_popup {
                        if let Some(popup) = self.select_popup.as_mut() {
                            match e.r#type {
                                MouseEventType::kDown => popup.pressed = true,
                                MouseEventType::kUp => popup.pressed = false,
                                _ => {}
                            }
                            e.position.y -= self.viewport.content_top_dip();
                            popup.page.input(input, queued_at, samples);
                        }
                        return Ok(());
                    }
                    // A press outside the popup and outside its owner Page
                    // (the browser UI) cancels it; a press on the owner Page
                    // reaches that Page's widget, which cancels it.
                    let owner_press = e.r#type == MouseEventType::kDown
                        && hit.is_some_and(|route| route.document != TOOLBAR);
                    if e.r#type == MouseEventType::kDown && !owner_press {
                        self.close_select_popup(Some(
                            interaction::embedder::popup::PopupMenuClose::Cancel,
                        ));
                    }
                }
                _ => {}
            }
        }
        if let InputEvent::Key(key) = &input {
            let current = self
                .popup
                .as_ref()
                .map(|popup| popup.page.document)
                .or_else(|| {
                    if self.tabs.active.omnibox.focused {
                        Some(TOOLBAR)
                    } else {
                        self.interactive_content().map(|page| page.document)
                    }
                });
            let Some(target) = self.input_surfaces.Keyboard(key, current) else {
                return Ok(());
            };
            if Some(target) != current {
                let origin = self.input_surface(target).or_else(|| {
                    self.tabs
                        .background
                        .iter()
                        .find_map(|tab| tab.contents.primary_page().filter(|page| page.document == target))
                });
                if let Some(origin) = origin {
                    origin.input(input, queued_at, samples);
                }
                return Ok(());
            }
        }
        if let InputEvent::Mouse(event) = &mut input {
            let captured = self.input_surfaces.CapturedMouseTarget(event);
            if event.r#type == MouseEventType::kDown {
                if let Some(route) = captured.or(hit) {
                    self.input_surfaces
                        .MouseDownTarget(route, event.buttons | event.button.ButtonsMask());
                }
            }
            if let Some(route) = captured {
                if self.input_surface(route.document).is_some() {
                    event.position.x -= route.origin.x;
                    event.position.y -= route.origin.y;
                    self.input_surface(route.document)
                        .unwrap()
                        .input(input, queued_at, samples);
                } else {
                    self.input_surfaces.SurfaceRemoved(route.document);
                }
                return Ok(());
            }
        }
        if let Some(popup) = &mut self.popup {
            if let InputEvent::Key(e) = &input {
                if e.r#type == KeyEventType::kDown {
                    if e.key == "Escape" {
                        self.dismiss_popup();
                        self.scene();
                        return Ok(());
                    }
                    if matches!(e.key.as_str(), "ArrowDown" | "ArrowUp" | "Tab")
                        && !popup.actions.is_empty()
                    {
                        let reverse = e.key == "ArrowUp" || (e.key == "Tab" && e.modifiers.shift);
                        let n = popup.actions.len();
                        let i = popup.selected.map_or(if reverse { n - 1 } else { 0 }, |i| {
                            if reverse {
                                (i + n - 1) % n
                            } else {
                                (i + 1) % n
                            }
                        });
                        popup.selected = Some(i);
                        popup.page.patch(Patch::Focus {
                            id: popup.actions[i].clone(),
                        });
                        return Ok(());
                    }
                    if e.key == "Enter" {
                        if let Some(i) = popup.selected {
                            let action = popup.actions[i].clone();
                            self.dismiss_popup();
                            self.scene();
                            return self.action(&action);
                        }
                    }
                }
            }
            // Popups are independent Page domains. Keyboard and IME input
            // belongs to the active popup before toolbar/content selection;
            // neither Page can synchronously dispatch into the other.
            if matches!(
                &input,
                InputEvent::Key(_) | InputEvent::Composition(_) | InputEvent::TextInput(_)
            ) {
                popup.page.input(input, queued_at, samples);
                return Ok(());
            }
            if let InputEvent::Mouse(e) = &mut input {
                if popup.contains(e.position, self.viewport) {
                    e.position.y -= self.viewport.content_top_dip();
                    popup.page.input(input, queued_at, samples);
                    return Ok(());
                }
                if e.r#type == MouseEventType::kDown {
                    self.dismiss_popup();
                    self.scene();
                }
            }
        }
        if matches!(
            &input,
            InputEvent::Pointer(_)
                | InputEvent::Touch(_)
                | InputEvent::Gesture(_)
                | InputEvent::Wheel(_)
        ) {
            self.route_typed_surface_input(input, queued_at, samples, hit);
            return Ok(());
        }
        if let (Some(route), InputEvent::Mouse(event)) = (hit, &mut input) {
            if route.document.0 == crate::mount::MOUNTED {
                event.position.x -= route.origin.x;
                event.position.y -= route.origin.y;
                if let Some(page) = self.input_surface(route.document) {
                    page.input(input, queued_at, samples);
                }
                return Ok(());
            }
        }
        let toolbar = match &mut input {
            InputEvent::Mouse(e) => {
                let toolbar = if e.r#type == MouseEventType::kLeave {
                    self.in_toolbar
                } else {
                    let Some(route) = hit else { return Ok(()) };
                    route.document == TOOLBAR
                };
                // A toolbar hit alone doesn't transfer keyboard focus. The
                // toolbar Page reports focus after resolving the actual control.
                if e.r#type == MouseEventType::kDown && !toolbar {
                    self.focus_contents();
                }
                if self.in_toolbar != toolbar {
                    let leave = InputEvent::Mouse(MouseEvent {
                        r#type: MouseEventType::kLeave,
                        position: Offset { x: -1.0, y: -1.0 },
                        buttons: e.buttons,
                        ..Default::default()
                    });
                    if toolbar {
                        if let Some(p) = self.tabs.active.contents.primary_page() {
                            p.input(leave, queued_at, 1);
                        }
                    } else {
                        if let Some(toolbar) = &self.toolbar {
                            toolbar.page.input(leave, queued_at, 1);
                        }
                    }
                }
                self.in_toolbar = toolbar;
                if !toolbar {
                    let origin = hit.map_or_else(|| self.content_origin(), |route| route.origin);
                    e.position.x -= origin.x;
                    e.position.y -= origin.y;
                }
                toolbar
            }
            _ => self.tabs.active.omnibox.focused,
        };
        if toolbar {
            if let Some(toolbar) = &self.toolbar {
                toolbar.page.input(input, queued_at, samples);
            }
        } else if let Some(page) = self.interactive_content() {
            page.input(input, queued_at, samples);
        }
        Ok(())
    }
    fn event(&mut self, document: Document, event: Event) -> io::Result<()> {
        if let Event::TopFixedColor(color) = event {
            if let Some(chrome) = &mut self.toolbar {
                if let Some(color) = color {
                    chrome.top_colors.insert(document, color);
                } else {
                    chrome.top_colors.remove(&document);
                }
                if chrome.bindings[0].is_some_and(|(doc, _)| doc == document) {
                    chrome.page.visual_patch(BrowserView::top_inset(color));
                }
            }
            return Ok(());
        }
        if let Event::Selection(handles) = event {
            let page = self.input_surface(document).or_else(|| {
                self.tabs.get(document.0)?.contents.primary_page()
                    .filter(|page| page.document == document)
            });
            if let Some(page) = page {
                page.selection.update(handles);
            }
            return Ok(());
        }
        if let Event::SurfaceChanged(update) = event {
            if let SurfaceUpdate::Evicted(_) = update {
                if let Some(entry) = crate::PageId::from_document(document).and_then(|id| self.mounted.get(&id)) {
                    entry.page.surface_evicted();
                }
                if let Some(page) = self.tabs.get(document.0)
                    .and_then(|tab| tab.contents.primary_page())
                    .filter(|page| page.document == document)
                {
                    page.surface_evicted();
                }
            }
            if let Some(chrome) = &mut self.toolbar {
                match update {
                    SurfaceUpdate::Available(surface) => {
                        chrome.surfaces.insert(document, surface);
                    }
                    SurfaceUpdate::Evicted(surface) => {
                        if chrome.surfaces.get(&document) != Some(&surface) {
                            return Ok(());
                        }
                        chrome.surfaces.remove(&document);
                    }
                    SurfaceUpdate::Thumbnail(thumbnail) => {
                        if !self.tabs.get(document.0).is_some_and(|tab| {
                            tab.contents.primary_page().is_some_and(|p| p.document == document)
                        }) {
                            return Ok(());
                        }
                        chrome.thumbnails.insert(document, thumbnail);
                        if chrome.menu != Some(MenuKind::Tabs) {
                            return Ok(());
                        }
                    }
                }
                self.scene();
            }
            return Ok(());
        }
        if let Some(id) = crate::PageId::from_document(document) {
            if let Some(mount) = self.mounted.get(&id) {
                match event {
                    Event::ControlActivated { target: Some(id) } => (mount.action)(&id),
                    Event::Feedback { mut caret, text_input } if self.mounted_focus == Some(id) => {
                        if let (Some(rect),Some(layout)) = (&mut caret,mount.layout) {
                            rect.x += layout.geometry.origin.x;
                            rect.y += layout.geometry.origin.y;
                        }
                        self.text_input_owner = text_input.as_ref().map(|_| document);
                        (self.output.notify)(UserEvent::TextInputChanged { caret, state: text_input });
                    }
                    Event::CursorChanged(cursor) => (self.output.notify)(UserEvent::CursorChanged(cursor)),
                    Event::Error(error) => (self.output.notify)(UserEvent::Message(error.json().to_string())),
                    _ => {}
                }
            }
            return Ok(());
        }
        if let Event::NavigationPrepared { token } = event {
            return self.continue_prepared_navigation(document, Some(token));
        }
        if matches!(&event, Event::Error(error) if error.terminal) {
            // A terminal producer may fail before running the save task. The
            // host still owns the continuation and can replace that producer.
            self.continue_prepared_navigation(document, None)?;
        }
        if let Event::HistoryStateUpdated(item) = event {
            if let Some(tab) = self.tabs.get_mut(document.0) {
                tab.contents.controller.update_history_state(item);
            }
            return Ok(());
        }
        // A content Page's select popup widget (WebViewImpl::OpenPagePopup /
        // ClosePagePopup) and the popup Page's own events.
        if let Event::OpenPopupMenu(request) = &event {
            return self.open_select_popup(document, request);
        }
        if let Event::ClosePopupMenu {
            document: owner_document,
            select,
        } = &event
        {
            if self.select_popup.as_ref().is_some_and(|popup| {
                popup.owner == document
                    && popup.document == *owner_document
                    && popup.select == *select
            }) {
                self.close_select_popup(None);
            }
            return Ok(());
        }
        if self
            .select_popup
            .as_ref()
            .is_some_and(|popup| popup.page.document == document)
        {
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
                    (self.output.notify)(UserEvent::PageError(error.clone()));
                    if error.terminal {
                        self.close_select_popup(Some(PopupMenuClose::Cancel));
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        let tab_id = document.0;
        if self.tabs.get(tab_id).and_then(|tab| tab.contents.pending_generation()) == Some(document.1) {
            match &event {
                Event::HistoryCommitted { item, .. } => {
                    let active = self.tabs.active.id == tab_id;
                    let tab = self.tabs.get_mut(tab_id).expect("pending tab");
                    // ContentFaviconDriver::DidFinishNavigation. A pending or
                    // cancelled navigation keeps the previous entry's icon.
                    tab.favicon = None;
                    let allow_holding = active && tab.contents.can_hold_previous_paint(&item.url);
                    if let Some(previous) = tab.contents.commit_pending_navigation(document.1) {
                        if let Some(root) = self.toolbar.as_mut().filter(|_| active) {
                            root.commit_navigation(previous.document, document, allow_holding);
                        }
                        self.input_surfaces.SurfaceRemoved(previous.document);
                        self.auxiliary_navigation_targets
                            .retain(|_, target| target.source != previous.document);
                    }
                    if active {
                        self.set_active_pages();
                    } else if let Some(page) = tab.contents.primary_page() {
                        page.send(page::Command::Active(false));
                    }
                }
                Event::Error(error) => {
                    (self.output.notify)(UserEvent::PageError(error.clone()));
                    if error.terminal {
                        self.discard_pending_navigation(tab_id);
                    }
                    return Ok(());
                }
                Event::Status { loading: false, .. } => {
                    self.discard_pending_navigation(tab_id);
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }
        if let Event::ValidationMessageVisibility(visibility) = &event {
            // Preserve the detach/hide notification even when a replacement
            // document already owns the active tab. Identity remains explicit.
            let event = visibility;
            // Shared native/headless semantic accessibility ingress. A
            // platform AX tree can consume this same immutable alert;
            // keep it observable even when that tree is unavailable.
            eprintln!(
                "rechrom-accessibility-event {}",
                serde_json::json!({
                    "kind": "validation-message-visibility",
                    "role": "alert",
                    "tab_id": document.0,
                    "document_generation": document.1,
                    "sequence": event.sequence,
                    "control": event.control,
                    "visible": event.visible,
                    "message": String::from_utf16_lossy(&event.message),
                })
            );
            return Ok(());
        }

        if let Event::ValidationBubbleSize { width, height } = &event {
            self.validation_bubble_size(document, (*width, *height));
            return Ok(());
        }

        if let Event::TouchDisposition {
            unique_touch_event_id,
            consumed,
        } = event
        {
            if consumed {
                self.input_surfaces
                    .HandledTouchStartOrFirstTouchMove(document, unique_touch_event_id);
            }
            return Ok(());
        }
        if let Event::Error(error) = event {
            // Deliver even a late error from a replaced/closed generation. It
            // remains useful to automation, but cannot mutate the new Page.
            (self.output.notify)(UserEvent::PageError(error.clone()));
            if error.terminal {
                if self.text_input_owner == Some(document) {
                    self.clear_text_input();
                }
                if document == TOOLBAR {
                    self.input_regions = Default::default();
                }
                self.auxiliary_navigation_targets
                    .retain(|_, target| target.source != document);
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
                let tab = if self
                    .tabs
                    .active.contents.primary_page()
                    .is_some_and(|p| p.document == document)
                {
                    Some(&mut self.tabs.active)
                } else {
                    self.tabs
                        .background
                        .iter_mut()
                        .find(|t| t.contents.primary_page().is_some_and(|p| p.document == document))
                };
                if let Some(tab) = tab {
                    tab.contents.status.loading = false;
                    tab.favicon = None;
                    tab.contents.status.title = "Page error".into();
                    self.refresh();
                    self.scene();
                }
            }
            return Ok(());
        }
        let toolbar = document == TOOLBAR;
        let popup = self
            .popup
            .as_ref()
            .is_some_and(|p| p.page.document == document);
        let active = self
            .tabs
            .active.contents.primary_page()
            .is_some_and(|p| p.document == document);
        if !toolbar
            && !popup
            && !active
            && !self
                .tabs
                .background
                .iter()
                .any(|t| t.contents.primary_page().is_some_and(|p| p.document == document))
        {
            return Ok(());
        }
        let failed = if toolbar {
            self.toolbar.as_ref().is_some_and(|toolbar| toolbar.page.failed())
        } else if popup {
            self.popup.as_ref().is_some_and(|p| p.page.failed())
        } else if active {
            self.tabs.active.contents.primary_page().is_some_and(Handle::failed)
        } else {
            self.tabs
                .background
                .iter()
                .filter_map(|t| t.contents.primary_page())
                .find(|p| p.document == document)
                .is_some_and(Handle::failed)
        };
        if failed && !matches!(&event, Event::HistoryCommitted { .. }) {
            return Ok(());
        }
        match event {
            Event::HistoryNavigation(delta) if !toolbar && !popup => {
                self.history_for(document.0, delta as isize)?;
            }
            Event::HistoryCommitted { item, load_type } if !toolbar && !popup => {
                let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
                let commit = tab.contents.commit_history(item, load_type);
                self.history_committed(document.0, commit);
                // A newer request can be waiting for the outgoing Page's
                // UpdateState when an earlier navigation commits. Dropping
                // that Page stops its queue, including PrepareNavigation.
                // Save the newly committed entry instead. The document and
                // token check rejects any late reply from its predecessor.
                if let Some(preparation) = self.navigation_preparations.get_mut(&document.0) {
                    if preparation.document != document {
                        preparation.document = document;
                        if let Some(page) = self.tabs.get(document.0).and_then(|t| t.contents.primary_page()) {
                            page.send(page::Command::PrepareNavigation { token: preparation.token });
                        }
                    }
                }
            }
            Event::ChildHistoryCommitted { item, load_type } if !toolbar && !popup => {
                let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
                if let Some(commit) = tab.contents.commit_child_history(item, load_type) {
                    self.history_committed(document.0, commit);
                }
            }
            Event::ValidationMessage(update) => self.validation_message(document, update)?,
            Event::CaptureMouseEventsToWidget(capture) => {
                if let Some(route) = self.surface_route(document) {
                    self.input_surfaces
                        .CaptureMouseEventsToWidget(route, capture && self.active);
                }
            }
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
            Event::LoadProgress(progress) if !toolbar && !popup => {
                let Some(tab) = self.tabs.get_mut(document.0) else { return Ok(()) };
                let status = tab.contents.primary_status_mut();
                status.load_progress = status.load_progress.max(progress);
                if active && tab.contents.pending_generation().is_none() {
                    if let Some(chrome) = &mut self.toolbar {
                        chrome.update_progress(&tab.contents.status);
                    }
                }
            }
            Event::Favicon(icon) if !toolbar && !popup => {
                // The Page identity check above rejects retired generations.
                let tab = if active {
                    &mut self.tabs.active
                } else {
                    self.tabs.background.iter_mut().find(|t| t.id == document.0).unwrap()
                };
                if tab.favicon.is_some() || icon.is_some() {
                    tab.favicon = icon;
                    self.refresh();
                    self.scene();
                }
            }
            Event::Status {
                url,
                title,
                loading,
            } if !toolbar && !popup => {
                let tab = if active {
                    &mut self.tabs.active
                } else {
                    self.tabs
                        .background
                        .iter_mut()
                        .find(|t| t.id == document.0)
                        .unwrap()
                };
                let pending = tab.contents.pending_generation().is_some();
                let status = tab.contents.primary_status_mut();
                status.loading = loading;
                let changed = !status.location.starts_with("about:")
                    && !url.starts_with("data:")
                    && !url.is_empty()
                    && status.location != url;
                if changed {
                    status.location = url;
                }
                if !title.is_empty() && status.location != "about:home" {
                    status.title = title;
                }
                if pending {
                    return Ok(());
                }
                if changed && tab.omnibox.location_changed() && active {
                    self.address();
                }
                if active && changed {
                    (self.output.notify)(UserEvent::Location(self.tabs.active.contents.status.location.clone()));
                }
                self.refresh();
                self.scene();
            }
            Event::DropNavigate(request) if !toolbar && !popup => {
                if request.foreground {
                    self.new_tab(request.request, false)?;
                } else {
                    self.new_background_tab(request.request)?;
                }
            }
            Event::AuxiliaryNavigationTarget(lookup) => {
                let request_id = lookup.request_id;
                let result = if toolbar || popup {
                    Ok(false)
                } else {
                    self.reserve_auxiliary_navigation_target(document, lookup)
                };
                let accepted = result.as_ref().is_ok_and(|accepted| *accepted);
                if let Some(source) = self.input_surface(document).or_else(|| {
                    self.tabs
                        .background
                        .iter()
                        .filter_map(|tab| tab.contents.primary_page())
                        .find(|page| page.document == document)
                }) {
                    source.send(page::Command::CompleteAuxiliaryNavigationTarget {
                        request_id,
                        accepted,
                    });
                }
                result?;
            }
            Event::Navigate(mut request) if !toolbar && !popup => {
                use browser::page::NavigationTarget;
                use interaction::embedder::navigation::NavigationPolicy;
                if request
                    .host
                    .as_ref()
                    .is_some_and(|host| host.policy == NavigationPolicy::kNavigationPolicyDownload)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "the browser host has no download service",
                    ));
                }
                if let Some(request_id) =
                    request.host.as_ref().and_then(|host| host.auxiliary_target)
                {
                    // The source may have detached, or the accepted target may
                    // have closed before its navigation continuation ran.
                    // Never recover by creating a second target.
                    if !self
                        .auxiliary_navigation_targets
                        .get(&request_id)
                        .is_some_and(|target| target.source == document)
                    {
                        return Ok(());
                    }
                    let target = self
                        .auxiliary_navigation_targets
                        .remove(&request_id)
                        .unwrap();
                    request.host = Some(target.host);
                    let Some(tab) = self.tabs.get_mut(target.tab_id) else {
                        return Ok(());
                    };
                    tab.contents.navigation_host = request.host;
                    self.navigate_tab(target.tab_id, request.request, !request.replace_history, false)?;
                    return Ok(());
                }
                let target_id = match &request.target {
                    NavigationTarget::NewContext => None,
                    NavigationTarget::Named(name) => self
                        .tabs
                        .ordered()
                        .into_iter()
                        .find(|tab| tab.contents.name == *name)
                        .map(|tab| tab.id),
                    NavigationTarget::SelfFrame
                    | NavigationTarget::Parent
                    | NavigationTarget::Top => Some(document.0),
                };
                if let Some(id) = target_id {
                    // Keep the source target even if selection already changed.
                    let Some(tab) = self.tabs.get_mut(id) else { return Ok(()) };
                    tab.contents.navigation_host = request.host;
                    self.navigate_tab(id, request.request, !request.replace_history, false)?;
                } else {
                    let name = match request.target {
                        NavigationTarget::Named(name) => name,
                        _ => String::new(),
                    };
                    self.new_tab(request.request, false)?;
                    self.tabs.active.contents.name = name;
                    self.tabs.active.contents.navigation_host = request.host;
                }
            }
            Event::BrowserMessage(message) if toolbar => {
                (self.output.notify)(UserEvent::BrowserMessage(message));
            }
            #[cfg(feature = "devtools-panel")]
            Event::DevToolsReply { request, ready } if toolbar => {
                if let Err(error) = self.devtools.reply(request, ready, &self.cdp) {
                    (self.output.notify)(UserEvent::Message(error.to_string()));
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
            Event::ControlActivated { target } if toolbar || popup => {
                if toolbar && target.as_deref() == Some("address") {
                    // A recognized tap has no preceding native mouse-down.
                    // Select on first activation only, preserving later caret taps.
                    if !self.tabs.active.omnibox.focused {
                        self.focus_address();
                    }
                } else if let Some(action) = target {
                    let action = action.strip_prefix("panel-").unwrap_or(&action);
                    let dismiss = popup || (self.panel_open()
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
                let tab = if selected {
                    &mut self.tabs.active
                } else if let Some(tab) = self.tabs.background.iter_mut().find(|t| t.id == owner.0)
                {
                    tab
                } else {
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
            Event::CursorChanged(cursor) => {
                if (toolbar && self.in_toolbar) || (!toolbar && active && !self.in_toolbar) || popup
                {
                    (self.output.notify)(UserEvent::CursorChanged(cursor));
                }
            }
            Event::StartSystemDrag(mut start) => {
                if toolbar || popup || active {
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
                if let Some(page) = self.input_surface(document).or_else(|| {
                    self.tabs
                        .background
                        .iter()
                        .filter_map(|tab| tab.contents.primary_page())
                        .find(|page| page.document == document)
                }) {
                    for gesture in gestures {
                        page.input(InputEvent::Gesture(gesture), Instant::now(), 1);
                    }
                }
            }
            Event::EventHandlerChrome(effect) => {
                self.input_surfaces.EventHandlerChrome(document, effect)
            }
            Event::TouchTextInput { request, target } if toolbar || active || popup => {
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
            Event::Error(_) => unreachable!("handled before lifetime filtering"),
            _ => {}
        }
        Ok(())
    }
}
fn location_title(location: &str) -> String {
    match location {
        "about:home" => "New tab".into(),
        "about:blank" => "Blank page".into(),
        _ => url::Url::parse(location)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| "Document".into()),
    }
}
