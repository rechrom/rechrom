//! The frame side of joint history. WebContents selects entries through
//! NavigationController. Here each FrameNavigationEntry tree is matched to
//! live frames with RenderFrameImpl's UniqueNameHelper adapter (content/browser/renderer_host/
//! navigation_controller_impl.cc, content/renderer/render_frame_impl.cc).
//! It is content/browser in Chromium, not Blink core, so it stays assembly:
//! Blink's per-frame half (HistoryItem, DocumentLoader same-document commit)
//! is the frame's FrameLoader's. Every frame takes the same path: its
//! `FrameSessionHistory` holds its match state, its `LocalFrameClientImpl`
//! snapshots and publishes its items, and a traversal reaches each frame's
//! Window (same document) or FrameLoader (scriptless same document, or a
//! cross-document traversal). Only immutable history values leave a Page;
//! live child Documents and their lazy FormController owners stay in frames.
use super::local_frame::LocalFrame;
use super::local_frame_client::LocalFrameClientImpl;
use super::*;
use loader::LocalFrameClient as _;
use super::unique_name::{FrameAdapter, IsFramePath, UniqueNameHelper};
use navigation_history::{
    ChildHistoryItemSnapshot, FrameLoadType, HistoryItemOwner, HistoryItemSnapshot,
};

/// A frame's session-history match state (content's FrameNavigationEntry
/// for this frame): the history item a pending child navigation restores
/// and the item tree its committed Document restored from.
#[derive(Default)]
pub(super) struct FrameSessionHistory {
    pub(super) pending_history_restore: Option<Arc<HistoryItemSnapshot>>,
    pub(super) committed_history_restore: Option<Arc<HistoryItemSnapshot>>,
}

/// RenderFrameImpl's UniqueNameFrameAdapter over the frame tree.
struct FrameNameAdapter<'a> {
    domain: &'a LocalFrame,
    parent: u64,
    current: Option<u64>,
}
impl FrameAdapter for FrameNameAdapter<'_> {
    fn IsCandidateUnique(&self, name: &str) -> bool {
        !self.domain.Descendants().into_iter().any(|frame| {
            Some(frame.state.Identity()) != self.current
                && frame.unique_name.borrow().Value() == name
        })
    }
    fn SiblingCount(&self) -> usize {
        self.domain.ChildrenOf(self.parent).len() - usize::from(self.current.is_some())
    }
    fn AncestorNames(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut parent = self.parent;
        loop {
            if parent == self.domain.state.Identity() {
                names.push(String::new());
                break;
            }
            let frame = self.domain.FindSubframe(parent).expect("live frame ancestor");
            let name = frame.unique_name.borrow().Value().to_owned();
            let stop = IsFramePath(&name);
            names.push(name);
            if stop {
                break;
            }
            parent = frame.parent;
        }
        names
    }
    fn FramePosition(&self) -> Vec<usize> {
        let mut positions = Vec::new();
        let mut parent = self.parent;
        let mut child = self.current;
        loop {
            let children = self.domain.ChildrenOf(parent);
            positions.push(child.map_or(children.len(), |child| {
                children
                    .iter()
                    .position(|frame| frame.state.Identity() == child)
                    .expect("live frame sibling")
            }));
            if parent == self.domain.state.Identity() {
                break;
            }
            child = Some(parent);
            parent = self
                .domain
                .FindSubframe(parent)
                .expect("live frame ancestor")
                .parent;
        }
        positions
    }
}

