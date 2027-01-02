//! Navigation request and commit values shared by Document and Loader.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! public/web/web_frame_load_type.h:38-45, core/loader/history_item.h:77-150.
//! No history owner, sequence allocator or UUID generator is required to
//! carry a request or retain its immutable session entries.
#![allow(non_snake_case)]

mod navigation_request;
pub use navigation_request::{NavigationRequestMetadata, WebNavigationType};
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameLoadType {
    Standard,
    BackForward,
    Reload,
    ReplaceCurrentItem,
    ReloadBypassingCache,
    Restore,
}
impl FrameLoadType {
    pub fn IsTraversal(self) -> bool {
        matches!(self, Self::BackForward | Self::Restore)
    }
    pub fn IsReload(self) -> bool {
        matches!(self, Self::Reload | Self::ReloadBypassingCache)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserNavigationInvolvement {
    None,
    Activation,
    BrowserUI,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferrerPolicy {
    Default,
    Never,
    NoReferrerWhenDowngrade,
    Origin,
    OriginWhenCrossOrigin,
    SameOrigin,
    StrictOrigin,
    StrictOriginWhenCrossOrigin,
    Always,
}
/// Original immutable SecurityOrigin key, supplied by its owning context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestorOrigin {
    Tuple {
        scheme: String,
        host: String,
        port: u16,
    },
    Opaque(u64),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollRestorationType {
    #[default]
    Auto,
    Manual,
}
#[derive(Clone, Debug, Default)]
pub struct ScrollAnchorData {
    pub selector: String,
    pub offset: [f32; 2],
    pub simhash: u64,
}
#[derive(Clone, Debug, Default)]
pub struct ViewState {
    pub visual_viewport_scroll_offset: [f32; 2],
    pub scroll_offset: [f32; 2],
    pub page_scale_factor: f32,
    pub scroll_anchor_data: ScrollAnchorData,
}

/// HistoryItem's original lazy DocumentState source owner. The FormController
/// implements this interface; history neither copies controls nor imports DOM.
pub trait DocumentState {
    fn ToStateVector(&self) -> Vec<Rc<[u16]>>;
}
/// Immutable browser/renderer session-history boundary, corresponding to
/// HistoryItem::ToPageState/Create (history_item.cc:73-145,287-354). The form
/// body retains its original Send-safe immutable file/blob owners. Lazy form
/// state is materialized on the source sequence; neither DocumentState nor Rc
/// crosses to another Page. This in-process representation does not claim the
/// Chromium PageState wire format.
#[derive(Clone, Debug)]
pub struct HistoryItemSnapshot {
    /// Browser NavigationEntry identity, independent of any Frame's item
    /// sequence. A new renderer commit leaves it absent for host allocation.
    pub session_entry_id: Option<i64>,
    pub url: String,
    /// FrameNavigationEntry's committed origin, supplied by the embedding at
    /// publication. Distinct from the navigation request's initiator origin.
    pub committed_origin: Option<RequestorOrigin>,
    pub referrer: String,
    pub requestor_origin: Option<RequestorOrigin>,
    pub referrer_policy: ReferrerPolicy,
    pub target: String,
    pub document_state: Arc<[Arc<[u16]>]>,
    pub view_state: Option<ViewState>,
    pub scroll_restoration_type: ScrollRestorationType,
    pub item_sequence_number: i64,
    pub document_sequence_number: i64,
    pub navigation_api_key: String,
    pub navigation_api_id: String,
    pub state_object: Option<Arc<[u8]>>,
    pub navigation_api_state: Option<Arc<[u8]>>,
    pub form_data: Option<Arc<fileapi::encoded_form_data::EncodedFormData>>,
    pub form_content_type: Option<String>,
    /// Joint session history keeps each child's original frame/document item.
    /// Names survive renderer/frame-token replacement; DOM node IDs do not.
    pub children: Arc<[ChildHistoryItemSnapshot]>,
}

#[derive(Clone, Debug)]
pub struct ChildHistoryItemSnapshot {
    pub unique_name: String,
    pub item: Arc<HistoryItemSnapshot>,
}
impl HistoryItemSnapshot {
    /// Browser entry identity differs from the frame-item identity tree. State
    /// updates and asynchronous commit acknowledgements compare the latter.
    pub fn SameItemTree(&self, other: &Self) -> bool {
        self.item_sequence_number == other.item_sequence_number
            && self.document_sequence_number == other.document_sequence_number
            && self.children.len() == other.children.len()
            && self.children.iter().all(|child| {
                other
                    .children
                    .iter()
                    .find(|other| other.unique_name == child.unique_name)
                    .is_some_and(|other| child.item.SameItemTree(&other.item))
            })
    }
}

/// OldDocumentInfoForCommit::UnloadTimingInfo, frame_loader.cc1531-1544.
/// Time values remain in the original document clock's monotonic domain.
#[derive(Clone, Copy, Debug)]
pub struct UnloadEventTiming {
    pub can_request_from_previous_document: bool,
    pub event_start: std::time::Instant,
    pub event_end: std::time::Instant,
}

/// WebViewImpl's browser-provided session-history counters, not an entries
/// store. Source web_view_impl.h:911-918, .cc:3861-3896.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionHistoryState {
    pub offset: i32,
    pub length: i32,
}
impl Default for SessionHistoryState {
    fn default() -> Self {
        Self {
            offset: -1,
            length: 0,
        }
    }
}
impl SessionHistoryState {
    pub fn SetHistoryListFromNavigation(&mut self, offset: i32, length: i32) {
        assert!(offset >= -1 && offset < length && length <= 50);
        self.offset = offset;
        self.length = length;
    }
    pub fn IncreaseHistoryListFromNavigation(&mut self) {
        self.offset = (self.offset + 1).min(49);
        self.length = self.offset + 1;
    }
    pub fn HistoryBackListCount(&self) -> i32 {
        self.offset.max(0)
    }
    pub fn HistoryForwardListCount(&self) -> i32 {
        self.length - self.HistoryBackListCount() - 1
    }
    /// LocalFrameClientImpl.cc:824-843, before GoToEntryAtOffset is sent.
    pub fn CanNavigateBackForward(&self, delta: i32) -> bool {
        delta <= self.HistoryForwardListCount() && delta >= -self.HistoryBackListCount()
    }
}

/// Host admission failures retain unconsumed form state for a later retry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormStateRestoreError {
    NativeFileReaderUnavailable,
    NativeFileUnavailable(String),
}
