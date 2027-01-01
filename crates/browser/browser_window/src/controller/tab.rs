//! One tab drives its WebContents on the browser sequence. It keeps the
//! address edit, favicon and Page handles across changes in selection.
use super::{
    page::{Command, Event, Handle, Host, Params, TabServices},
    viewport::{ResizeRequest, Viewport, WindowGeometry},
};
use window_compositor::Document;
use browser::page::NavigationHostMetadata;
use loader::network::URLRequest;
use navigation_history::FrameLoadType;
use std::io;
use web_contents::{
    HistoryNavigation, NavigationController, PageStatus, SessionStorageNamespace, StatusChange,
    WebContents,
};

/// UI choices retained across the outgoing document's UpdateState.
#[derive(Clone, Copy)]
pub struct NavigationIntent {
    pub record: bool,
    pub focus_address: bool,
}

pub struct Tab<P> {
    pub page_id: crate::PageId,
    #[cfg(feature = "cdp")]
    pub inspector: std::sync::Arc<crate::inspection::Inspector>,
    pub id: u64,
    contents: WebContents<P, NavigationHostMetadata, NavigationIntent>,
    pub omnibox: browser_ui::omnibox::OmniboxState,
    pub favicon: Option<image_resource::ImmutableImageBitmap>,
    /// Last widget size synchronized to this tab, retained while hidden.
    pub viewport: Option<Viewport>,
}

impl<P> Tab<P> {
    pub(super) fn new(id: u64) -> Self {
        Self {
            id,
            page_id: crate::PageId::new(),
            #[cfg(feature = "cdp")]
            inspector: Default::default(),
            contents: WebContents::new(
                None,
                PageStatus {
                    location: "about:home".into(),
                    title: "New tab".into(),
                    loading: false,
                    load_progress: 0,
                },
                NavigationController::default(),
                SessionStorageNamespace::new(),
            ),
            omnibox: Default::default(),
            favicon: None,
            viewport: None,
        }
    }

    #[cfg(test)]
    pub(super) fn fixture(
        &mut self,
    ) -> &mut WebContents<P, NavigationHostMetadata, NavigationIntent> {
        &mut self.contents
    }

    pub fn status(&self) -> &PageStatus {
        &self.contents.status
    }

    /// The visible address can already refer to a provisional document.
    /// Surface routing still uses the primary Page's own identity.
    pub fn document(&self) -> Document {
        (self.id, self.contents.document_generation())
    }

    pub fn primary_page(&self) -> Option<&P> {
        self.contents.primary_page()
    }

    pub fn can_go_back(&self) -> bool {
        self.contents.history_index_for_offset(-1).is_some()
    }

    pub fn can_go_forward(&self) -> bool {
        self.contents.history_index_for_offset(1).is_some()
    }

    pub fn edit_address(
        &mut self,
        text: String,
        selection: interaction::queries::TextControlSelectionSnapshot,
    ) {
        self.omnibox
            .changed(&self.contents.status.location, text, selection);
    }

    pub(super) fn name(&self) -> &str {
        &self.contents.name
    }

    pub(super) fn set_name(&mut self, name: String) {
        self.contents.name = name;
    }

    pub(super) fn set_navigation_host(&mut self, host: Option<NavigationHostMetadata>) {
        self.contents.navigation_host = host;
    }

    pub(super) fn mark_page_failed(&mut self) {
        // An error can unblock a deferred navigation before the window
        // reports it. The pending address still belongs to the new load.
        let status = self.contents.primary_status_mut();
        status.loading = false;
        status.title = "Page error".into();
        self.favicon = None;
    }

    pub fn pages(&self) -> impl Iterator<Item = &P> {
        self.primary_page()
            .into_iter()
            .chain(self.contents.pending_page())
    }
}

/// A history command may restore the committed address and also request
/// a replacement (Reload during a provisional load). In-place traversals
/// need no new producer or window update until the Page commits.
#[derive(Default)]
pub(super) struct HistoryEffect {
    pub restored: bool,
    pub load: Option<Box<URLRequest>>,
}

/// Only visible changes need work on the window. The tab keeps its own
/// history, selection and favicon even when another tab is selected.
pub(super) enum Update {
    None,
    Progress,
    Refresh,
    Location { update_address: bool },
}

