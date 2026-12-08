//! The Page's session-history publication (WebLocalFrameClient::
//! DidUpdateCurrentHistoryItem / DidCommitNavigation with the history item):
//! the main frame's current HistoryItem snapshotted with its child frames'
//! items and handed to the host.
use super::*;
use navigation_history::HistoryItemOwner as HistoryItem;
use navigation_history::FrameLoadType;

#[allow(non_snake_case)]
impl PageState {
    /// HistoryItem of the main frame's DocumentLoader, with every child
    /// frame's item, as one snapshot.
    pub(super) fn SnapshotCurrentHistoryItem(
        &self,
        item: &HistoryItem,
    ) -> Arc<navigation_history::HistoryItemSnapshot> {
        let domain = self.FrameTree();
        domain.SnapshotHistoryItem(item, domain.root)
    }
    /// LocalFrameClient::DidUpdateCurrentHistoryItem for the main frame.
    pub(super) fn SaveHistoryState(&self) {
        let Some(item) = self.DocumentLoaderNavigation().CurrentHistoryItem() else {
            return;
        };
        let snapshot = self.SnapshotCurrentHistoryItem(&item);
        self.FrameTree()
            .main_frame
            .WebClient()
            .borrow_mut()
            .DidUpdateHistoryState(snapshot);
    }
    /// A child frame committed: the Page's history item changes with it
    /// (RenderFrameHostImpl's subframe history entry); a standard load adds
    /// a session-history entry.
    pub(super) fn PublishChildHistory(&self, load: FrameLoadType) {
        let Some(item) = self.DocumentLoaderNavigation().CurrentHistoryItem() else {
            return;
        };
        let snapshot = self.SnapshotCurrentHistoryItem(&item);
        self.FrameTree()
            .main_frame
            .WebClient()
            .borrow_mut()
            .DidCommitChildHistory(snapshot, load);
        if load == FrameLoadType::Standard {
            let domain = self.FrameTree();
            domain.session_entry_id.set(None);
            let mut state = domain.session_history_state.get();
            state.IncreaseHistoryListFromNavigation();
            domain.SetMirrorHistoryState(state);
        }
    }
}
