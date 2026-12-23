//! Tab-strip state belongs to the embedding. The WebContents it holds can
//! also be used independently of browser chrome.
use browser::{web_contents::PageStatus, WebContents};

pub struct Tab<P> {
    pub id: u64,
    pub contents: WebContents<P>,
    pub omnibox: crate::chrome::omnibox::OmniboxState,
    pub favicon: Option<image_resource::ImmutableImageBitmap>,
    pub viewport: Option<crate::engine::Viewport>,
    pub title_node_id: Option<u64>,
    pub metadata_nodes: usize,
    pub metadata_sequence: u64,
}

impl<P> Tab<P> {
    fn new(id: u64) -> Self {
        Self {
            id,
            contents: WebContents::new(
                None,
                PageStatus {
                    location: "about:home".into(),
                    title: "New tab".into(),
                    loading: false,
                },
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
        tabs.sort_by_key(|tab| tab.id);
        tabs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navigation_history::FrameLoadType;
    use std::sync::Arc;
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
    fn child_commits_keep_distinct_joint_entries_with_one_root_frame_item() {
        let frame = |url: &str| {
            let item = navigation_history::HistoryItemOwner::Create();
            item.SetURL(url.into());
            item.Snapshot()
        };
        let mut first = frame("https://root.test/");
        Arc::make_mut(&mut first).children = vec![navigation_history::ChildHistoryItemSnapshot {
            unique_name: "child".into(),
            item: frame("https://child.test/first"),
        }]
        .into();
        let mut tab = WebContents::<()>::new(None, PageStatus::default());
        tab.commit_history(first, FrameLoadType::Standard);
        let first = tab.history()[0].clone();
        let mut second = first.clone();
        Arc::make_mut(&mut second).children = vec![navigation_history::ChildHistoryItemSnapshot {
            unique_name: "child".into(),
            item: frame("https://child.test/second"),
        }]
        .into();
        tab.commit_child_history(second, FrameLoadType::Standard);
        let second = tab.history()[1].clone();
        assert_eq!(first.item_sequence_number, second.item_sequence_number);
        assert_ne!(first.session_entry_id, second.session_entry_id);
        assert_eq!((tab.history_index(), tab.history().len()), (1, 2));

        let mut request = loader::network::URLRequest::default();
        tab.prepare_navigation(&mut request, FrameLoadType::BackForward);
        request.navigation.as_mut().unwrap().history_item = Some(first.clone());
        tab.prepare_navigation(&mut request, FrameLoadType::BackForward);
        assert!(request.navigation.as_ref().unwrap().back_entries.is_empty());
        assert_eq!(
            request.navigation.as_ref().unwrap().forward_entries[0].session_entry_id,
            second.session_entry_id
        );
        let generation = tab.begin_navigation(&request, request.url.clone(), String::new());
        assert_eq!(tab.current_history_index(), 0);
        tab.discard_pending_navigation(generation);

        tab.commit_child_history(first.clone(), FrameLoadType::BackForward);
        assert_eq!(tab.history_index(), 0);
        tab.commit_child_history(first.clone(), FrameLoadType::ReplaceCurrentItem);
        assert_eq!((tab.history_index(), tab.history().len()), (0, 2));
        assert_eq!(tab.history()[0].session_entry_id, first.session_entry_id);
        tab.commit_child_history(second, FrameLoadType::BackForward);
        assert_eq!(tab.history_index(), 1);
        tab.commit_child_history(first.clone(), FrameLoadType::BackForward);
        let mut replacement = first.clone();
        Arc::make_mut(&mut replacement).children =
            vec![navigation_history::ChildHistoryItemSnapshot {
                unique_name: "child".into(),
                item: frame("https://child.test/new"),
            }]
            .into();
        tab.commit_child_history(replacement, FrameLoadType::Standard);
        assert_eq!((tab.history_index(), tab.history().len()), (1, 2));
        assert_eq!(
            tab.history()[0].children[0].item.url,
            "https://child.test/first"
        );
        assert_eq!(
            tab.history()[1].children[0].item.url,
            "https://child.test/new"
        );
    }
    #[test]
    fn committed_snapshots_preserve_identity_across_navigation_and_traversal() {
        let snapshot = |url: &str| {
            let owner = navigation_history::HistoryItemOwner::Create();
            owner.SetURL(url.into());
            owner.Snapshot()
        };
        let first = snapshot("https://first.test");
        let second = snapshot("https://second.test");
        let mut tab = WebContents::new(
            Some(Box::new(String::from("third committed document"))),
            PageStatus::default(),
        );
        tab.commit_history(first.clone(), FrameLoadType::Standard);
        let first = tab.history()[0].clone();
        tab.commit_history(second.clone(), FrameLoadType::Standard);
        let second = tab.history()[1].clone();

        let mut request = loader::network::URLRequest::default();
        tab.prepare_navigation(&mut request, FrameLoadType::Standard);
        let metadata = request.navigation.as_ref().unwrap();
        assert!(Arc::ptr_eq(&metadata.back_entries[0], &first));
        assert!(Arc::ptr_eq(&metadata.back_entries[1], &second));
        assert!(metadata.forward_entries.is_empty());

        let mut traversal = loader::network::URLRequest::default();
        tab.prepare_navigation(&mut traversal, FrameLoadType::BackForward);
        traversal.navigation.as_mut().unwrap().history_item = Some(first.clone());
        tab.prepare_navigation(&mut traversal, FrameLoadType::BackForward);
        let metadata = traversal.navigation.as_ref().unwrap();
        assert!(metadata.back_entries.is_empty());
        assert!(Arc::ptr_eq(&metadata.forward_entries[0], &second));
        tab.commit_history(first.clone(), FrameLoadType::BackForward);
        assert_eq!(tab.history_index(), 0);

        let replacement = navigation_history::HistoryItemOwner::Restore(&first);
        replacement.SetURL("https://first.test#replacement".into());
        let replacement = replacement.Snapshot();
        tab.commit_history(replacement.clone(), FrameLoadType::ReplaceCurrentItem);
        let replacement = tab.history()[0].clone();
        assert_eq!(first.url, "https://first.test");
        assert!(Arc::ptr_eq(&tab.history()[0], &replacement));
        assert_eq!(tab.history().len(), 2);

        let third = snapshot("https://third.test");
        tab.commit_history(third.clone(), FrameLoadType::Standard);
        let third = tab.history()[1].clone();
        assert_eq!(tab.history().len(), 2);
        assert!(Arc::ptr_eq(&tab.history()[1], &third));
        let mut reload = loader::network::URLRequest::default();
        tab.prepare_navigation(&mut reload, FrameLoadType::Reload);
        let metadata = reload.navigation.as_ref().unwrap();
        assert!(Arc::ptr_eq(metadata.history_item.as_ref().unwrap(), &third));
        assert!(Arc::ptr_eq(&metadata.back_entries[0], &replacement));
        assert!(metadata.forward_entries.is_empty());

        let refreshed = navigation_history::HistoryItemOwner::Restore(&third);
        refreshed.SetDocumentState(vec![std::rc::Rc::<[u16]>::from([65u16])]);
        let refreshed = refreshed.Snapshot();
        tab.update_history_state(refreshed.clone());
        let refreshed = tab.history()[1].clone();
        assert_eq!(tab.history_index(), 1);
        assert_eq!(tab.history().len(), 2);
        tab.prepare_navigation(&mut reload, FrameLoadType::Reload);
        assert!(Arc::ptr_eq(
            reload
                .navigation
                .as_ref()
                .unwrap()
                .history_item
                .as_ref()
                .unwrap(),
            &refreshed,
        ));

        let committed_identity = tab.primary_page().unwrap().as_ref() as *const String;
        tab.status.location = third.url.clone();
        tab.status.title = "Third document".into();
        let mut new_navigation = loader::network::URLRequest {
            url: "https://slow.test".into(),
            ..Default::default()
        };
        tab.prepare_navigation(&mut new_navigation, FrameLoadType::Standard);
        let generation =
            tab.begin_navigation(&new_navigation, new_navigation.url.clone(), String::new());
        assert_eq!(generation, 1);
        tab.attach_pending_page(generation, Box::new("uncommitted new document".into()))
            .unwrap();
        assert_eq!(tab.history().len(), 2);
        assert_eq!(tab.current_history_index(), 1);
        assert_eq!(tab.history_index_for_offset(-1), Some(0));
        assert_eq!(tab.history_index_for_offset(1), None);

        // Replacing a pending new URL with Back uses an existing entry index,
        // while retaining the original committed Page for cancellation.
        let generation = tab.begin_navigation(&traversal, traversal.url.clone(), String::new());
        assert_eq!(generation, 2);
        // An outgoing producer can arrive after the next request. Neither
        // attaching it nor a premature commit may consume the new slot.
        assert!(tab
            .attach_pending_page(1, Box::new("stale".into()))
            .is_err());
        assert!(tab.commit_pending_navigation(generation).is_none());
        assert_eq!(tab.pending_generation(), Some(generation));
        tab.attach_pending_page(
            generation,
            Box::new("uncommitted traversal document".into()),
        )
        .unwrap();
        tab.update_history_state(refreshed);
        assert_eq!(tab.pending_generation(), Some(2));
        assert_eq!(tab.history_index(), 1);
        assert_eq!(tab.current_history_index(), 0);
        assert_eq!(tab.history_index_for_offset(-1), None);
        assert_eq!(tab.history_index_for_offset(1), Some(1));
        assert!(!tab.discard_pending_navigation(1));
        assert!(tab.commit_pending_navigation(1).is_none());
        assert_eq!(
            tab.primary_page().unwrap().as_ref() as *const String,
            committed_identity
        );
        assert!(tab.discard_pending_navigation(2));
        assert_eq!(tab.status.location, third.url);
        assert_eq!(tab.status.title, "Third document");
        assert!(!tab.status.loading);
        assert_eq!(tab.current_history_index(), 1);
        assert_eq!(tab.document_generation(), 2);
        assert_eq!(
            tab.primary_page().unwrap().as_ref() as *const String,
            committed_identity
        );
        assert_eq!(tab.history().len(), 2);

        let generation = tab.begin_navigation(&traversal, traversal.url.clone(), String::new());
        assert_eq!(generation, 3);
        tab.attach_pending_page(generation, Box::new("first committed document".into()))
            .unwrap();
        let previous = tab.commit_pending_navigation(3).unwrap();
        assert_eq!(previous.as_ref() as *const String, committed_identity);
        tab.commit_history(replacement, FrameLoadType::BackForward);
        assert_eq!(tab.history_index(), 0);
        assert_eq!(tab.history().len(), 2);
        assert!(tab.pending_generation().is_none());
    }

    #[test]
    fn inactive_tab_retains_owned_document_history_and_order() {
        let mut tabs = Tabs::<Box<String>>::new();
        tabs.active.contents = WebContents::new(
            Some(Box::new("first document".into())),
            PageStatus::default(),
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
        );
        assert!(tabs.activate(1));
        assert_eq!(
            tabs.active.contents.primary_page().unwrap().as_ref() as *const String,
            identity
        );
        assert_eq!(tabs.active.contents.history()[0].url, "https://first.test");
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
