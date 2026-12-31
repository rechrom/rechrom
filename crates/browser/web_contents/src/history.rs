//! Joint session history for one WebContents. The controller owns entry
//! selection and navigation metadata. Only the embedder runs Page producers.
//! See content/browser/renderer_host/navigation_controller_impl.cc and
//! WebContentsImpl::GetController (web_contents_impl.cc:1709-1715).
use loader::network::URLRequest;
use navigation_history::{
    FrameLoadType, HistoryItemIdentitySource, HistoryItemSnapshot, NativeHistoryItemIdentitySource,
    NavigationRequestMetadata, SessionHistoryState, WebNavigationType,
};
use std::{collections::BTreeMap, sync::Arc};

/// The selected joint entry and its renderer-visible position.
pub struct HistoryEntry {
    pub item: Arc<HistoryItemSnapshot>,
    pub state: SessionHistoryState,
}

/// An embedder executes this decision on the tab's owning sequence.
pub enum HistoryNavigation {
    CancelPending,
    Traverse(HistoryEntry),
    Load {
        request: Box<URLRequest>,
        cancel_pending: bool,
    },
}

// New loads have no position yet. A traversal targets an existing joint
// entry, which can disappear if the outgoing Page replaces forward history.
enum PendingEntry {
    New,
    Existing(i64),
}

#[derive(Default)]
pub struct NavigationController {
    history: Vec<Arc<HistoryItemSnapshot>>,
    history_display_urls: BTreeMap<i64, String>,
    history_index: usize,
    pending: Option<PendingEntry>,
    // A replacement producer cannot traverse the previous document in place.
    // Set only after receiving an entry from the current primary Page.
    has_live_entry: bool,
}

impl NavigationController {
    pub fn history(&self) -> &[Arc<HistoryItemSnapshot>] {
        &self.history
    }

    pub fn history_index(&self) -> usize {
        self.history_index
    }

    /// Source: NavigationControllerImpl::GetCurrentEntryIndex/GetIndexForOffset.
    /// A pending new URL does not fabricate an entry after the committed one.
    pub fn current_history_index(&self) -> usize {
        match self.pending {
            Some(PendingEntry::Existing(id)) => self
                .history
                .iter()
                .position(|entry| entry.session_entry_id == Some(id))
                .unwrap_or(self.history_index),
            _ => self.history_index,
        }
    }

    pub fn history_index_for_offset(&self, delta: isize) -> Option<usize> {
        self.current_history_index()
            .checked_add_signed(delta)
            .filter(|index| *index < self.history.len())
    }

    fn index_of(&self, item: &HistoryItemSnapshot) -> Option<usize> {
        self.history.iter().position(|entry| {
            item.session_entry_id.map_or(
                entry.item_sequence_number == item.item_sequence_number,
                |id| entry.session_entry_id == Some(id),
            )
        })
    }

    pub(crate) fn begin_navigation(&mut self, request: &URLRequest) {
        let destination = request
            .navigation
            .as_ref()
            .filter(|metadata| metadata.load_type.IsTraversal() || metadata.load_type.IsReload())
            .and_then(|metadata| metadata.history_item.as_ref())
            .and_then(|item| self.index_of(item))
            .and_then(|index| self.history[index].session_entry_id);
        self.pending = Some(destination.map_or(PendingEntry::New, PendingEntry::Existing));
    }

    pub(crate) fn discard_pending_entry(&mut self) {
        self.pending = None;
    }

    pub(crate) fn primary_page_replaced(&mut self) {
        self.pending = None;
        self.has_live_entry = false;
    }

    fn entry(&self, index: usize) -> HistoryEntry {
        HistoryEntry {
            item: self.history[index].clone(),
            state: SessionHistoryState {
                offset: index as i32,
                length: self.history.len() as i32,
            },
        }
    }

    pub(crate) fn committed_entry(&self) -> Option<HistoryEntry> {
        (!self.history.is_empty()).then(|| self.entry(self.history_index))
    }

