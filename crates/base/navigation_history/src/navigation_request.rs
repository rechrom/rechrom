//! Immutable navigation/commit facts crossing the loader boundary.
//! Chromium public/web/web_navigation_type.h:36-45;
//! core/loader/frame_loader.cc:632-655,830-833;
//! web_navigation_params.h and document_loader.cc:602-605,657-662.
use crate::{FrameLoadType, HistoryItemSnapshot, RequestorOrigin};
use std::sync::Arc;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebNavigationType {
    LinkClicked,
    FormSubmitted,
    BackForward,
    Reload,
    FormResubmittedBackForward,
    FormResubmittedReload,
    Restore,
    Other,
}
impl WebNavigationType {
    pub fn Determine(load: FrameLoadType, is_form_submission: bool, have_event: bool) -> Self {
        if is_form_submission {
            if load.IsReload() {
                return Self::FormResubmittedReload;
            }
            if load == FrameLoadType::BackForward {
                return Self::FormResubmittedBackForward;
            }
            return Self::FormSubmitted;
        }
        if have_event {
            return Self::LinkClicked;
        }
        if load.IsReload() {
            return Self::Reload;
        }
        if load == FrameLoadType::BackForward {
            return Self::BackForward;
        }
        if load == FrameLoadType::Restore {
            return Self::Restore;
        }
        Self::Other
    }
}
/// No Default: caller identifies the actual navigation producer. An absent
/// URLRequest field denotes missing navigation metadata, never an Other load.
#[derive(Clone, Debug)]
pub struct NavigationRequestMetadata {
    pub load_type: FrameLoadType,
    /// Traversal destination, or the previous item for reload propagation.
    /// Installed by DocumentLoader before the new Window/parser sees history.
    pub history_item: Option<Arc<HistoryItemSnapshot>>,
    /// Browser-owned session entries, in traversal order, on either side of
    /// the destination. Restored into the destination Window's native owners.
    pub back_entries: Arc<[Arc<HistoryItemSnapshot>]>,
    pub forward_entries: Arc<[Arc<HistoryItemSnapshot>]>,
    /// NavigationApiMethodTracker::GetSerializedState for this navigation.
    pub navigation_api_state: Option<Arc<[u8]>>,
    pub navigation_type: WebNavigationType,
    pub is_browser_initiated: bool,
    pub had_transient_user_activation: bool,
    pub requestor_origin: Option<RequestorOrigin>,
    /// Presence is WebNavigationParams::has_text_fragment_token; the value is
    /// the trusted-initiator bit attached to that exact propagated token.
    pub propagated_text_fragment_token: Option<bool>,
    pub internal_scroll_to_text_fragment: Option<String>,
}
impl NavigationRequestMetadata {
    /// A browser-initiated replay of a session-history item into one frame
    /// (NavigationControllerImpl::NavigateToEntry's per-frame
    /// FrameNavigationEntry; the navigation half of history_item.cc
    /// GenerateResourceRequest): no session entry arrays, no Navigation API
    /// state and no transient user activation.
    pub fn ForHistoryItem(
        item: Arc<HistoryItemSnapshot>,
        load_type: FrameLoadType,
        navigation_type: WebNavigationType,
        requestor_origin: Option<RequestorOrigin>,
    ) -> Self {
        Self {
            load_type,
            history_item: Some(item),
            back_entries: Arc::from([]),
            forward_entries: Arc::from([]),
            navigation_api_state: None,
            navigation_type,
            is_browser_initiated: true,
            had_transient_user_activation: false,
            requestor_origin,
            propagated_text_fragment_token: None,
            internal_scroll_to_text_fragment: None,
        }
    }
}
impl crate::SessionHistoryState {
    /// The view's counters after a committed main-frame navigation from
    /// `self`, the counters before it. With browser metadata they are the
    /// browser's entry arrays on either side of the destination
    /// (WebViewImpl::SetHistoryListFromNavigation, web_view_impl.cc:
    /// 3861-3896). Without it the renderer advances its own counters
    /// (RenderFrameImpl::UpdateNavigationHistory: a standard commit calls
    /// WebViewImpl::IncreaseHistoryListFromNavigation, pruning the forward
    /// entries); a replacement, reload or traversal keeps them, except that
    /// the first commit of an empty list makes its one entry.
    pub fn ForCommittedNavigation(
        self,
        metadata: Option<&NavigationRequestMetadata>,
        load: FrameLoadType,
    ) -> Self {
        match metadata {
            Some(metadata) => {
                let offset = metadata.back_entries.len() as i32;
                Self {
                    offset,
                    length: offset + 1 + metadata.forward_entries.len() as i32,
                }
            }
            None => {
                let mut state = self;
                if load == FrameLoadType::Standard || state.length <= 0 {
                    state.IncreaseHistoryListFromNavigation();
                }
                state
            }
        }
    }
}
