//! Stable browsing context across main-document replacements. The embedder
//! chooses the Page handle P and how it runs. No tab strip or native window
//! is required. See content/public/browser/web_contents.h:155-178 and
//! content/public/browser/page.h:33-66.
//!
//! NavigationController's pending and committed entries live here together.
//! Each WebContents owns its session storage namespace across navigations.
use navigation_history::{
    FrameLoadType, HistoryItemIdentitySource, HistoryItemSnapshot, NativeHistoryItemIdentitySource,
    NavigationRequestMetadata, WebNavigationType,
};
use std::{collections::BTreeMap, sync::Arc};

/// Visible navigation metadata provided by the embedder. The displayed
/// address can differ from the resource URL of a browser-supplied document.
#[derive(Default)]
pub struct PageStatus {
    pub location: String,
    pub title: String,
    pub loading: bool,
}

struct PendingNavigation<P> {
    generation: u64,
    history_index: Option<usize>,
    page: Option<P>,
    previous: PageStatus,
}

pub struct WebContents<P> {
    page: Option<P>,
    pending_navigation: Option<PendingNavigation<P>>,
    document_generation: u64,
    pub status: PageStatus,
    pub name: String,
    pub navigation_host: Option<crate::page::NavigationHostMetadata>,
    history: Vec<Arc<HistoryItemSnapshot>>,
    history_display_urls: BTreeMap<i64, String>,
    history_index: usize,
    /// A newly admitted Page must not use its predecessor's same-document key.
    pub history_document_generation: Option<u64>,
    session_storage: Arc<crate::page::SessionStorageNamespace>,
}

impl<P> WebContents<P> {
    pub fn new(page: Option<P>, status: PageStatus) -> Self {
        Self {
            page,
            status,
            name: String::new(),
            navigation_host: None,
            pending_navigation: None,
            document_generation: 0,
            history: Vec::new(),
            history_display_urls: BTreeMap::new(),
            history_index: 0,
            history_document_generation: None,
            session_storage: crate::page::SessionStorageNamespace::new(),
        }
    }

    pub fn primary_page(&self) -> Option<&P> {
        self.page.as_ref()
    }

    pub fn pending_page(&self) -> Option<&P> {
        self.pending_navigation.as_ref()?.page.as_ref()
    }

    pub fn pending_generation(&self) -> Option<u64> {
        self.pending_navigation
            .as_ref()
            .map(|pending| pending.generation)
    }

    pub fn document_generation(&self) -> u64 {
        self.document_generation
    }

    pub fn session_storage(&self) -> &Arc<crate::page::SessionStorageNamespace> {
        &self.session_storage
    }

    pub fn history(&self) -> &[Arc<HistoryItemSnapshot>] {
        &self.history
    }

    pub fn history_index(&self) -> usize {
        self.history_index
    }

    /// Updates from the outgoing Page must survive cancellation without
    /// overwriting the address being displayed for the pending navigation.
    pub fn primary_status_mut(&mut self) -> &mut PageStatus {
        match &mut self.pending_navigation {
            Some(pending) => &mut pending.previous,
            None => &mut self.status,
        }
    }

    /// Source: NavigationControllerImpl::GetCurrentEntryIndex/GetIndexForOffset.
    /// A pending new URL does not fabricate an entry after the committed one.
    pub fn current_history_index(&self) -> usize {
        self.pending_navigation
            .as_ref()
            .and_then(|pending| pending.history_index)
            .unwrap_or(self.history_index)
    }

    pub fn history_index_for_offset(&self, delta: isize) -> Option<usize> {
        self.current_history_index()
            .checked_add_signed(delta)
            .filter(|index| *index < self.history.len())
    }

    /// Reserve the destination before creating its producer. Only that
    /// generation may attach, commit or discard the pending Page.
    pub fn begin_navigation(
        &mut self,
        request: &loader::network::URLRequest,
        location: String,
        title: String,
    ) -> u64 {
        let history_index = request.navigation.as_ref().and_then(|metadata| {
            (metadata.load_type.IsTraversal() || metadata.load_type.IsReload())
                .then_some(metadata.history_item.as_ref())
                .flatten()
                .and_then(|item| {
                    self.history.iter().position(|entry| {
                        item.session_entry_id.map_or(
                            entry.item_sequence_number == item.item_sequence_number,
                            |id| entry.session_entry_id == Some(id),
                        )
                    })
                })
        });
        let status = PageStatus {
            location,
            title,
            loading: true,
        };
        let outgoing = std::mem::replace(&mut self.status, status);
        let previous = self
            .pending_navigation
            .take()
            .map_or(outgoing, |pending| pending.previous);
        self.document_generation += 1;
        self.pending_navigation = Some(PendingNavigation {
            generation: self.document_generation,
            history_index,
            page: None,
            previous,
        });
        self.document_generation
    }

    pub fn attach_pending_page(&mut self, generation: u64, page: P) -> Result<(), P> {
        let Some(pending) = self.pending_navigation.as_mut() else {
            return Err(page);
        };
        if pending.generation != generation || pending.page.is_some() {
            return Err(page);
        }
        pending.page = Some(page);
        Ok(())
    }

    /// A stale commit or an unbound destination leaves the live Page intact.
    /// On success return ownership of the previous producer to the embedder.
    pub fn commit_pending_navigation(&mut self, generation: u64) -> Option<P> {
        if self.pending_generation() != Some(generation) {
            return None;
        }
        let page = self.pending_navigation.as_mut()?.page.take()?;
        self.pending_navigation = None;
        self.page.replace(page)
    }

    /// Source: NavigationControllerImpl::DiscardPendingEntry. Cancelling an
    /// uncommitted producer leaves the last committed Page and entries intact.
    pub fn discard_pending_navigation(&mut self, generation: u64) -> bool {
        if self.pending_generation() != Some(generation) {
            return false;
        }
        self.status = self.pending_navigation.take().unwrap().previous;
        true
    }

    /// Commit notifications carry values only; no host operation reaches back
    /// into a Page's loader or Window to reconstruct session history.
    pub fn commit_history(&mut self, item: Arc<HistoryItemSnapshot>, load: FrameLoadType) {
        let mut item = item;
        if self.status.location.starts_with("about:") && item.url.starts_with("data:") {
            self.history_display_urls
                .insert(item.item_sequence_number, self.status.location.clone());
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
    pub fn commit_child_history(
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

    pub fn history_url<'a>(&'a self, item: &'a HistoryItemSnapshot) -> &'a str {
        self.history_display_urls
            .get(&item.item_sequence_number)
            .map(String::as_str)
            .unwrap_or(&item.url)
    }

    /// The browser owns the joint session-history list. New Pages receive
    /// immutable snapshots, retaining identities without a source-realm owner.
    pub fn prepare_navigation(
        &self,
        request: &mut loader::network::URLRequest,
        fallback_load: FrameLoadType,
    ) {
        let metadata = request
            .navigation
            .get_or_insert_with(|| NavigationRequestMetadata {
                load_type: fallback_load,
                history_item: None,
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
        let destination = metadata.history_item.as_ref().and_then(|item| {
            self.history.iter().position(|entry| {
                item.session_entry_id.map_or(
                    entry.item_sequence_number == item.item_sequence_number,
                    |id| entry.session_entry_id == Some(id),
                )
            })
        });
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