    /// NavigationControllerImpl::GoToOffset and NavigateToExistingPendingEntry
    /// (navigation_controller_impl.cc:1654-1662,3740-3762). Returning to the
    /// current Page while loading another entry cancels that load.
    pub fn go_to_offset(&self, delta: isize) -> Option<HistoryNavigation> {
        let index = self.history_index_for_offset(delta)?;
        if self.pending.is_some() && index == self.history_index {
            return Some(HistoryNavigation::CancelPending);
        }
        let item = &self.history[index];
        if self.has_live_entry
            && self.history[self.history_index].document_sequence_number
                == item.document_sequence_number
        {
            return Some(HistoryNavigation::Traverse(self.entry(index)));
        }
        Some(self.load_entry(
            self.history_url(item),
            FrameLoadType::BackForward,
            Some(item),
            false,
        ))
    }

    /// Reload uses the last committed entry even when a traversal is pending.
    /// During the initial load there is only the visible URL (cc:968-1018).
    pub fn reload(&self, visible_url: &str) -> HistoryNavigation {
        let item = self.history.get(self.history_index);
        let url = item
            .map(|item| self.history_url(item))
            .unwrap_or(visible_url);
        self.load_entry(url, FrameLoadType::Reload, item, item.is_some())
    }

    fn load_entry(
        &self,
        url: &str,
        load: FrameLoadType,
        item: Option<&Arc<HistoryItemSnapshot>>,
        cancel_pending: bool,
    ) -> HistoryNavigation {
        let mut request = Box::new(URLRequest {
            url: url.to_owned(),
            ..Default::default()
        });
        if let Some(item) = item {
            loader::RestoreHistoryRequest(&mut request, item);
        }
        self.prepare_request(&mut request, load, item.cloned());
        HistoryNavigation::Load {
            request,
            cancel_pending,
        }
    }

    /// Commit notifications carry values only; no host operation reaches back
    /// into a Page's loader or Window to reconstruct session history.
    pub(crate) fn commit_history(
        &mut self,
        item: Arc<HistoryItemSnapshot>,
        load: FrameLoadType,
        display_url: &str,
        has_page: bool,
    ) {
        self.has_live_entry = has_page;
        let mut item = item;
        if display_url.starts_with("about:") && item.url.starts_with("data:") {
            self.history_display_urls
                .insert(item.item_sequence_number, display_url.to_owned());
        }
        let existing = if load.IsTraversal() {
            item.session_entry_id
                .and_then(|id| {
                    self.history.iter().position(|entry| {
                        entry.session_entry_id == Some(id)
                            && entry.item_sequence_number == item.item_sequence_number
                    })
                })
                .or_else(|| {
                    self.history
                        .iter()
                        .position(|entry| entry.item_sequence_number == item.item_sequence_number)
                })
        } else {
            self.history
                .get(self.history_index)
                .filter(|entry| entry.item_sequence_number == item.item_sequence_number)
                .map(|_| self.history_index)
        };
        if let Some(index) = existing {
            Arc::make_mut(&mut item).session_entry_id = self.history[index].session_entry_id;
            self.history_index = index;
            self.history[index] = item;
        } else if !self.history.is_empty()
            && (load == FrameLoadType::ReplaceCurrentItem || load.IsReload())
        {
            Arc::make_mut(&mut item).session_entry_id =
                self.history[self.history_index].session_entry_id;
            self.history_display_urls
                .remove(&self.history[self.history_index].item_sequence_number);
            self.history[self.history_index] = item;
        } else {
            Arc::make_mut(&mut item).session_entry_id =
                Some(NativeHistoryItemIdentitySource.NextSequenceNumber());
            if !self.history.is_empty() {
                for entry in &self.history[self.history_index + 1..] {
                    self.history_display_urls
                        .remove(&entry.item_sequence_number);
                }
                self.history.truncate(self.history_index + 1);
            }
            self.history.push(item);
            self.history_index = self.history.len() - 1;
        }
    }