impl Tab<Handle> {
    pub(super) fn ui(&self) -> browser_ui::Tab<'_> {
        browser_ui::Tab {
            document: self.document(),
            primary: self.primary_page().map(|page| page.document),
            status: self.status(),
            favicon: self.favicon.as_ref(),
            omnibox: &self.omnibox,
            can_go_back: self.can_go_back(),
            can_go_forward: self.can_go_forward(),
        }
    }

    pub(super) fn target(&self) -> browser_ui::Target {
        browser_ui::Target {
            page_id: self.page_id.value(),
            document: self.document(),
            loading: self.status().loading,
        }
    }


    /// Keep the current Page until its UpdateState reply. A tab without a
    /// functioning producer can begin the navigation synchronously.
    pub fn navigate(
        &mut self,
        mut request: URLRequest,
        intent: NavigationIntent,
    ) -> io::Result<Option<URLRequest>> {
        request.url = crate::normalize_address(&request.url)?;
        let Some(page) = self.contents.primary_page().filter(|page| !page.failed()) else {
            return Ok(Some(request));
        };
        let token = self
            .contents
            .prepare_navigation(page.document.1, request, intent);
        self.contents
            .primary_page()
            .expect("preparation keeps the current Page")
            .send(Command::PrepareNavigation { token });
        Ok(None)
    }

    pub fn resume_navigation(
        &mut self,
        generation: u64,
        token: Option<u64>,
    ) -> Option<(URLRequest, NavigationIntent)> {
        self.contents.resume_navigation(generation, token)
    }

    /// Record the display URL before translating an internal navigation to
    /// the data document that supplies its HTML.
    pub fn begin_navigation(
        &mut self,
        mut request: URLRequest,
        intent: NavigationIntent,
        expandable: bool,
    ) {
        let load = if intent.record {
            FrameLoadType::Standard
        } else {
            FrameLoadType::ReplaceCurrentItem
        };
        self.contents.prepare_request(&mut request, load);
        let location = request.url.clone();
        match request.url.as_str() {
            "about:home" => request.url = browser_ui::home_url(!expandable),
            "about:blank" => {
                request.url = browser_ui::data_url("<!doctype html><html><body></body></html>")
            }
            _ => {}
        }
        let title = location_title(&location);
        self.contents.begin_navigation(request, location, title);
        self.omnibox.reset(intent.focus_address);
    }

    pub(super) fn waiting_for_layout(&self) -> bool {
        self.contents.has_pending_request()
    }

    pub(super) fn is_pending(&self, generation: u64) -> bool {
        self.contents.pending_generation() == Some(generation)
    }

    /// Each navigation inherits this WebContents' session storage and inspector.
    pub(super) fn start_pending(
        &mut self,
        pages: &Host,
        geometry: &WindowGeometry,
        content: browser_ui::Geometry,
        active: bool,
    ) -> io::Result<()> {
        let Some((generation, request)) = self.contents.take_pending_request() else {
            return Ok(());
        };
        let browser_ui::Geometry { viewport, origin } = content;
        let params = Params {
            controls: None,
            tab: Some(TabServices {
                session_storage: self.contents.session_storage().clone(),
                #[cfg(feature = "cdp")]
                inspector: self.inspector.clone(),
            }),
            preferences: pages.window.preferences,
            document: (self.id, generation),
            url: self.contents.status.location.clone(),
            initial_title: self.contents.status.title.clone(),
            viewport,
            request,
            screen: geometry.display.screen,
            insets: geometry.tab_insets(viewport, origin),
            transparent: std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() == Ok("1"),
        };
        let page = pages.create(params, origin)?;
        if !active {
            page.visible(false);
            page.send(Command::Active(false));
        }
        self.contents
            .attach_pending_page(generation, page)
            .map_err(|_| io::Error::other("navigation no longer pending"))?;
        self.viewport = Some(viewport);
        Ok(())
    }

    pub(super) fn commit_pending(
        &mut self,
        document: Document,
        url: &str,
        active: bool,
    ) -> Option<PageCommit> {
        if self.contents.pending_page()?.document != document {
            return None;
        }
        // ContentFaviconDriver::DidFinishNavigation keeps the old icon until commit.
        let hold_previous = active && self.contents.can_hold_previous_paint(url);
        self.favicon = None;
        let previous = self.contents.commit_pending_navigation(document.1);
        Some(PageCommit {
            previous,
            hold_previous,
        })
    }

    pub(super) fn go_to_offset(&mut self, delta: isize) -> Option<HistoryEffect> {
        let action = self.contents.go_to_offset(delta)?;
        Some(self.follow_history(action))
    }

    pub(super) fn reload(&mut self) -> HistoryEffect {
        self.follow_history(self.contents.reload())
    }

    fn follow_history(&mut self, action: HistoryNavigation) -> HistoryEffect {
        let mut effect = HistoryEffect::default();
        match action {
            HistoryNavigation::CancelPending => effect.restored = self.cancel_navigation(),
            HistoryNavigation::Traverse(entry) => {
                effect.restored = self.cancel_navigation();
                if let Some(page) = self.primary_page() {
                    page.send(Command::TraverseHistory(entry));
                }
            }
            HistoryNavigation::Load {
                request,
                cancel_pending,
            } => {
                effect.restored = cancel_pending && self.cancel_navigation();
                effect.load = Some(request);
            }
        }
        effect
    }

    /// Return whether the displayed provisional address was rolled back.
    pub fn stop_loading(&mut self) -> bool {
        let preparing = self.contents.cancel_preparation();
        if self.discard_pending() {
            return true;
        }
        if !preparing {
            if let Some(page) = self.primary_page() {
                page.send(Command::StopLoading);
            }
        }
        false
    }

    pub(super) fn cancel_navigation(&mut self) -> bool {
        self.contents.cancel_preparation();
        self.discard_pending()
    }

    pub(super) fn update(&mut self, generation: u64, event: Event) -> Update {
        let changed = match event {
            Event::HistoryStateUpdated(item) => {
                self.contents.update_history_state(item);
                return Update::None;
            }
            Event::HistoryCommitted { item, load_type } => {
                let commit = self.contents.commit_history(item, load_type);
                // A replacement Page must save the newly selected entry
                // before a subsequent navigation can resume.
                let token = self.contents.retarget_preparation(generation);
                if let Some(page) = self.primary_page() {
                    page.send(Command::SessionHistoryState(commit.entry));
                    if let Some(token) = token {
                        page.send(Command::PrepareNavigation { token });
                    }
                }
                commit.location_changed
            }
            Event::ChildHistoryCommitted { item, load_type } => {
                let Some(commit) = self.contents.commit_child_history(item, load_type) else {
                    return Update::None;
                };
                if let Some(page) = self.primary_page() {
                    page.send(Command::SessionHistoryState(commit.entry));
                }
                commit.location_changed
            }
            Event::Status {
                url,
                title,
                loading,
            } => match self.contents.update_primary_status(url, title, loading) {
                StatusChange::Outgoing => return Update::None,
                StatusChange::Updated => false,
                StatusChange::LocationChanged => true,
            },
            Event::LoadProgress(progress) => {
                return if self.contents.update_load_progress(progress).is_some() {
                    Update::Progress
                } else {
                    Update::None
                };
            }
            Event::Favicon(icon) if self.favicon.is_some() || icon.is_some() => {
                self.favicon = icon;
                false
            }
            _ => return Update::None,
        };
        if changed {
            Update::Location {
                update_address: self.omnibox.location_changed(),
            }
        } else {
            Update::Refresh
        }
    }

    /// A failed provisional load must not cancel a newer UpdateState that
    /// is still waiting on the current Page.
    pub fn discard_pending(&mut self) -> bool {
        let Some(generation) = self.contents.pending_generation() else {
            return false;
        };
        if let Some(page) = self.contents.pending_page() {
            page.send(Command::StopLoading);
        }
        self.contents.discard_pending_navigation(generation);
        if let Some(page) = self.primary_page() {
            page.send(Command::StopLoading);
        }
        self.contents.status.loading = false;
        true
    }

    pub fn hide(&self) {
        for page in self.pages() {
            page.visible(false);
            page.send(Command::Active(false));
        }
    }

    pub fn resize(&mut self, resize: ResizeRequest) {
        for page in self.pages() {
            page.resize(resize);
        }
        self.viewport = Some(resize.viewport);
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

/// A successful first commit has no outgoing Page. A stale or unbound
/// destination cannot produce a commit at all.
pub(super) struct PageCommit {
    pub previous: Option<Handle>,
    pub hold_previous: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::tabs::Tabs;

    #[test]
    fn back_before_layout_can_be_cancelled_or_reloaded_without_starting_a_stale_page() {
        let mut tabs = Tabs::<Handle>::new();
        let tab = &mut tabs.active;
        for url in ["https://first.test/", "https://second.test/"] {
            let item = navigation_history::HistoryItemOwner::Create();
            item.SetURL(url.into());
            tab.update(
                0,
                Event::HistoryCommitted {
                    item: item.Snapshot(),
                    load_type: FrameLoadType::Standard,
                },
            );
        }
        assert!(tab.can_go_back());
        assert!(!tab.can_go_forward());
        assert!(tab.go_to_offset(1).is_none());

        let back = |tab: &mut Tab<Handle>| {
            let effect = tab.go_to_offset(-1).unwrap();
            let intent = NavigationIntent {
                record: false,
                focus_address: false,
            };
            let request = tab
                .navigate(*effect.load.unwrap(), intent)
                .unwrap()
                .unwrap();
            tab.begin_navigation(request, intent, false);
            assert!(tab.waiting_for_layout());
            assert_eq!(tab.status().location, "https://first.test/");
            assert!(!tab.can_go_back());
            assert!(tab.can_go_forward());
        };

        back(tab);
        let forward = tab.go_to_offset(1).unwrap();
        assert!(forward.restored && forward.load.is_none());
        assert_eq!(tab.status().location, "https://second.test/");
        back(tab);
        let reload = tab.reload();
        assert!(reload.restored);
        let request = reload.load.unwrap();
        assert_eq!(request.url, "https://second.test/");
        assert!(request.navigation.unwrap().load_type.IsReload());
        back(tab);
        assert!(tab.stop_loading());
        assert!(!tab.status().loading);
        assert_eq!(tab.status().location, "https://second.test/");
        assert!(tabs.waiting_for_layout().is_empty());
    }

    #[test]
    fn failure_of_a_provisional_page_keeps_the_next_navigation_but_stop_cancels_it() {
        let mut tab = Tab::<Handle>::new(1);
        let intent = NavigationIntent {
            record: true,
            focus_address: false,
        };
        let request = || URLRequest {
            url: "https://next.test/".into(),
            ..Default::default()
        };
        tab.begin_navigation(request(), intent, false);
        let token = tab.contents.prepare_navigation(0, request(), intent);
        assert!(tab.discard_pending());
        assert!(tab.resume_navigation(0, Some(token)).is_some());

        tab.begin_navigation(request(), intent, false);
        let token = tab.contents.prepare_navigation(0, request(), intent);
        assert!(tab.stop_loading());
        assert!(tab.resume_navigation(0, Some(token)).is_none());
    }

    #[test]
    fn failed_outgoing_page_does_not_replace_the_pending_title() {
        let mut tab = Tab::<()>::new(1);
        let request = URLRequest::default();
        let first = tab
            .contents
            .begin_navigation(request.clone(), "about:blank".into(), "First".into());
        tab.contents.attach_pending_page(first, ()).unwrap();
        tab.contents.commit_pending_navigation(first);
        let next =
            tab.contents
                .begin_navigation(request, "https://next.test/".into(), "Next".into());

        tab.mark_page_failed();
        assert_eq!(tab.contents.status.title, "Next");
        assert!(tab.contents.status.loading);
        assert!(tab.contents.discard_pending_navigation(next));
        assert_eq!(tab.contents.status.title, "Page error");
        assert!(!tab.contents.status.loading);
    }

    #[test]
    fn tab_activation_restores_the_edit_and_direction_without_leaking_to_new_tab() {
        use interaction::queries::TextControlSelectionSnapshot as Selection;
        let mut tabs = crate::controller::tabs::Tabs::<()>::new();
        let original = tabs.active.id;
        let tab = &mut tabs.active;
        tab.fixture().status.location = "https://example.test".into();
        let selection = Selection {
            start: 1,
            end: 3,
            backward: true,
        };
        tab.edit_address("a🙂b".into(), selection);
        assert!(!tab.omnibox.location_changed());
        let second = tabs.add();
        tabs.active.omnibox.reset(true);
        let new_tab = tabs
            .active
            .omnibox
            .presentation((second, 1), &tabs.active.status().location);
        assert_eq!(new_tab.value, "");
        assert_eq!(new_tab.selection, Some(Selection { start: 0, end: 0, backward: true }));
        assert!(tabs.activate(original));
        let tab = &mut tabs.active;
        tab.omnibox.restore();
        let state = tab
            .omnibox
            .presentation((original, 1), &tab.status().location);
        assert_eq!(state.value, "a🙂b");
        assert_eq!(state.selection, Some(selection));
        tab.omnibox.focus_all();
        assert_eq!(
            tab.omnibox
                .presentation((original, 1), &tab.status().location)
                .selection,
            Some(Selection { start: 0, end: 4, backward: true })
        );
    }
}
