//! Stable browsing context across main-document replacements. The embedder
//! chooses the Page handle P and how it runs. No tab strip or native window
//! is required. See content/public/browser/web_contents.h:155-178 and
//! content/public/browser/page.h:33-66.
//!
//! Each WebContents owns the primary and provisional Page handles, its
//! NavigationController and its session storage namespace across navigations.
pub mod history;
pub use dom_storage::SessionStorageNamespace;
pub use history::{HistoryEntry, HistoryNavigation, NavigationController};
use loader::network::URLRequest;
use navigation_history::{FrameLoadType, HistoryItemSnapshot};
use std::sync::Arc;

/// Visible navigation metadata provided by the embedder. The displayed
/// address can differ from the resource URL of a browser-supplied document.
#[derive(Default)]
pub struct PageStatus {
    pub location: String,
    pub title: String,
    pub loading: bool,
    /// Monotonic estimate for this navigation, in percent.
    pub load_progress: u8,
}

/// A reply from the outgoing Page can update its saved state even while
/// the embedder displays a newer pending address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusChange {
    Outgoing,
    Updated,
    LocationChanged,
}

struct Preparation<Intent> {
    generation: u64,
    token: u64,
    request: URLRequest,
    intent: Intent,
}

struct PendingNavigation<P> {
    deferred: Option<Box<URLRequest>>,
    generation: u64,
    page: Option<P>,
    previous: PageStatus,
    user_activated: bool,
}

/// The native client only needs the selected entry and whether to refresh
/// the visible address. The joint history list stays in the controller.
pub struct HistoryCommit {
    pub entry: HistoryEntry,
    pub location_changed: bool,
}

/// The host chooses the live Page handle and any metadata retained for
/// an auxiliary navigation. Intent carries opaque UI choices across UpdateState.
pub struct WebContents<P, Host = (), Intent = ()> {
    next_token: u64,
    preparation: Option<Box<Preparation<Intent>>>,
    page: Option<P>,
    pending_navigation: Option<PendingNavigation<P>>,
    document_generation: u64,
    pub status: PageStatus,
    pub name: String,
    pub navigation_host: Option<Host>,
    controller: NavigationController,
    session_storage: Arc<SessionStorageNamespace>,
}