impl LocalFrame {
    /// NavigationControllerImpl's session-history position, mirrored into
    /// every frame's Window (History.length and the Navigation API index),
    /// the main frame's included.
    pub(super) fn SetMirrorHistoryState(&self, state: navigation_history::SessionHistoryState) {
        let Some(page) = self.Page() else { return };
        page.session_history_state.set(state);
        for frame in page.MainFrame().FramesInTreeOrder() {
            if let Some(window) = frame.DomWindow() {
                window.navigation.SetSessionHistoryState(state);
            }
        }
    }
    /// The current joint entry: the main frame's HistoryItem with every
    /// frame's item (NavigationEntryImpl's FrameNavigationEntry tree).
    pub(super) fn SnapshotJointHistoryItem(&self) -> Option<Arc<HistoryItemSnapshot>> {
        let item = self.Loader().GetDocumentLoader().CurrentHistoryItem()?;
        Some(self.SnapshotHistoryItem(&item, self.state.Identity()))
    }
    /// NavigationControllerImpl::RendererDidNavigateNewSubframe /
    /// RendererDidNavigateAutoSubframe: a subframe commit changes one
    /// FrameNavigationEntry of the current joint entry; a standard load
    /// appends a session-history entry.
    pub(super) fn DidCommitSubframeHistory(&self, load: FrameLoadType) {
        let Some(snapshot) = self.SnapshotJointHistoryItem() else {
            return;
        };
        self
            .WebClient()
            .borrow_mut()
            .DidCommitChildHistory(snapshot, load);
        if load == FrameLoadType::Standard {
            let Some(page) = self.Page() else { return };
            page.session_entry_id.set(None);
            let mut state = page.session_history_state.get();
            state.IncreaseHistoryListFromNavigation();
            self.SetMirrorHistoryState(state);
        }
    }
    /// NavigationControllerImpl's ack matching: whether every frame's
    /// committed item (or its pending restore) is the item `expected` names.
    fn MatchesItemTree(&self, frame: &LocalFrame, expected: &HistoryItemSnapshot) -> bool {
        let current = frame.Loader().GetDocumentLoader().CurrentHistoryItem();
        if !current.is_some_and(|item| item.IsSameItem(expected)) {
            return false;
        }
        frame.Children().iter().all(|child| {
            let Some(saved) = expected
                .children
                .iter()
                .find(|saved| saved.unique_name == child.unique_name.borrow().Value())
            else {
                return false;
            };
            if let Some(pending) = child.session_history.borrow().pending_history_restore.clone() {
                pending.SameItemTree(&saved.item)
            } else {
                self.MatchesItemTree(child, &saved.item)
            }
        })
    }
    /// A same-document traversal of `frame` to `destination`: its Window's
    /// Navigation API runs it (NavigationApi traverse, popstate), or, for a
    /// Document without a Window, its FrameLoader commits the item and the
    /// frame's client publishes it (FrameLoader::
    /// CommitSameDocumentHistoryTraversal).
    fn TraverseSameDocument(&self, frame: &Rc<LocalFrame>, destination: Arc<HistoryItemSnapshot>) -> bool {
        if let Some(window) = frame.DomWindow() {
            return window.navigation.TraverseToHistoryItem(destination);
        }
        let Some(document) = frame.CurrentDocument() else {
            return false;
        };
        let loader = frame.Loader().GetDocumentLoader();
        loader.CommitHistoryTraversalWithoutScript(
            &mut document.document.borrow_mut(),
            &destination,
        );
        frame.session_history.borrow_mut().pending_history_restore = None;
        frame.ScheduleVisualUpdate();
        if let Some(item) = loader.CurrentHistoryItem() {
            frame
                .Client()
                .DidCommitSameDocumentNavigation(&item, FrameLoadType::BackForward);
        }
        true
    }
    /// NavigationControllerImpl::FindFramesToNavigate below `parent`: each
    /// child whose item differs from `destination`'s traverses, same-document
    /// through its Window or FrameLoader, cross-document through its
    /// FrameLoader::StartNavigation.
    fn TraverseChildren(&self, parent: u64, destination: &HistoryItemSnapshot) -> bool {
        let mut changed = false;
        for frame in self.ChildrenOf(parent) {
            let Some(saved) = destination
                .children
                .iter()
                .find(|child| child.unique_name == frame.unique_name.borrow().Value())
            else {
                continue;
            };
            let current = frame
                .CurrentDocument()
                .and_then(|_| frame.Loader().GetDocumentLoader().CurrentHistoryItem());
            let Some(current) = current else {
                continue;
            };
            if current.ItemSequenceNumber() == saved.item.item_sequence_number {
                changed |= self.TraverseChildren(frame.state.Identity(), &saved.item);
                continue;
            }
            changed = true;
            frame.session_history.borrow_mut().pending_history_restore = Some(saved.item.clone());
            if current.DocumentSequenceNumber() == saved.item.document_sequence_number {
                self.TraverseSameDocument(&frame, saved.item.clone());
                changed |= self.TraverseChildren(frame.state.Identity(), &saved.item);
            } else {
                let request = loader::HistoryItemRequest(
                    &saved.item,
                    FrameLoadType::BackForward,
                    navigation_history::WebNavigationType::BackForward,
                    saved.item.requestor_origin.clone(),
                );
                frame.StartFrameOwnerNavigation(request, FrameLoadType::BackForward);
            }
        }
        changed
    }
    pub(super) fn GenerateUniqueName(
        &self,
        parent: u64,
        name: &[u16],
        is_created_by_script: bool,
    ) -> UniqueNameHelper {
        UniqueNameHelper::GenerateForNewChild(
            &FrameNameAdapter {
                domain: self,
                parent,
                current: None,
            },
            &String::from_utf16_lossy(name),
            is_created_by_script,
        )
    }
    /// Materialize each original Document's lazy state on its owning sequence.
    /// No control/tree projection and no renderer token is persisted.
    pub(super) fn SnapshotHistoryItem(
        &self,
        item: &HistoryItemOwner,
        frame: u64,
    ) -> Arc<HistoryItemSnapshot> {
        let mut snapshot = item.Snapshot();
        let data = Arc::get_mut(&mut snapshot).expect("new history snapshot");
        data.session_entry_id = self.Page().and_then(|page| page.session_entry_id.get());
        if let Some(document) = self.Document(frame) {
            data.committed_origin = Some(script_runner::navigation_window::RequestorOriginFor(
                document.borrow().GetDocument().SecurityContext().Origin(),
            ));
        }
        let mut children: Vec<_> = self
            .ChildrenOf(frame)
            .iter()
            .filter_map(|child| {
                if let Some(item) = child.session_history.borrow().pending_history_restore.clone() {
                    return Some(ChildHistoryItemSnapshot {
                        unique_name: child.unique_name.borrow().Value().to_owned(),
                        item,
                    });
                }
                child.CurrentDocument()?;
                let item = child.Loader().GetDocumentLoader().CurrentHistoryItem()?;
                Some(ChildHistoryItemSnapshot {
                    unique_name: child.unique_name.borrow().Value().to_owned(),
                    item: self.SnapshotHistoryItem(&item, child.state.Identity()),
                })
            })
            .collect();
        let restore = self
            .FindFrame(frame)
            .and_then(|frame| frame.session_history.borrow().committed_history_restore.clone());
        if let Some(restore) = restore {
            for child in restore.children.iter() {
                if !children
                    .iter()
                    .any(|live| live.unique_name == child.unique_name)
                {
                    children.push(child.clone());
                }
            }
        }
        data.children = children.into();
        snapshot
    }
    /// The new child of `frame`'s parent matches its saved item by its
    /// stable unique name (RenderFrameImpl's history restore for a new
    /// subframe).
    pub(super) fn MatchChildHistory(&self, frame: &LocalFrame) {
        let parent = self
            .FindFrame(frame.parent)
            .and_then(|parent| parent.session_history.borrow().committed_history_restore.clone());
        let Some(parent) = parent else {
            return;
        };
        let item = parent
            .children
            .iter()
            .find(|child| child.unique_name == frame.unique_name.borrow().Value())
            .map(|child| child.item.clone());
        frame.session_history.borrow_mut().pending_history_restore = item;
    }
}

