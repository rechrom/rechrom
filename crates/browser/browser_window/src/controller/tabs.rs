//! Tab-strip state belongs to the embedding. The WebContents it holds can
//! also be used independently of browser chrome.
use super::{
    chrome,
    page::{Command, Handle, Params, TabServices},
    page_presentation::Document,
    viewport::{ResizeRequest, Viewport, WindowGeometry},
};
use base_containers::FlatMap;
use browser::page::{NavigationHostMetadata, NavigationTarget};
use foundation::StableSort;
use interaction::input_events::Offset;
use loader::network::URLRequest;
use navigation_history::FrameLoadType;
use web_contents::{NavigationController, PageStatus, SessionStorageNamespace, WebContents};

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
    pub contents: WebContents<P, NavigationHostMetadata, NavigationIntent>,
    pub omnibox: crate::controller::chrome::omnibox::OmniboxState,
    pub favicon: Option<image_resource::ImmutableImageBitmap>,
    /// Last widget size synchronized to this tab, retained while hidden.
    pub viewport: Option<Viewport>,
    pub title_node_id: Option<u64>,
    pub metadata_nodes: usize,
    pub metadata_sequence: u64,
}

impl<P> Tab<P> {
    fn new(id: u64) -> Self {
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
            title_node_id: None,
            metadata_nodes: 0,
            metadata_sequence: 0,
        }
    }

    fn mark_page_failed(&mut self) {
        // An error can unblock a deferred navigation before the window
        // reports it. The pending address still belongs to the new load.
        let status = self.contents.primary_status_mut();
        status.loading = false;
        status.title = "Page error".into();
        self.favicon = None;
    }

    pub fn pages(&self) -> impl Iterator<Item = &P> {
        self.contents
            .primary_page()
            .into_iter()
            .chain(self.contents.pending_page())
    }
}

impl Tab<Handle> {
    /// Keep the current Page until its UpdateState reply. A tab without a
    /// functioning producer can begin the navigation synchronously.
    pub fn prepare_navigation(
        &mut self,
        request: URLRequest,
        intent: NavigationIntent,
    ) -> Option<URLRequest> {
        let Some(page) = self.contents.primary_page().filter(|page| !page.failed()) else {
            return Some(request);
        };
        let token = self
            .contents
            .prepare_navigation(page.document.1, request, intent);
        self.contents
            .primary_page()
            .expect("preparation keeps the current Page")
            .send(Command::PrepareNavigation { token });
        None
    }

    /// Record the display URL before translating an internal navigation to
    /// the data document that supplies its HTML.
    pub fn begin_navigation(
        &mut self,
        request: &mut URLRequest,
        location: &str,
        intent: NavigationIntent,
        expandable: bool,
    ) -> Document {
        let load = if intent.record {
            FrameLoadType::Standard
        } else {
            FrameLoadType::ReplaceCurrentItem
        };
        self.contents.controller.prepare_navigation(request, load);
        let generation =
            self.contents
                .begin_navigation(request, location.to_owned(), location_title(location));
        self.omnibox.reset(intent.focus_address);
        request.url = match location {
            "about:home" => chrome::home_url(!expandable),
            "about:blank" => chrome::data_url("<!doctype html><html><body></body></html>"),
            _ => location.to_owned(),
        };
        (self.id, generation)
    }

    /// Each navigation inherits this WebContents' session storage and inspector.
    pub(super) fn pending_page_params(
        &self,
        generation: u64,
        request: URLRequest,
        viewport: Viewport,
        origin: Offset,
        geometry: &WindowGeometry,
        preferences: browser::PagePreferences,
    ) -> Params {
        Params {
            tab: Some(TabServices {
                session_storage: self.contents.session_storage().clone(),
                #[cfg(feature = "cdp")]
                inspector: self.inspector.clone(),
            }),
            preferences,
            document: (self.id, generation),
            url: self.contents.status.location.clone(),
            initial_title: self.contents.status.title.clone(),
            viewport,
            request,
            screen: geometry.display.screen,
            insets: geometry.tab_insets(viewport, origin),
            transparent: std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() == Ok("1"),
        }
    }

