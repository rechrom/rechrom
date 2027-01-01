//! The tab strip owns selection, ordering and auxiliary browsing contexts.
use super::{
    page::Handle,
    tab::{PageCommit, Tab},
};
use window_compositor::Document;
use base_containers::FlatMap;
use browser::page::{NavigationHostMetadata, NavigationTarget};
use foundation::StableSort;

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
        tab.set_navigation_host(Some(host.clone()));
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
        tab.set_navigation_host(Some(target.host));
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
            .filter(|tab| tab.name() == name)
            .map(|tab| tab.id)
            .min()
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

impl browser_ui::Tabs for Tabs<Handle> {
    fn active(&self) -> browser_ui::Tab<'_> { self.active.ui() }
    fn count(&self) -> usize { self.len() }

    fn ordered(&self) -> Vec<browser_ui::Tab<'_>> {
        let mut tabs: Vec<_> = self.background.iter().chain([&self.active]).map(Tab::ui).collect();
        tabs.stable_sort_by_key(|tab| tab.document.0);
        tabs
    }
}

impl Tabs<Handle> {
    pub fn waiting_for_layout(&self) -> Vec<u64> {
        std::iter::once(&self.active)
            .chain(&self.background)
            .filter(|tab| tab.waiting_for_layout())
            .map(|tab| tab.id)
            .collect()
    }

    /// The outgoing handle stays alive until the root and input router
    /// release it. A first commit has no previous surface to hold.
    pub(super) fn commit_pending(&mut self, document: Document, url: &str) -> Option<PageCommit> {
        let active = self.active.id == document.0;
        let commit = self
            .get_mut(document.0)?
            .commit_pending(document, url, active)?;
        if let Some(page) = &commit.previous {
            self.retire_document(page.document);
        }
        Some(commit)
    }

    /// Retire that producer's auxiliary requests even if the tab has since
    /// committed a different Page. Only the matching primary can change UI.
    pub fn fail_primary(&mut self, document: Document) -> bool {
        self.retire_document(document);
        let Some(tab) = self.get_mut(document.0) else {
            return false;
        };
        if !tab
            .primary_page()
            .is_some_and(|page| page.document == document)
        {
            return false;
        }
        tab.mark_page_failed();
        true
    }

    /// Queued events must still belong to the current document generation.
    pub fn is_pending(&self, document: Document) -> bool {
        self.get(document.0)
            .is_some_and(|tab| tab.is_pending(document.1))
    }

    pub fn primary_page(&self, document: Document) -> Option<&Handle> {
        self.get(document.0)?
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
    use navigation_history::FrameLoadType;
    use web_contents::{NavigationController, PageStatus, SessionStorageNamespace, WebContents};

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
        *tabs.active.fixture() = WebContents::new(
            Some(Box::new("first document".into())),
            PageStatus::default(),
            NavigationController::default(),
            SessionStorageNamespace::new(),
        );
        let identity = tabs.active.primary_page().unwrap().as_ref() as *const String;
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetURL("https://first.test".into());
        tabs.active
            .fixture()
            .commit_history(item.Snapshot(), FrameLoadType::Standard);
        let second = tabs.add();
        *tabs.active.fixture() = WebContents::new(
            Some(Box::new("second document".into())),
            PageStatus::default(),
            NavigationController::default(),
            SessionStorageNamespace::new(),
        );
        assert!(tabs.activate(1));
        assert_eq!(
            tabs.active.primary_page().unwrap().as_ref() as *const String,
            identity
        );
        assert_eq!(tabs.active.fixture().history()[0].url, "https://first.test");
        assert_eq!(tabs.active.status().location, "https://first.test");
        assert_eq!(
            tabs.ordered().iter().map(|tab| tab.id).collect::<Vec<_>>(),
            [1, second]
        );
        assert!(!tabs.activate(999));
        assert_eq!(tabs.active.id, 1);
        assert!(tabs.close(1));
        assert_eq!(tabs.active.id, second);
        assert_eq!(
            tabs.active.primary_page().map(|s| s.as_str()),
            Some("second document")
        );
        assert!(tabs.is_only(second));
        assert!(!tabs.close(second));
        assert_eq!(tabs.active.id, second);
        assert_eq!(
            tabs.active.primary_page().map(|s| s.as_str()),
            Some("second document")
        );
        assert!(tabs.background.is_empty());
    }
}
