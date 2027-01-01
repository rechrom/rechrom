//! One window controller owns its tabs, focus, input routing and
//! Surface bindings; it never calls DOM, JS, lifecycle, paint or raster.
mod assembly;
mod begin_frame_source;
pub(super) mod chrome;
mod color_chooser;
#[cfg(feature = "cdp")]
mod devtools_drag;
#[cfg(feature = "cdp")]
pub(super) mod devtools_host;
mod display;
mod document;
mod favicon;
mod file_chooser;
mod mounts;
mod overlays;
mod page;
mod page_dom;
mod page_error;
mod page_presentation;
mod protocol;
mod root;
mod routing;
#[cfg(all(feature = "cdp", not(target_arch = "wasm32")))]
mod screencast;
mod sidebar;
mod tabs;
mod touch_selection;
mod viewport;
mod views;
mod widget;
mod window_compositor;
mod window_runtime;
mod window_surface;

#[cfg(feature = "devtools-panel")]
pub(super) mod tools_page;
pub(super) use assembly::{Connection, Surface};
pub(super) use begin_frame_source::OrderedBeginFrameSource;
#[cfg(test)]
pub(super) use page_error::PageError;
pub(super) use page_presentation::Document as DocumentId;
pub(super) use platform::display::DisplayProperties;
pub(super) use protocol::{Command, FatalError, Output, UserEvent};
pub(super) use viewport::{ResizeRequest, Viewport};
pub(super) use views::{MOUNT_POINTS, SIDEBAR};
pub(super) use window_surface::DisplayTarget;

use self::{
    chrome::controls::Action as ChromeAction,
    mounts::Mounts,
    overlays::{Overlays, SelectClient},
    page::{Event, Handle, Patch},
    page_presentation::{Document, SurfaceUpdate},
    protocol::{Inbox, Message},
    root::BrowserRoot,
    routing::{InputSurfaceRouting, NativeDropRoute, SurfaceRoute},
    viewport::WindowGeometry,
    views::{BrowserView, MenuKind},
};
use interaction::{
    embedder::popup::{PopupMenuClose, PopupMenuRequest},
    input_events::*,
};
use std::{
    io,
    sync::{mpsc, Arc},
    time::Instant,
};
use web_contents::HistoryNavigation;

pub(crate) const TOOLBAR: Document = (0, 0);

/// Lives on the browser sequence. The UI loop owns the corresponding
/// BrowserWindow and keeps the native PlatformWindow on the UI sequence.
pub(crate) struct Controller {
    pages: page::Host,
    context: Arc<browser::BrowserContext>,
    mounts: Mounts,
    #[cfg(feature = "devtools-panel")]
    devtools: tools_page::Panel,
    #[cfg(feature = "cdp")]
    cdp: crate::CdpEndpoint,
    #[cfg(feature = "cdp")]
    picker: std::sync::Weak<crate::inspection::dom::Picker>,
    target_drag: Option<NativeDropRoute>,
    display: DisplayProperties,
    viewport: Viewport,
    viewport_inset_bottom: u32,
    output: Output,
    toolbar: Option<BrowserRoot>,
    tabs: tabs::Tabs<Handle>,
    overlays: Overlays,
    input_surfaces: InputSurfaceRouting,
    selection: touch_selection::Capture,
    text_input_owner: Option<Document>,
    active: bool,
    visible: bool,
    source: Arc<begin_frame_source::LogicalBeginFrameSource>,
    frames: mpsc::Sender<window_runtime::Command>,
    services: Arc<platform::host::WindowServices>,
    wheel_input: browser::mouse_wheel_phase_handler::MouseWheelPhaseHandler,
}

/// A live producer with permission to send window events. Provisional
/// pages have a separate commit path and never receive this role.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageSource {
    Toolbar,
    ActiveTab,
    BackgroundTab,
}