impl<P, Host, Intent> WebContents<P, Host, Intent> {
    /// The embedder supplies the joint history and storage shared by replacements.
    pub fn new(
        page: Option<P>,
        status: PageStatus,
        controller: NavigationController,
        session_storage: Arc<SessionStorageNamespace>,
    ) -> Self {
        Self {
            page,
            status,
            name: String::new(),
            navigation_host: None,
            next_token: 0,
            preparation: None,
            pending_navigation: None,
            document_generation: 0,
            controller,
            session_storage,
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

    pub fn session_storage(&self) -> &Arc<SessionStorageNamespace> {
        &self.session_storage
    }

    /// The joint entries are immutable snapshots. A pending traversal can
    /// select a different position without changing the committed entry.
    pub fn history(&self) -> &[Arc<HistoryItemSnapshot>] {
        self.controller.history()
    }

    pub fn history_index(&self) -> usize {
        self.controller.history_index()
    }

    pub fn current_history_index(&self) -> usize {
        self.controller.current_history_index()
    }

    pub fn history_index_for_offset(&self, delta: isize) -> Option<usize> {
        self.controller.history_index_for_offset(delta)
    }

    pub fn go_to_offset(&self, delta: isize) -> Option<HistoryNavigation> {
        self.controller.go_to_offset(delta)
    }

    /// The committed entry wins over a provisional address. The visible
    /// URL is only needed when reloading before the first commit.
    pub fn reload(&self) -> HistoryNavigation {
        self.controller.reload(&self.status.location)
    }

    pub fn update_history_state(&mut self, item: Arc<HistoryItemSnapshot>) {
        self.controller.update_history_state(item);
    }

    /// Refresh the destination and its neighbours after the outgoing Page
    /// has saved its state, preserving any request-specific load type.
    pub fn prepare_request(&self, request: &mut URLRequest, fallback: FrameLoadType) {
        self.controller.prepare_navigation(request, fallback);
    }

    /// Updates from the outgoing Page must survive cancellation without
    /// overwriting the address being displayed for the pending navigation.
    pub fn primary_status_mut(&mut self) -> &mut PageStatus {
        match &mut self.pending_navigation {
            Some(pending) => &mut pending.previous,
            None => &mut self.status,
        }
    }

    pub fn update_primary_status(
        &mut self,
        url: String,
        title: String,
        loading: bool,
    ) -> StatusChange {
        let status = self.primary_status_mut();
        status.loading = loading;
        // The underlying data document must not replace the browser's address.
        let changed = !status.location.starts_with("about:")
            && !url.starts_with("data:")
            && !url.is_empty()
            && status.location != url;
        if changed {
            status.location = url;
        }
        if !title.is_empty() && status.location != "about:home" {
            status.title = title;
        }
        if self.pending_navigation.is_some() {
            StatusChange::Outgoing
        } else if changed {
            StatusChange::LocationChanged
        } else {
            StatusChange::Updated
        }
    }

    /// Return the visible status only when this progress belongs to it.
    pub fn update_load_progress(&mut self, progress: u8) -> Option<&PageStatus> {
        let status = self.primary_status_mut();
        status.load_progress = status.load_progress.max(progress);
        self.pending_navigation.is_none().then_some(&self.status)
    }

    /// Keep only the most recent request while the outgoing Page saves state.
    /// Tokens are local to this browsing context, just like Page generations.
    pub fn prepare_navigation(
        &mut self,
        generation: u64,
        request: URLRequest,
        intent: Intent,
    ) -> u64 {
        self.next_token += 1;
        self.preparation = Some(Box::new(Preparation {
            generation,
            token: self.next_token,
            request,
            intent,
        }));
        self.next_token
    }

    /// A prior navigation committed before UpdateState. Its replacement Page
    /// must save the new entry. Replies from the retired Page are now stale.
    pub fn retarget_preparation(&mut self, generation: u64) -> Option<u64> {
        let pending = self.preparation.as_mut()?;
        if pending.generation == generation {
            return None;
        }
        pending.generation = generation;
        Some(pending.token)
    }

    /// A terminal Page failure can release its own request without a token.
    pub fn resume_navigation(
        &mut self,
        generation: u64,
        token: Option<u64>,
    ) -> Option<(URLRequest, Intent)> {
        let pending = self.preparation.as_ref()?;
        if pending.generation != generation || token.is_some_and(|t| t != pending.token) {
            return None;
        }
        let pending = self.preparation.take()?;
        Some((pending.request, pending.intent))
    }

    pub fn cancel_preparation(&mut self) -> bool {
        self.preparation.take().is_some()
    }

    /// Reserve the destination before creating its producer. Only that
    /// generation may attach, commit or discard the pending Page.
    pub fn begin_navigation(
        &mut self,
        request: &URLRequest,
        location: String,
        title: String,
    ) -> u64 {
        self.cancel_preparation();
        self.controller.begin_navigation(request);
        let status = PageStatus {
            location,
            title,
            loading: true,
            load_progress: 10,
        };
        let outgoing = std::mem::replace(&mut self.status, status);
        let previous = self
            .pending_navigation
            .take()
            .map_or(outgoing, |pending| pending.previous);
        self.document_generation += 1;
        self.pending_navigation = Some(PendingNavigation {
            deferred: None,
            generation: self.document_generation,
            page: None,
            previous,
            user_activated: request
                .navigation
                .as_ref()
                .is_some_and(|metadata| metadata.had_transient_user_activation),
        });
        self.document_generation
    }

    /// A producer may have to wait for the first viewport. Keep its request
    /// on the reservation so cancellation and replacement retire both.
    pub fn defer_pending_request(
        &mut self,
        generation: u64,
        request: URLRequest,
    ) -> Result<(), URLRequest> {
        let Some(pending) = self.pending_navigation.as_mut() else {
            return Err(request);
        };
        if pending.generation != generation || pending.page.is_some() || pending.deferred.is_some()
        {
            return Err(request);
        }
        pending.deferred = Some(Box::new(request));
        Ok(())
    }

    pub fn take_pending_request(&mut self) -> Option<(u64, URLRequest)> {
        let pending = self.pending_navigation.as_mut()?;
        Some((pending.generation, *pending.deferred.take()?))
    }

    pub fn attach_pending_page(&mut self, generation: u64, page: P) -> Result<(), P> {
        let Some(pending) = self.pending_navigation.as_mut() else {
            return Err(page);
        };
        if pending.generation != generation || pending.page.is_some() {
            return Err(page);
        }
        pending.deferred = None;
        pending.page = Some(page);
        Ok(())
    }

    /// Navigator::DidNavigate checks the final origin after redirects.
    /// For cross-origin loads require activation on the navigation itself.
    pub fn can_hold_previous_paint(&self, committed_url: &str) -> bool {
        let Some(pending) = &self.pending_navigation else {
            return false;
        };
        if pending.user_activated {
            return true;
        }
        let origin = |s: &str| url::Url::parse(s).ok().map(|u| u.origin());
        matches!((origin(&pending.previous.location), origin(committed_url)),
            (Some(old), Some(new)) if old == new)
    }

    /// A stale commit or an unbound destination leaves the live Page intact.
    /// On success return ownership of the previous producer to the embedder.
    pub fn commit_pending_navigation(&mut self, generation: u64) -> Option<P> {
        if self.pending_generation() != Some(generation) {
            return None;
        }
        let page = self.pending_navigation.as_mut()?.page.take()?;
        self.pending_navigation = None;
        self.controller.primary_page_replaced();
        self.page.replace(page)
    }

    /// Source: NavigationControllerImpl::DiscardPendingEntry. Cancelling an
    /// uncommitted producer leaves the last committed Page and entries intact.
    pub fn discard_pending_navigation(&mut self, generation: u64) -> bool {
        if self.pending_generation() != Some(generation) {
            return false;
        }
        self.controller.discard_pending_entry();
        self.status = self.pending_navigation.take().unwrap().previous;
        true
    }

    /// A commit updates the primary Page's display URL. An outgoing Page may
    /// still report a same-document commit while another address is pending.
    pub fn commit_history(
        &mut self,
        item: Arc<HistoryItemSnapshot>,
        load: FrameLoadType,
    ) -> HistoryCommit {
        let visible = self.pending_navigation.is_none();
        let status = self.primary_status_mut();
        let changed = status.location != item.url
            && !(status.location.starts_with("about:") && item.url.starts_with("data:"));
        if changed {
            status.location.clone_from(&item.url);
        }
        let display_url = match &self.pending_navigation {
            Some(pending) => &pending.previous.location,
            None => &self.status.location,
        };
        self.controller
            .commit_history(item, load, display_url, self.page.is_some());
        HistoryCommit {
            entry: self
                .controller
                .committed_entry()
                .expect("a main-frame commit selects an entry"),
            location_changed: visible && changed,
        }
    }

    pub fn commit_child_history(
        &mut self,
        item: Arc<HistoryItemSnapshot>,
        load: FrameLoadType,
    ) -> Option<HistoryCommit> {
        self.controller.commit_child_history(item, load);
        Some(HistoryCommit {
            entry: self.controller.committed_entry()?,
            location_changed: false,
        })
    }
}