#[allow(non_snake_case)]
impl LocalFrameClientImpl {
    /// The frame's item tree, published through the frame's
    /// WebLocalFrameClient (RenderFrameImpl::DidCommitNavigation's
    /// HistoryItem): the host's for the main frame, SubframeWebClient's
    /// joint-entry publication for a child.
    pub(super) fn PublishHistoryItem(&self, item: &HistoryItemOwner, load: FrameLoadType) {
        let Some(frame) = self.frame.upgrade() else {
            return;
        };
        let Some(tree) = frame.LocalFrameRoot() else {
            return;
        };
        let snapshot = tree.SnapshotHistoryItem(item, frame.state.Identity());
        self.web_client.borrow_mut().DidCommitHistory(snapshot, load);
    }
    /// RenderFrameImpl::UpdateNavigationHistory for the outermost frame's
    /// commit: the view's history counters (WebViewImpl's
    /// history_list_offset_ / history_list_length_) follow the position the
    /// main frame's Window committed (a pushState appends and prunes, a
    /// traversal moves the offset), so every Window, and the next Document's,
    /// reads them live. A child frame's commit changes them through
    /// DidCommitSubframeHistory.
    pub(super) fn DidUpdateHistoryPosition(&self) {
        let Some(frame) = self.frame.upgrade() else {
            return;
        };
        if frame.Parent().is_some() {
            return;
        }
        let (Some(page), Some(window)) = (frame.Page(), frame.DomWindow()) else {
            return;
        };
        let position = window.navigation.HistoryPosition();
        if page.session_history_state.get() != position {
            page.MainFrame().SetMirrorHistoryState(position);
        }
    }
    /// LocalFrameClient::DidUpdateCurrentHistoryItem: the browser's current
    /// joint entry is refreshed from the main frame's item tree.
    pub(super) fn PublishCurrentJointEntry(&self) {
        let Some(tree) = self.frame.upgrade().and_then(|frame| frame.LocalFrameRoot()) else {
            return;
        };
        let Some(snapshot) = tree.SnapshotJointHistoryItem() else {
            return;
        };
        self.web_client.borrow_mut().DidUpdateHistoryState(snapshot);
    }
    /// DocumentLoader::CommitNavigation's history step for this client's
    /// frame: the committed item takes the frame's unique name, the frame's
    /// restore state moves to its committed item tree, and the outermost
    /// frame's commit carries the browser's session history
    /// (NavigationApi's entries come from its commit params).
    pub(super) fn InstallHistoryRestore(
        &self,
        loader: &loader::document_loader::DocumentLoaderNavigationState,
    ) {
        let Some(frame) = self.frame.upgrade() else {
            return;
        };
        frame.session_history.borrow_mut().pending_history_restore = None;
        if let Some(item) = loader.CurrentHistoryItem() {
            item.SetTarget(frame.unique_name.borrow().Value().to_owned());
        }
        frame.unique_name.borrow_mut().Freeze();
        let metadata = loader.CrossDocumentNavigationMetadata();
        if frame.Parent().is_none() {
            if let Some(page) = frame.Page() {
                // The view's counters advance from their live value: a
                // regular commit without browser metadata appends an entry
                // (RenderFrameImpl::UpdateNavigationHistory). A load without
                // a typed request is a standard navigation, as the Window's
                // Navigation API initializes it.
                page.MainFrame().SetMirrorHistoryState(page.session_history_state.get().ForCommittedNavigation(
                    metadata.as_ref(),
                    loader.LoadType().unwrap_or(FrameLoadType::Standard),
                ));
                page.session_entry_id.set(
                    metadata
                        .as_ref()
                        .and_then(|metadata| metadata.history_item.clone())
                        .and_then(|item| item.session_entry_id),
                );
            }
        }
        // The committed item tree the frame's new children match against.
        frame.session_history.borrow_mut().committed_history_restore = metadata
            .filter(|metadata| metadata.load_type.IsTraversal())
            .and_then(|metadata| metadata.history_item);
    }
}