impl Controller {
    fn new(
        pages: page::Host,
        tabs: tabs::Tabs<Handle>,
        toolbar: Option<BrowserRoot>,
        viewport: Viewport,
        display: DisplayProperties,
        output: Output,
        #[cfg(feature = "cdp")] cdp: crate::CdpEndpoint,
    ) -> Self {
        let context = pages.window.context.clone();
        let scroll = context.options.input.scroll;
        let services = pages.window.services.clone();
        let source = pages.source.clone();
        let frames = pages.frames.clone();
        Self {
            pages,
            context,
            mounts: Mounts::default(),
            #[cfg(feature = "devtools-panel")]
            devtools: Default::default(),
            #[cfg(feature = "cdp")]
            cdp,
            #[cfg(feature = "cdp")]
            picker: Default::default(),
            target_drag: None,
            display,
            viewport,
            viewport_inset_bottom: 0,
            output,
            toolbar,
            tabs,
            overlays: Overlays::default(),
            input_surfaces: InputSurfaceRouting::default(),
            selection: Default::default(),
            text_input_owner: None,
            active: true,
            visible: true,
            source,
            frames,
            wheel_input: browser::mouse_wheel_phase_handler::MouseWheelPhaseHandler::new(scroll),
            services,
        }
    }

    fn run(mut self, address: String, mut inbox: Inbox) {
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
        loop {
            let now = Instant::now();
            let validation_deadline = self.overlays.validation_deadline();
            if validation_deadline.is_some_and(|deadline| now >= deadline) {
                self.dismiss_validation_message();
                continue;
            }
            let memory_deadline = self.context.maintain_discardable_memory(now);
            let paint_deadline = self.toolbar.as_ref().and_then(BrowserRoot::paint_deadline);
            if paint_deadline.is_some_and(|deadline| now >= deadline) {
                self.scene();
                continue;
            }
            let deadline = self
                .wheel_input
                .pending_wheel_end_deadline()
                .into_iter()
                .chain(paint_deadline)
                .chain(memory_deadline)
                .chain(validation_deadline)
                .min();
            let result = match inbox.recv(deadline) {
                Ok(Message::Window(Command::Stop)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break
                }
                Ok(Message::Window(command)) => self.command(command),
                Ok(Message::Page(document, event)) => self.event(document, event),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let Some(end) = self.wheel_input.take_due_wheel_end(Instant::now()) else {
                        continue;
                    };
                    self.command(Command::Input(end))
                }
            };
            if let Err(error) = result {
                self.output.message(error);
            }
        }
        let _ = self
            .frames
            .send(window_runtime::Command::Display(display::Message::Stop));
    }

    fn publish_widget_screen_geometry(&self) {
        if self.pages.widget_screen_origin.is_none() {
            return;
        }
        if let Some(toolbar) = &self.toolbar {
            self.pages.send_widget_geometry(&toolbar.page, Offset::default());
        }
        let origin = self.content_origin();
        for page in self.tabs.pages() {
            self.pages.send_widget_geometry(page, origin);
        }
        for (page, geometry) in self.mounts.placed() {
            self.pages.send_widget_geometry(page, geometry.origin);
        }
        for page in self.overlays.pages() {
            self.pages.send_widget_geometry(page, self.viewport.overlay_origin());
        }
    }

    fn geometry(&self) -> WindowGeometry {
        WindowGeometry {
            root: self.viewport,
            display: self.display,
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

    fn scene(&mut self) {
        #[cfg(feature = "cdp")]
        self.cdp.update(&self.tabs.active);
        let children = self.overlays
            .child_views(self.tabs.active.contents.primary_page())
            .map(|page| page.map(|p| p.document));
        let mut scene = root::compose(
            self.geometry(),
            self.toolbar.as_mut(),
            &self.tabs,
            &mut self.mounts,
            children,
        );
        #[cfg(feature = "devtools-panel")]
        if let Some(root) = &self.toolbar {
            self.devtools.sync_loading(&root.page, |id| self.mounts.has_surface(id));
        }
        scene.selection_target = self.selection_target().map(|(_, route)| route);
        if let Some(document) = self.selection.release_if_changed(scene.selection_target) {
            if let Some(page) = self.input_surface(document) {
                page.selection.cancel();
            }
        }
        let _ = self.frames.send(window_runtime::Command::Display(display::Message::Scene(scene)));
        // Cross-thread frame delivery starts only after embedding metadata is
        // enqueued, so a fast new producer cannot be pruned as an orphan.
        self.mounts.visible(self.visible);
        if let Some(toolbar) = &self.toolbar {
            toolbar.page.visible(self.visible);
        }
        // A provisional frame needs BeginMainFrame to commit even before
        // its surface can replace the previous primary frame.
        for page in self.tabs.active.pages() {
            page.visible(self.visible);
        }
        for page in self.overlays.pages() {
            page.visible(self.visible);
        }
    }

    fn window_pages(&self) -> impl Iterator<Item = &Handle> {
        self.toolbar.iter().map(|root| &root.page)
            .chain(self.tabs.pages())
            .chain(self.mounts.pages())
            .chain(self.overlays.pages())
    }

    fn refresh_interaction_text_settings(&self) -> io::Result<()> {
        // Platform settings may have changed while the application was in the
        // background. Query on activation, outside the pointer/input hot path.
        let settings = self.services.locale.text_settings()?;
        for page in self.window_pages() {
            page.send(page::Command::InteractionTextSettings(settings.clone()));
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
        let focused = self.focus_owner().map(|page| page.document);
        if self.text_input_owner != focused {
            self.clear_text_input();
        }
        for page in self.mounts.pages()
            .chain(self.toolbar.iter().map(|root| &root.page))
            .chain(self.tabs.active.contents.primary_page())
        {
            page.send(page::Command::Active(self.active && Some(page.document) == focused));
        }
    }

    // Activation and IME feedback follow the owner across a navigation.
    // Input delivery still waits for the replacement widget's first frame.
    fn focus_owner(&self) -> Option<&Handle> {
        if let Some(root) = self.toolbar.as_ref().filter(|root| root.menu.is_some()) {
            return Some(&root.page);
        }
        if let Some(page) = self.mounts.focused_page() {
            return Some(page);
        }
        if self.tabs.active.omnibox.focused {
            self.toolbar.as_ref().map(|root| &root.page)
        } else {
            self.tabs.active.contents.primary_page()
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
        let geometry = self.geometry();
        let origin = self.content_origin();
        let tab = self.tabs.get_mut(tab_id).expect("pending tab");
        let params = tab.pending_page_params(
            generation, request, viewport, origin, &geometry, self.pages.window.preferences,
        );
        let page = match self.pages.create(params, origin) {
            Ok(page) => page,
            Err(error) => {
                self.cancel_pending_navigation(tab_id);
                return Err(error);
            }
        };
        tab.attach_pending(generation, page, viewport, active)?;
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
        self.mounts.focus(None);
        self.dismiss_validation_message();
        if let Some(page) = self.tabs.active.contents.primary_page() {
            self.input_surfaces.SurfaceHidden(page);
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
        self.mounts.focus(None);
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
    fn can_show_overlay(&self, document: Document) -> bool {
        self.active
            && document.0 == self.tabs.active.id
            && self.focus_owner().is_some_and(|page| page.document == document)
    }

    fn dismiss_validation_message(&mut self) {
        if self.overlays.dismiss_validation() {
            self.scene();
        }
    }

    fn validation_message(
        &mut self,
        document: Document,
        update: browser::page::ValidationMessageUpdate,
    ) -> io::Result<()> {
        if matches!(update, browser::page::ValidationMessageUpdate::Show { .. })
            && !self.can_show_overlay(document)
        {
            return Ok(());
        }
        if self.overlays.validation_message(
            &self.pages, &self.geometry(), document, update,
        )? {
            self.scene();
        }
        Ok(())
    }

    fn toggle_menu(&mut self, kind: MenuKind) {
        self.dismiss_validation_message();
        self.close_select_popup(Some(PopupMenuClose::Cancel));
        if let Some(root) = &mut self.toolbar {
            root.menu = (root.menu != Some(kind)).then_some(kind);
            self.set_active_pages();
            self.scene();
        }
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
        if let Some(kind) = MenuKind::from_control(id) {
            self.toggle_menu(kind);
            return Ok(());
        }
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
        let (_scope, mut trace) = protocol::trace_resize(&resize);
        let viewport = resize.viewport;
        if !viewport.changes_visual_properties(self.viewport) {
            trace.set("accepted", 0.0);
            trace.set(
                "duplicate",
                (viewport.valid() && viewport == self.viewport) as u8 as f64,
            );
            return;
        }
        let previous_toolbar = self.viewport.widget();
        self.viewport = viewport;
        self.close_select_popup(Some(PopupMenuClose::Cancel));
        self.resize_overlays(resize);
        if let Some(toolbar) = &mut self.toolbar {
            if viewport.widget() != previous_toolbar {
                toolbar.content_geometry = None;
                toolbar.resize(resize, &self.display);
            }
        } else {
            // Content-only windows have no parent layout.
            self.resize_tab(resize, self.viewport.overlay());
        }
        // Publish the new root immediately. Its next layout sizes the tab.
        self.scene();
        trace.set("accepted", 1.0);
    }

    fn resize_overlays(&self, resize: ResizeRequest) {
        let overlay = self.geometry().resize_overlay(resize);
        for page in self.overlays.pages() {
            page.resize(overlay);
        }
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
            if let Some(root) = &mut self.toolbar {
                root.reset_divider(&self.output);
            }
            self.input_surfaces.ReleaseMouseCapture();
            self.update_hover(None, 0, Instant::now());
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
        for page in self.window_pages() {
            page.send(page::Command::ScreenInfo(next.screen));
        }
        if insets_changed {
            let resize = ResizeRequest::new(self.viewport, Instant::now());
            if let Some(toolbar) = &self.toolbar {
                toolbar.resize(resize, &next);
            }
            self.resize_overlays(resize);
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
        target: protocol::CopyOutputTarget,
        reply: mpsc::Sender<Result<protocol::CopyOutputResult, String>>,
    ) -> io::Result<()> {
        let pages: Vec<&Handle> = match target {
            protocol::CopyOutputTarget::Page => self
                .tabs
                .active
                .contents
                .primary_page()
                .into_iter()
                .collect(),
            protocol::CopyOutputTarget::Toolbar => {
                let Some(root) = &self.toolbar else {
                    let _ = reply.send(Err("no toolbar in this window".into()));
                    return Ok(());
                };
                vec![&root.page]
            }
            protocol::CopyOutputTarget::Root => self
                .toolbar
                .iter()
                .map(|root| &root.page)
                .chain(
                    self.overlays.child_views(self.tabs.active.contents.primary_page())
                        .into_iter().flatten(),
                )
                .chain(self.mounts.placed().map(|(page, _)| page))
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
                if self.popup_open() {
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
                let Some(root) = &self.toolbar else { return Ok(()) };
                if self.mounts.request(
                    request, &root.page, &self.pages, &self.geometry(), &mut self.input_surfaces,
                )? {
                    self.set_active_pages();
                    self.scene();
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
                if self.popup_open() {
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
                self.pages.widget_screen_origin = Some((x_dip, y_dip, scale));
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
                let _scope = protocol::trace_wheel(&sample);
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
            Command::Stop => {}
        }
        Ok(())
    }

    fn panel_open(&self) -> bool {
        self.toolbar.as_ref().is_some_and(|root| root.menu.is_some())
    }

    fn popup_open(&self) -> bool {
        self.panel_open() || self.overlays.select().is_some()
    }

    fn dismiss_popup(&mut self) {
        if self.toolbar.as_mut().and_then(|root| root.menu.take()).is_some() {
            self.set_active_pages();
        }
        // The browser closing every popup widget cancels a select popup too
        // (WebViewImpl::CancelPagePopup → InternalPopupMenu::CancelPopup).
        self.close_select_popup(Some(PopupMenuClose::Cancel));
    }
    /// WebViewImpl::OpenPagePopup for the InternalPopupMenu of `owner`'s
    /// select: the popup Page is built from the request's values
    /// (InternalPopupMenu::WriteDocument) and placed at its anchor.
    fn open_select_popup(&mut self, owner: Document, request: &PopupMenuRequest) -> io::Result<()> {
        let client = SelectClient {
            owner,
            document: request.document,
            select: request.select,
        };
        if !self.can_show_overlay(owner) {
            // Only the shown, focused content Page owns a popup widget.
            client.notify(&self.tabs, PopupMenuClose::Cancel);
            return Ok(());
        }
        self.dismiss_validation_message();
        self.dismiss_popup();
        if let Err(error) = self.overlays.open_select(
            &self.pages, &self.geometry(), client, request,
        ) {
            client.notify(&self.tabs, PopupMenuClose::Cancel);
            return Err(error);
        }
        self.scene();
        Ok(())
    }
    /// The popup widget goes away. `notify` is how its PagePopupClient hears
    /// it (InternalPopupMenu::SetValueAndClosePopup / CancelPopup); None when
    /// the owner Page closed it itself (WebViewImpl::ClosePagePopup).
    fn close_select_popup(&mut self, notify: Option<PopupMenuClose>) {
        let Some(client) = self.overlays.dismiss_select(&mut self.input_surfaces) else {
            return;
        };
        if let Some(close) = notify {
            client.notify(&self.tabs, close);
        }
        self.scene();
    }

    fn content_origin(&self) -> Offset {
        self.toolbar
            .as_ref()
            .and_then(|root| root.content_geometry)
            .map_or_else(|| self.viewport.overlay_origin(), |geometry| geometry.origin)
    }

    // Resolve the first contact in this host turn. Waiting for the browser
    // Document here would let BeginFrame overtake the original touch packet.
    fn input_surface_at(&self, point: Offset) -> Option<SurfaceRoute> {
        if let Some(route) = self.overlays.route(point, self.viewport) {
            return Some(route);
        }
        let active = self.tabs.active.contents.primary_page().map(|page| page.document);
        if let Some(root) = &self.toolbar {
            return root.hit_test(point, &self.mounts, active);
        }
        Some(SurfaceRoute { document: active?, origin: self.viewport.overlay_origin() })
    }

    fn input_target(&self, document: Document) -> Option<(&Handle, SurfaceRoute)> {
        if let Some(id) = crate::PageId::from_document(document) {
            return self.mounts.input(id);
        }
        let (page, origin) = if document == TOOLBAR {
            (&self.toolbar.as_ref()?.page, Offset::default())
        } else if let Some(page) = self.overlays.input_page(document) {
            (page, self.viewport.overlay_origin())
        } else {
            let page = self.tabs.active.contents.primary_page()?;
            if page.document != document {
                return None;
            }
            (page, self.content_origin())
        };
        Some((page, SurfaceRoute { document, origin }))
    }

    fn input_surface(&self, document: Document) -> Option<&Handle> {
        self.input_target(document).map(|(page, _)| page)
    }

    /// Mouse, pointer and touch presses all transfer focus to the routed
    /// widget. The HTML toolbar resolves its own control and address focus.
    fn press(&mut self, target: Option<Document>) {
        if self.mounts.focus(target) {
            self.set_active_pages();
        }
        // WebFrameWidgetImpl::HandleMouseDown lets the owner cancel its picker.
        // A press on a different widget must be handled by the window.
        if self.overlays.select().is_some_and(|picker| {
            target != Some(picker.page.document) && target != Some(picker.client.owner)
        }) {
            self.close_select_popup(Some(PopupMenuClose::Cancel));
        }
        // The controls document handles presses on its buttons. Only a
        // press crossing into another widget needs host-side dismissal.
        let dismiss = target != Some(TOOLBAR) && self.panel_open();
        if dismiss {
            self.dismiss_popup();
        }
        if target.is_some_and(|document| document.0 == self.tabs.active.id) {
            self.focus_contents();
        }
        if dismiss {
            self.scene();
        }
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
        match &input {
            InputEvent::Pointer(event) if event.r#type == PointerEventType::kDown => {
                self.press(Some(route.document));
            }
            InputEvent::Touch(event) if event.r#type == TouchEventType::kStart && !event.points.is_empty() => {
                self.press(Some(route.document));
            }
            InputEvent::Wheel(_) if self.overlays.select().is_some_and(|picker| {
                route.document != picker.page.document
            }) => self.close_select_popup(Some(PopupMenuClose::Cancel)),
            _ => {}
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

    fn selection_target(&self) -> Option<(&Handle, SurfaceRoute)> {
        if !self.active || !self.visible || self.popup_open() {
            return None;
        }
        self.input_target(self.focused_page()?.document)
    }

    fn input(&mut self, input: InputEvent, queued_at: Instant, samples: usize) -> io::Result<()> {
        let point = self.input_surfaces.HitTestPoint(&input);
        if let Some(root) = &mut self.toolbar {
            let divider_point = point.filter(|_| self.overlays.select().is_none());
            if root.divider_input(&input, divider_point, &self.mounts, self.viewport.logical_width(), &self.output) {
                if let InputEvent::Mouse(event) = input {
                    self.update_hover(None, event.buttons, queued_at);
                }
                return Ok(());
            }
        }
        if let InputEvent::Touch(touch) = &input {
            if let Some(next) = self.selection.route(touch, point, self.viewport, self.selection_target()) {
                self.selection = next;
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
        self.focus_owner().filter(|page| {
            !self.toolbar.as_ref().is_some_and(|root| root.holding(page.document))
        })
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
        if self.panel_open() && down.is_some_and(|key| key.key == "Escape") {
            self.dismiss_popup();
            self.scene();
            return Ok(());
        }
        if let Some(popup) = self.overlays.select_mut() {
            // WebFrameWidgetImpl::HandleKeyEvent / HandleCharEvent. The
            // popup consumes the whole sequence, including text and IME.
            if let Some(close) = down.and_then(|key| popup.key_down(key)) {
                self.close_select_popup(Some(close));
            }
            return Ok(());
        }
        if let InputEvent::Key(key) = &input {
            let current = self.focused_page().map(|page| page.document);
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
        if let Some(page) = self.focused_page() {
            page.input(input, queued_at, samples);
        }
        Ok(())
    }

    fn mouse_input(
        &mut self,
        event: MouseEvent,
        hit: Option<SurfaceRoute>,
        queued_at: Instant,
        samples: usize,
    ) {
        #[cfg(feature = "cdp")]
        if let Some(picker) = self.picker.upgrade() {
            use crate::inspection::dom::Pick;
            if let Some(route) = hit.filter(|route| route.document.0 == self.tabs.active.id) {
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
        if event.r#type == MouseEventType::kLeave {
            self.update_hover(None, event.buttons, queued_at);
            return;
        }
        let picker = self.overlays.select().map(|popup| popup.page.document);
        let target = self.input_surfaces.MouseTarget(&event, hit, picker);
        let document = target.map(|route| route.document);
        if event.r#type == MouseEventType::kDown {
            self.press(document);
        }
        // RenderWidgetHostInputEventRouter::SendMouseEnterOrLeaveEvents:
        // on capture loss, a move refreshes the widget underneath even if
        // the physical mouse stops at the release position.
        let released = event.r#type == MouseEventType::kUp
            && document != hit.map(|route| route.document);
        let enter = released.then(|| MouseEvent {
            position: event.position,
            screen_position: event.screen_position,
            timestamp: event.timestamp,
            modifiers: event.modifiers,
            buttons: event.buttons,
            ..Default::default()
        });
        self.deliver_mouse(target, event, queued_at, samples);
        if let Some(enter) = enter {
            self.deliver_mouse(hit, enter, queued_at, 1);
        }
    }

    fn deliver_mouse(
        &mut self,
        target: Option<SurfaceRoute>,
        mut event: MouseEvent,
        queued_at: Instant,
        samples: usize,
    ) {
        self.update_hover(target.map(|route| route.document), event.buttons, queued_at);
        let Some(route) = target else { return };
        let Some(page) = self.input_surface(route.document) else {
            self.input_surfaces.SurfaceRemoved(route.document);
            return;
        };
        event.position = route.local(event.position);
        page.input(InputEvent::Mouse(event), queued_at, samples);
    }

    fn update_hover(&mut self, target: Option<Document>, buttons: u16, queued_at: Instant) {
        let Some(previous) = self.input_surfaces.UpdateMouseHover(target) else { return };
        if let Some(page) = self.input_surface(previous) {
            page.mouse_leave(buttons, queued_at);
        }
    }

    fn event(&mut self, document: Document, event: Event) -> io::Result<()> {
        // Mounted widgets, the toolbar and tabs share the same input owner.
        match event {
            Event::CursorChanged(cursor) => {
                if self.input_surfaces.OwnsCursor(document) {
                    (self.output.notify)(UserEvent::CursorChanged(cursor));
                }
                return Ok(());
            }
            Event::CaptureMouseEventsToWidget(capture) => {
                if let Some((_, route)) = self.input_target(document) {
                    self.input_surfaces
                        .CaptureMouseEventsToWidget(route, capture && self.active);
                }
                return Ok(());
            }
            Event::TouchDisposition { unique_touch_event_id, consumed } => {
                if consumed {
                    self.input_surfaces.HandledTouchStartOrFirstTouchMove(document, unique_touch_event_id);
                }
                return Ok(());
            }
            Event::TouchTextInput { request, target } => {
                if self.input_surface(document).is_some_and(|page| !page.failed()) {
                    (self.output.notify)(UserEvent::TouchTextInput { request, target });
                }
                return Ok(());
            }
            Event::Feedback { mut caret, text_input } => {
                if self.focus_owner().is_some_and(|page| page.document == document && !page.failed()) {
                    if let (Some(rect), Some((_, route))) = (&mut caret, self.input_target(document)) {
                        rect.x += route.origin.x;
                        rect.y += route.origin.y;
                    }
                    self.text_input_owner = text_input.as_ref().map(|_| document);
                    (self.output.notify)(UserEvent::TextInputChanged { caret, state: text_input });
                }
                return Ok(());
            }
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
            self.mounts.event(id, event, &self.output);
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
                let client = SelectClient {
                    owner: document,
                    document: *owner,
                    select: *select,
                };
                if self.overlays.select().is_some_and(|popup| popup.client == client) {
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
        if self.overlays.select().is_some_and(|popup| popup.page.document == document) {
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
                self.overlays.validation_measured(document, (width, height), self.viewport.overlay());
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
            if let Some(id) = crate::PageId::from_document(document) {
                self.mounts.surface_evicted(id);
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
            if let Some(root) = &mut self.toolbar {
                root.regions = Default::default();
            }
        }
        if self.overlays.dismiss_failed_validation(document) {
            self.scene();
        }
        if self.overlays.select().is_some_and(|popup| popup.client.owner == document) {
            self.close_select_popup(None);
        }
        self.input_surfaces.SurfaceRemoved(document);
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
        match event {
            Event::ValidationMessage(update) => self.validation_message(document, update)?,
            Event::AuxiliaryNavigationTarget(lookup) => {
                let request_id = lookup.request_id;
                let result = if source == PageSource::Toolbar {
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
            Event::StartSystemDrag(mut start) => {
                if source != PageSource::BackgroundTab {
                    if let Some((_, route)) = self.input_target(document) {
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
            event => match source {
                PageSource::ActiveTab | PageSource::BackgroundTab => return self.tab_event(document, event),
                PageSource::Toolbar => return self.controls_event(event),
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

    fn controls_event(&mut self, event: Event) -> io::Result<()> {
        match event {
            Event::BrowserLayout { viewport, content, mounts, regions, resize } => {
                // Check every layout, including CSS-only commits that carry
                // no resize acknowledgement, against the current root widget.
                if viewport != self.viewport.widget() {
                    return Ok(());
                }
                if let Some(content) = content {
                    self.apply_content_layout(content, resize);
                }
                let request = resize.unwrap_or_else(|| ResizeRequest::new(self.viewport, Instant::now()));
                if self.mounts.apply_layout(&mounts, request, &self.pages, &mut self.input_surfaces) {
                    self.set_active_pages();
                }
                if let Some(root) = &mut self.toolbar {
                    root.regions = regions;
                    if self.mounts.sidebar().is_none() {
                        root.reset_divider(&self.output);
                    }
                }
                self.scene();
            }
            Event::BrowserMessage(message) => {
                (self.output.notify)(UserEvent::BrowserMessage(message));
            }
            #[cfg(feature = "devtools-panel")]
            Event::DevToolsReply { request, ready } => {
                if let Err(error) = self.devtools.reply(request, ready, &self.cdp) {
                    self.output.message(error);
                }
                self.scene();
            }
            Event::WebContents(owner, command) => {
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
                if target.as_deref() == Some("address") {
                    // A recognized tap has no preceding native mouse-down.
                    // Select on first activation only, preserving later caret taps.
                    if !self.tabs.active.omnibox.focused {
                        self.focus_address();
                    }
                } else if let Some(action) = target {
                    let action = action.strip_prefix("panel-").unwrap_or(&action);
                    let dismiss = self.panel_open() && MenuKind::from_control(action).is_none();
                    if dismiss {
                        self.dismiss_popup();
                    }
                    self.action(action)?;
                    if dismiss {
                        self.scene();
                    }
                }
            }
            Event::Chrome(ChromeAction::TabPressed(id)) => self.activate(id),
            Event::Chrome(ChromeAction::TabCloseRequested(id)) => self.close(id)?,
            Event::Chrome(ChromeAction::Omnibox(owner, action)) => {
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
