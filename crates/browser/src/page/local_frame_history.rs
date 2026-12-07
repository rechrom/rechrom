//! RenderFrameImpl's UniqueNameHelper adapter and NavigationEntry's recursive
//! FrameNavigationEntry boundary. Only immutable history values leave a Page;
//! live child Documents and their lazy FormController owners stay in Frames.
use super::local_frame::{LocalFrame, FrameTree};
use super::*;
use navigation_history::{
    unique_name::{FrameAdapter, IsFramePath, UniqueNameHelper},
    ChildHistoryItemSnapshot, FrameLoadType, HistoryItemOwner, HistoryItemSnapshot,
};

struct FrameNameAdapter<'a> {
    domain: &'a FrameTree,
    parent: u64,
    current: Option<u64>,
}
impl FrameAdapter for FrameNameAdapter<'_> {
    fn IsCandidateUnique(&self, name: &str) -> bool {
        !self.domain.frames.borrow().values().any(|frame| {
            Some(frame.state.Identity()) != self.current
                && frame.unique_name.borrow().Value() == name
        })
    }
    fn SiblingCount(&self) -> usize {
        self.domain.Children(self.parent).len() - usize::from(self.current.is_some())
    }
    fn AncestorNames(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut parent = self.parent;
        loop {
            if parent == self.domain.root {
                names.push(String::new());
                break;
            }
            let frame = self.domain.Frame(parent).expect("live frame ancestor");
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
            let children = self.domain.Children(parent);
            positions.push(child.map_or(children.len(), |child| {
                children
                    .iter()
                    .position(|frame| frame.state.Identity() == child)
                    .expect("live frame sibling")
            }));
            if parent == self.domain.root {
                break;
            }
            child = Some(parent);
            parent = self
                .domain
                .Frame(parent)
                .expect("live frame ancestor")
                .parent;
        }
        positions
    }
}
impl FrameTree {
    pub(super) fn SetMirrorHistoryState(&self, state: navigation_history::SessionHistoryState) {
        self.session_history_state.set(state);
        if let Some(root) = self.root_navigation.borrow().upgrade() {
            root.SetSessionHistoryState(state);
        }
        for frame in self.frames.borrow().values() {
            if let Some(window) = frame.DomWindow() {
                window.navigation.SetSessionHistoryState(state);
            }
        }
    }
    fn MatchesItemTree(&self, frame: u64, expected: &HistoryItemSnapshot) -> bool {
        let current = if frame == self.root {
            self.page
                .upgrade()
                .and_then(|page| page.DocumentLoaderNavigation().CurrentHistoryItem())
        } else {
            self.Frame(frame).and_then(|frame| {
                frame.runtime.borrow().as_ref().and_then(|runtime| {
                    runtime
                        .navigation_state
                        .get()
                        .and_then(|loader| loader.CurrentHistoryItem())
                })
            })
        };
        if !current.is_some_and(|item| item.IsSameItem(expected)) {
            return false;
        }
        self.Children(frame).iter().all(|child| {
            let Some(saved) = expected
                .children
                .iter()
                .find(|saved| saved.unique_name == child.unique_name.borrow().Value())
            else {
                return false;
            };
            if let Some(pending) = child.navigation.borrow().pending_history_restore.clone() {
                pending.SameItemTree(&saved.item)
            } else {
                self.MatchesItemTree(child.state.Identity(), &saved.item)
            }
        })
    }
    fn CommitSameDocumentWithoutScript(&self, frame: u64, snapshot: &HistoryItemSnapshot) {
        let document = self.Document(frame).expect("live history document");
        let loader = if frame == self.root {
            self.page
                .upgrade()
                .expect("live Page")
                .DocumentLoaderNavigation()
        } else {
            self.Frame(frame)
                .expect("live child")
                .runtime
                .borrow()
                .as_ref()
                .expect("child document")
                .navigation_state
                .get()
                .expect("committed child loader")
                .clone()
        };
        // DocumentLoader runs the commit; this Document has no script realm.
        loader.CommitHistoryTraversalWithoutScript(&mut document.borrow_mut(), snapshot);
        if let Some(child) = self.Frame(frame) {
            child.navigation.borrow_mut().pending_history_restore = None;
            child.MarkNavigationDirty();
        }
        if let Some(page) = self.main_frame.Page() {
            if frame == self.root {
                let snapshot = self.SnapshotHistoryItem(
                    &loader.CurrentHistoryItem().expect("committed history"),
                    self.root,
                );
                page.client
                    .borrow_mut()
                    .DidCommitHistory(snapshot, FrameLoadType::BackForward);
            } else {
                page.PublishChildHistory(FrameLoadType::BackForward);
            }
        }
    }
    fn TraverseChildren(&self, parent: u64, destination: &HistoryItemSnapshot) -> bool {
        let mut changed = false;
        for frame in self.Children(parent) {
            let Some(saved) = destination
                .children
                .iter()
                .find(|child| child.unique_name == frame.unique_name.borrow().Value())
            else {
                continue;
            };
            let current = frame.runtime.borrow().as_ref().and_then(|runtime| {
                runtime
                    .navigation_state
                    .get()
                    .and_then(|loader| loader.CurrentHistoryItem())
            });
            let Some(current) = current else {
                continue;
            };
            if current.ItemSequenceNumber() == saved.item.item_sequence_number {
                changed |= self.TraverseChildren(frame.state.Identity(), &saved.item);
                continue;
            }
            changed = true;
            frame.navigation.borrow_mut().pending_history_restore = Some(saved.item.clone());
            if current.DocumentSequenceNumber() == saved.item.document_sequence_number {
                let window = frame.DomWindow();
                if let Some(window) = window {
                    window.navigation.TraverseToHistoryItem(saved.item.clone());
                } else {
                    self.CommitSameDocumentWithoutScript(frame.state.Identity(), &saved.item);
                }
                changed |= self.TraverseChildren(frame.state.Identity(), &saved.item);
            } else {
                let request = loader::HistoryItemRequest(
                    &saved.item,
                    FrameLoadType::BackForward,
                    navigation_history::WebNavigationType::BackForward,
                    saved.item.requestor_origin.clone(),
                );
                frame.RequestScriptNavigationRequest(request, FrameLoadType::BackForward);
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
        data.session_entry_id = self.session_entry_id.get();
        if let Some(document) = self.Document(frame) {
            data.committed_origin = Some(super::navigation_api::RequestorOriginFor(
                document.borrow().GetDocument().SecurityContext().Origin(),
            ));
        }
        let mut children: Vec<_> = self
            .Children(frame)
            .iter()
            .filter_map(|child| {
                if let Some(item) = child.navigation.borrow().pending_history_restore.clone() {
                    return Some(ChildHistoryItemSnapshot {
                        unique_name: child.unique_name.borrow().Value().to_owned(),
                        item,
                    });
                }
                let runtime = child.runtime.borrow().clone()?;
                let item = runtime.navigation_state.get()?.CurrentHistoryItem()?;
                Some(ChildHistoryItemSnapshot {
                    unique_name: child.unique_name.borrow().Value().to_owned(),
                    item: self.SnapshotHistoryItem(&item, child.state.Identity()),
                })
            })
            .collect();
        let restore = if frame == self.root {
            self.main_frame.navigation.borrow().pending_history_restore.clone()
        } else {
            self.Frame(frame)
                .and_then(|frame| frame.navigation.borrow().committed_history_restore.clone())
        };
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
    /// Install the browser-provided frame tree before the parser creates its
    /// children. Matching happens at each new owner, by its stable unique name.
    pub(super) fn InstallHistoryRestore(
        &self,
        frame: u64,
        loader: &loader::document_loader::DocumentLoaderNavigationState,
    ) {
        let snapshot = loader
            .CrossDocumentNavigationMetadata()
            .filter(|metadata| metadata.load_type.IsTraversal())
            .and_then(|metadata| metadata.history_item);
        if frame == self.root {
            self.SetMirrorHistoryState(
                navigation_history::SessionHistoryState::ForCommittedNavigation(
                    loader.CrossDocumentNavigationMetadata().as_ref(),
                ),
            );
            self.session_entry_id.set(
                loader
                    .CrossDocumentNavigationMetadata()
                    .and_then(|metadata| metadata.history_item)
                    .and_then(|item| item.session_entry_id),
            );
            self.main_frame.navigation.borrow_mut().pending_history_restore = snapshot;
        } else if let Some(frame) = self.Frame(frame) {
            frame.navigation.borrow_mut().committed_history_restore = snapshot;
        }
    }
    pub(super) fn MatchChildHistory(&self, frame: &LocalFrame) {
        let parent = if frame.parent == self.root {
            self.main_frame.navigation.borrow().pending_history_restore.clone()
        } else {
            self.Frame(frame.parent)
                .and_then(|parent| parent.navigation.borrow().committed_history_restore.clone())
        };
        let Some(parent) = parent else {
            return;
        };
        let item = parent
            .children
            .iter()
            .find(|child| child.unique_name == frame.unique_name.borrow().Value())
            .map(|child| child.item.clone());
        frame.navigation.borrow_mut().pending_history_restore = item;
    }
    pub(super) fn RestoreChildNavigation(
        &self,
        frame: &LocalFrame,
        navigation: &mut dom::frame_owner_loading::FrameOwnerNavigation,
    ) {
        if navigation.reason
            != dom::frame_owner_loading::FrameOwnerNavigationReason::InitialFrameNavigation
        {
            return;
        }
        let Some(item) = frame.navigation.borrow().pending_history_restore.clone() else {
            return;
        };
        let document = self
            .Document(frame.state.Identity())
            .expect("live child Document");
        // The Loader rewrites the owner's request for the saved item.
        loader::RestoreChildFrameNavigation(
            navigation,
            item,
            self.LoadType(frame.parent),
            document.borrow().GetDocument(),
        );
    }
}
impl Page {
    /// Browser-provided joint entry; FrameLoader compares each resident frame's
    /// item/document sequence before choosing same- or different-document work.
    pub fn TraverseSessionHistory(
        &self,
        destination: Arc<HistoryItemSnapshot>,
        state: navigation_history::SessionHistoryState,
    ) -> bool {
        let domain = self.state.FrameTree();
        let Some(current) = self.state.DocumentLoaderNavigation().CurrentHistoryItem() else {
            return false;
        };
        if current.DocumentSequenceNumber() != destination.document_sequence_number {
            return false;
        }
        self.state.SaveHistoryState();
        domain.session_entry_id.set(destination.session_entry_id);
        domain.SetMirrorHistoryState(state);
        domain.main_frame.navigation.borrow_mut().pending_history_restore = Some(destination.clone());
        let children_changed = domain.TraverseChildren(domain.root, &destination);
        if current.ItemSequenceNumber() != destination.item_sequence_number {
            if let Some(scripts) = self.scripts.as_ref() {
                return scripts.TraverseToHistoryItem(destination);
            }
            domain.CommitSameDocumentWithoutScript(domain.root, &destination);
        } else if !children_changed {
            self.state
                .client
                .borrow_mut()
                .DidCommitHistory(destination, FrameLoadType::BackForward);
        }
        true
    }
    pub(crate) fn SetSessionHistoryState(
        &self,
        acknowledged: Arc<HistoryItemSnapshot>,
        state: navigation_history::SessionHistoryState,
    ) {
        let domain = self.state.FrameTree();
        if !domain.MatchesItemTree(domain.root, &acknowledged) {
            return;
        }
        domain.session_entry_id.set(acknowledged.session_entry_id);
        domain.SetMirrorHistoryState(state);
    }
}
impl LocalFrame {
    pub(super) fn UpdateUniqueName(&self) {
        let Some(domain) = self.domain.upgrade() else {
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
}
