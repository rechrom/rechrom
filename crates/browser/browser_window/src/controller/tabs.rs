//! Tab-strip state belongs to the embedding. The WebContents it holds can
//! also be used independently of browser chrome.
use foundation::StableSort;
use web_contents::{NavigationController, PageStatus, SessionStorageNamespace, WebContents};

/// UI choices retained across the outgoing document's UpdateState.
pub struct NavigationIntent {
    pub record: bool,
    pub focus_address: bool,
}

pub struct Tab<P> {
    pub page_id: crate::PageId,
    #[cfg(feature = "cdp")]
    pub inspector: std::sync::Arc<crate::inspection::Inspector>,
    pub id: u64,
    pub contents: WebContents<P, browser::page::NavigationHostMetadata, NavigationIntent>,
    pub omnibox: crate::controller::chrome::omnibox::OmniboxState,
    pub favicon: Option<image_resource::ImmutableImageBitmap>,
    /// Last widget size synchronized to this tab, retained while hidden.
    pub viewport: Option<crate::controller::engine::Viewport>,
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
}

pub struct Tabs<P> {
    pub active: Tab<P>,
    pub background: Vec<Tab<P>>,
    next_id: u64,
}
impl<P> Tabs<P> {
    pub fn new() -> Self {
        Self {
            active: Tab::new(1),
            background: Vec::new(),
            next_id: 2,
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

#[cfg(test)]
mod tests {
    use super::*;
    use navigation_history::FrameLoadType;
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