    pub fn attach_pending(
        &mut self,
        generation: u64,
        page: Handle,
        viewport: Viewport,
        active: bool,
    ) -> std::io::Result<()> {
        if !active {
            page.visible(false);
            page.send(Command::Active(false));
        }
        self.contents
            .attach_pending_page(generation, page)
            .map_err(|_| std::io::Error::other("navigation no longer pending"))?;
        self.viewport = Some(viewport);
        Ok(())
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
        if let Some(page) = self.contents.primary_page() {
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

/// The host reserves an actual browsing context before the source anchor
/// continuation resumes. A later navigation consumes this exact target;
/// neither phase reconstructs the destination from a URL or a tab selection.
struct AuxiliaryNavigationTarget {
    source: Document,
    tab_id: u64,
    host: browser::page::NavigationHostMetadata,
}

pub struct Tabs<P> {
    pub active: Tab<P>,
    background: Vec<Tab<P>>,
    next_id: u64,
    auxiliary: FlatMap<u64, AuxiliaryNavigationTarget>,
}
impl<P> Tabs<P> {
    pub fn new() -> Self {
        Self {
            active: Tab::new(1),
            background: Vec::new(),
            next_id: 2,
            auxiliary: FlatMap::new(),
        }
    }
    pub fn get(&self, id: u64) -> Option<&Tab<P>> {
        if self.active.id == id {
            Some(&self.active)
        } else {
            self.background.iter().find(|tab| tab.id == id)
        }
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Tab<P>> {
        if self.active.id == id {
            Some(&mut self.active)
        } else {
            self.background.iter_mut().find(|tab| tab.id == id)
        }
    }

    pub fn add(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let old = std::mem::replace(&mut self.active, Tab::new(id));
        self.background.push(old);
        id
    }
    pub fn add_background(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.background.push(Tab::new(id));
        id
    }
    pub fn activate(&mut self, id: u64) -> bool {
        let Some(index) = self.background.iter().position(|tab| tab.id == id) else {
            return false;
        };
        std::mem::swap(&mut self.active, &mut self.background[index]);
        true
    }
    pub fn is_only(&self, id: u64) -> bool {
        self.active.id == id && self.background.is_empty()
    }
    // Return true when the visible tab changed. The native host owns the
    // final-tab/window decision, so the collection never fabricates a
    // replacement tab when the active tab is the last one.
    pub fn close(&mut self, id: u64) -> bool {
        self.auxiliary
            .retain(|_, target| target.source.0 != id && target.tab_id != id);
        if id != self.active.id {
            if let Some(index) = self.background.iter().position(|tab| tab.id == id) {
                self.background.remove(index);
            }
            return false;
        }
        if self.background.is_empty() {
            return false;
        }
        // TabStripModel::GetNextExpandedActiveTab (tab_strip_model.cc:
        // 3485-3517). In our flat strip, take the first tab to the right,
        // then the last to the left. IDs follow strip order, with gaps.
        if let Some(index) = self
            .background
            .iter()
            .enumerate()
            .min_by_key(|(_, tab)| (tab.id < id, tab.id.abs_diff(id)))
            .map(|(i, _)| i)
        {
            self.active = self.background.remove(index);
        }
        true
    }
    pub fn len(&self) -> usize {
        1 + self.background.len()
    }

    pub fn cycle_target(&self, delta: isize) -> u64 {
        let tabs = self.ordered();
        let index = tabs
            .iter()
            .position(|tab| tab.id == self.active.id)
            .unwrap();
        tabs[(index as isize + delta).rem_euclid(tabs.len() as isize) as usize].id
    }

    pub fn target(&self, source: Document, target: &NavigationTarget) -> Option<u64> {
        match target {
            NavigationTarget::Named(name) => self.named(name),
            NavigationTarget::SelfFrame | NavigationTarget::Parent | NavigationTarget::Top => {
                Some(source.0)
            }
            NavigationTarget::NewContext => None,
        }
    }

    pub fn reserve_target(
        &mut self,
        request_id: u64,
        source: Document,
        tab_id: u64,
        mut host: NavigationHostMetadata,
    ) {
        host.auxiliary_target = Some(request_id);
        let tab = self
            .get_mut(tab_id)
            .expect("reserved browsing context exists");
        tab.contents.navigation_host = Some(host.clone());
        self.auxiliary.insert(
            request_id,
            AuxiliaryNavigationTarget {
                source,
                tab_id,
                host,
            },
        );
    }

    /// Consume only the originating document's reservation. A closed target
    /// or a retired source must never cause a second tab to be opened.
    pub fn take_target(&mut self, source: Document, request_id: u64) -> Option<u64> {
        if self.auxiliary.get(&request_id)?.source != source {
            return None;
        }
        let target = self.auxiliary.remove(&request_id)?;
        let tab = self.get_mut(target.tab_id)?;
        tab.contents.navigation_host = Some(target.host);
        Some(target.tab_id)
    }

    fn retire_document(&mut self, document: Document) {
        self.auxiliary.retain(|_, target| target.source != document);
    }

    /// The first matching context in strip order wins, even after activation
    /// swaps two entries in the backing storage.
    fn named(&self, name: &str) -> Option<u64> {
        self.background
            .iter()
            .chain(std::iter::once(&self.active))
            .filter(|tab| tab.contents.name == name)
            .map(|tab| tab.id)
            .min()
    }

    pub fn take_pending_requests(&mut self) -> Vec<(Document, URLRequest)> {
        std::iter::once(&mut self.active)
            .chain(&mut self.background)
            .filter_map(|tab| {
                let (generation, request) = tab.contents.take_pending_request()?;
                Some(((tab.id, generation), request))
            })
            .collect()
    }

    /// Window-wide updates visit both committed and provisional Pages.
    pub fn pages(&self) -> impl Iterator<Item = &P> {
        self.active
            .pages()
            .chain(self.background.iter().flat_map(Tab::pages))
    }

    pub fn ordered(&self) -> Vec<&Tab<P>> {
        let mut tabs: Vec<_> = self
            .background
            .iter()
            .chain(std::iter::once(&self.active))
            .collect();
        tabs.stable_sort_by_key(|tab| tab.id);
        tabs
    }
}

/// A successful first commit has no outgoing Page. A stale or unbound
/// destination cannot produce a commit at all.
pub(super) struct PageCommit {
    pub previous: Option<Handle>,
    pub hold_previous: bool,
}

impl Tabs<Handle> {
    /// The outgoing handle stays alive until the root and input router
    /// release it. A first commit has no previous surface to hold.
    pub fn commit_pending(&mut self, document: Document, url: &str) -> Option<PageCommit> {
        let active = self.active.id == document.0;
        let tab = self.get_mut(document.0)?;
        if tab.contents.pending_page()?.document != document {
            return None;
        }
        // ContentFaviconDriver::DidFinishNavigation keeps the old icon until commit.
        let hold = active && tab.contents.can_hold_previous_paint(url);
        tab.favicon = None;
        let previous = tab.contents.commit_pending_navigation(document.1);
        if let Some(page) = &previous {
            self.retire_document(page.document);
        }
        Some(PageCommit {
            previous,
            hold_previous: hold,
        })
    }

    /// Retire that producer's auxiliary requests even if the tab has since
    /// committed a different Page. Only the matching primary can change UI.
    pub fn fail_primary(&mut self, document: Document) -> bool {
        self.retire_document(document);
        let Some(tab) = self.get_mut(document.0) else {
            return false;
        };
        if !tab
            .contents
            .primary_page()
            .is_some_and(|page| page.document == document)
        {
            return false;
        }
        tab.mark_page_failed();
        true
    }

    /// Queued events must still belong to the current document generation.
    pub fn primary_page(&self, document: Document) -> Option<&Handle> {
        self.get(document.0)?
            .contents
            .primary_page()
            .filter(|page| page.document == document)
    }

    pub fn background_page(&self, document: Document) -> Option<&Handle> {
        if self.active.id == document.0 {
            return None;
        }
        self.primary_page(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_outgoing_page_does_not_replace_the_pending_title() {
        let mut tab = Tab::<()>::new(1);
        let request = URLRequest::default();
        let first = tab
            .contents
            .begin_navigation(&request, "about:blank".into(), "First".into());
        tab.contents.attach_pending_page(first, ()).unwrap();
        tab.contents.commit_pending_navigation(first);
        let next =
            tab.contents
                .begin_navigation(&request, "https://next.test/".into(), "Next".into());

        tab.mark_page_failed();
        assert_eq!(tab.contents.status.title, "Next");
        assert!(tab.contents.status.loading);
        assert!(tab.contents.discard_pending_navigation(next));
        assert_eq!(tab.contents.status.title, "Page error");
        assert!(!tab.contents.status.loading);
    }

    #[test]
    fn closing_selects_the_right_neighbor_even_across_a_gap() {
        let mut tabs = Tabs::<()>::new();
        let second = tabs.add();
        let third = tabs.add_background();
        let fourth = tabs.add_background();
        assert!(!tabs.close(third));
        assert_eq!(tabs.active.id, second);
        assert!(tabs.close(second));
        assert_eq!(tabs.active.id, fourth);
        assert!(tabs.close(fourth));
        assert_eq!(tabs.active.id, 1);
    }

    #[test]
    fn inactive_tab_retains_owned_document_history_and_order() {
        let mut tabs = Tabs::<Box<String>>::new();
        tabs.active.contents = WebContents::new(
            Some(Box::new("first document".into())),
            PageStatus::default(),
            NavigationController::default(),
            SessionStorageNamespace::new(),
        );
        let identity = tabs.active.contents.primary_page().unwrap().as_ref() as *const String;
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetURL("https://first.test".into());
        tabs.active
            .contents
            .commit_history(item.Snapshot(), FrameLoadType::Standard);
        tabs.active.contents.status.location = "https://first.test".into();
        let second = tabs.add();
        tabs.active.contents = WebContents::new(
            Some(Box::new("second document".into())),
            PageStatus::default(),
            NavigationController::default(),
            SessionStorageNamespace::new(),
        );
        assert!(tabs.activate(1));
        assert_eq!(
            tabs.active.contents.primary_page().unwrap().as_ref() as *const String,
            identity
        );
        assert_eq!(
            tabs.active.contents.controller.history()[0].url,
            "https://first.test"
        );
        assert_eq!(tabs.active.contents.status.location, "https://first.test");
        assert_eq!(
            tabs.ordered().iter().map(|tab| tab.id).collect::<Vec<_>>(),
            [1, second]
        );
        assert!(!tabs.activate(999));
        assert_eq!(tabs.active.id, 1);
        assert!(tabs.close(1));
        assert_eq!(tabs.active.id, second);
        assert_eq!(
            tabs.active.contents.primary_page().map(|s| s.as_str()),
            Some("second document")
        );
        assert!(tabs.is_only(second));
        assert!(!tabs.close(second));
        assert_eq!(tabs.active.id, second);
        assert_eq!(
            tabs.active.contents.primary_page().map(|s| s.as_str()),
            Some("second document")
        );
        assert!(tabs.background.is_empty());
    }
}