    /// NavigationControllerImpl::RendererDidNavigateNewSubframe clones the
    /// current entry and replaces its one frame entry; the immutable recursive
    /// snapshot already carries that native frame's updated item. Auto-subframe
    /// and history commits update/select an existing browser entry.
    pub(crate) fn commit_child_history(
        &mut self,
        mut item: Arc<HistoryItemSnapshot>,
        load: FrameLoadType,
    ) {
        if self.history.is_empty() {
            return;
        }
        if load == FrameLoadType::Standard {
            self.history.truncate(self.history_index + 1);
            Arc::make_mut(&mut item).session_entry_id =
                Some(NativeHistoryItemIdentitySource.NextSequenceNumber());
            if let Some(display) = self
                .history_display_urls
                .get(&self.history[self.history_index].item_sequence_number)
                .cloned()
            {
                self.history_display_urls
                    .insert(item.item_sequence_number, display);
            }
            self.history.push(item);
            self.history_index = self.history.len() - 1;
        } else {
            let index = if load.IsTraversal() {
                item.session_entry_id
                    .and_then(|id| {
                        self.history
                            .iter()
                            .position(|entry| entry.session_entry_id == Some(id))
                    })
                    .unwrap_or(self.history_index)
            } else {
                self.history_index
            };
            Arc::make_mut(&mut item).session_entry_id = self.history[index].session_entry_id;
            self.history[index] = item;
            self.history_index = index;
        }
    }

    /// UpdateState does not commit or select an entry. In particular an
    /// outgoing document can finish saving while a new producer is pending.
    pub fn update_history_state(&mut self, item: Arc<HistoryItemSnapshot>) {
        let current = self
            .history
            .get(self.history_index)
            .is_some_and(|entry| entry.SameItemTree(&item));
        let entry = if current {
            self.history.get_mut(self.history_index)
        } else {
            self.history.iter_mut().find(|entry| {
                entry.item_sequence_number == item.item_sequence_number
                    && entry.document_sequence_number == item.document_sequence_number
                    && item
                        .session_entry_id
                        .is_some_and(|id| entry.session_entry_id == Some(id))
            })
        };
        if let Some(entry) = entry {
            let mut item = item;
            Arc::make_mut(&mut item).session_entry_id = entry.session_entry_id;
            *entry = item;
        }
    }

    fn history_url<'a>(&'a self, item: &'a HistoryItemSnapshot) -> &'a str {
        self.history_display_urls
            .get(&item.item_sequence_number)
            .map(String::as_str)
            .unwrap_or(&item.url)
    }

    /// The browser owns the joint session-history list. New Pages receive
    /// immutable snapshots, retaining identities without a source-realm owner.
    pub fn prepare_navigation(&self, request: &mut URLRequest, fallback_load: FrameLoadType) {
        self.prepare_request(request, fallback_load, None);
    }

    fn prepare_request(
        &self,
        request: &mut URLRequest,
        fallback_load: FrameLoadType,
        history_item: Option<Arc<HistoryItemSnapshot>>,
    ) {
        let metadata = request
            .navigation
            .get_or_insert_with(|| NavigationRequestMetadata {
                load_type: fallback_load,
                history_item,
                back_entries: Arc::from([]),
                forward_entries: Arc::from([]),
                navigation_api_state: None,
                navigation_type: WebNavigationType::Determine(fallback_load, false, false),
                is_browser_initiated: true,
                had_transient_user_activation: false,
                requestor_origin: None,
                propagated_text_fragment_token: None,
                internal_scroll_to_text_fragment: None,
            });
        let destination = metadata
            .history_item
            .as_ref()
            .and_then(|item| self.index_of(item));
        if let Some(index) = destination {
            // A live outgoing renderer may have refreshed this destination
            // after the host queued Reload/traversal preparation.
            metadata.history_item = Some(self.history[index].clone());
        }
        let current = destination.unwrap_or(self.history_index);
        let retained_current = metadata.load_type != FrameLoadType::Standard;
        if retained_current {
            if metadata.history_item.is_none() && metadata.load_type.IsReload() {
                metadata.history_item = self.history.get(current).cloned();
            }
            metadata.back_entries = self.history[..current.min(self.history.len())].into();
            metadata.forward_entries = self.history[(current + 1).min(self.history.len())..].into();
        } else {
            metadata.back_entries = self.history[..(current + 1).min(self.history.len())].into();
            metadata.forward_entries = Arc::from([]);
        }
        if metadata.is_browser_initiated {
            metadata.navigation_type = WebNavigationType::Determine(
                metadata.load_type,
                metadata
                    .history_item
                    .as_ref()
                    .is_some_and(|item| item.form_data.is_some()),
                false,
            );
            metadata.requestor_origin = metadata
                .history_item
                .as_ref()
                .and_then(|item| item.requestor_origin.clone());
        }
    }
}