#[allow(non_snake_case)]
impl LocalFrame {
    pub(super) fn UpdateUniqueName(&self) {
        let Some(domain) = self.LocalFrameRoot() else {
            return;
        };
        if self.unique_name.borrow().IsFrozen() {
            return;
        }
        self.unique_name.borrow_mut().UpdateName(
            &FrameNameAdapter {
                domain: &domain,
                parent: self.parent,
                current: Some(self.state.Identity()),
            },
            &String::from_utf16_lossy(&self.name.borrow()),
        );
        domain.MatchChildHistory(self);
    }
    /// The owner element's initial navigation of a frame with a pending
    /// history restore loads the saved item instead (RenderFrameImpl's
    /// history restore for a new subframe; the Loader rewrites the owner's
    /// request).
    pub(super) fn RestoreChildNavigation(
        &self,
        navigation: &mut dom::frame_owner_loading::FrameOwnerNavigation,
    ) {
        if navigation.reason
            != dom::frame_owner_loading::FrameOwnerNavigationReason::InitialFrameNavigation
        {
            return;
        }
        let Some(item) = self.session_history.borrow().pending_history_restore.clone() else {
            return;
        };
        let Some(document) = self.CurrentDocument() else {
            return;
        };
        let parent_load_type = self
            .Parent()
            .and_then(|parent| parent.Loader().GetDocumentLoader().LoadType());
        loader::RestoreChildFrameNavigation(
            navigation,
            item,
            parent_load_type,
            document.document.borrow().GetDocument(),
        );
    }
}

impl Page {
    /// NavigationControllerImpl::GoToIndex's renderer side for the browser's
    /// joint entry `destination`: each resident frame compares its item and
    /// document sequence numbers and traverses, the main frame as a child
    /// (same document through its Window, else its FrameLoader).
    pub fn TraverseSessionHistory(
        &self,
        destination: Arc<HistoryItemSnapshot>,
        state: navigation_history::SessionHistoryState,
    ) -> bool {
        let domain = self.state.MainFrame();
        let main = domain.clone();
        let Some(current) = main.Loader().GetDocumentLoader().CurrentHistoryItem() else {
            return false;
        };
        if current.DocumentSequenceNumber() != destination.document_sequence_number {
            return false;
        }
        // FrameLoader::SaveScrollState of the entry being left.
        main.Client().DidUpdateCurrentHistoryItem();
        self.state.session_entry_id.set(destination.session_entry_id);
        domain.SetMirrorHistoryState(state);
        main.session_history.borrow_mut().committed_history_restore = Some(destination.clone());
        let children_changed = domain.TraverseChildren(domain.state.Identity(), &destination);
        if current.ItemSequenceNumber() != destination.item_sequence_number {
            return domain.TraverseSameDocument(&main, destination);
        }
        if !children_changed {
            main.WebClient()
                .borrow_mut()
                .DidCommitHistory(destination, FrameLoadType::BackForward);
        }
        true
    }
    /// The browser acknowledged `acknowledged` as the current joint entry.
    pub(crate) fn SetSessionHistoryState(
        &self,
        acknowledged: Arc<HistoryItemSnapshot>,
        state: navigation_history::SessionHistoryState,
    ) {
        let domain = self.state.MainFrame();
        if !domain.MatchesItemTree(&domain, &acknowledged) {
            return;
        }
        self.state.session_entry_id.set(acknowledged.session_entry_id);
        domain.SetMirrorHistoryState(state);
    }
}
