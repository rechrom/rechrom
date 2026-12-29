//! [`LocalFrameClient`]: Blink's LocalFrameClient (local_frame_client.h) and
//! the LocalFrame navigation entry it backs, as one frame's Interaction
//! reaches them: navigation (anchors, drops, form submission), the frame
//! lookup FrameLoadRequest targets, downloads, link-audit pings, the
//! Navigation API's navigate event, the referrer/initiator facts of the
//! frame's DocumentLoader and DevTools issue reporting, the initial-scroll
//! notice and DNS prefetch. One per frame (Blink's LocalFrame::Client()).
//!
//! It sits here, with FrameLoadRequest, rather than next to `FrameView` in
//! `interaction_hit_testing::frame`: its navigation calls carry the
//! FrameLoadRequest / ResourceRequest values of core/loader, which this
//! package owns. Every package from the default actions up names it.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/frame/local_frame_client.h,
//! core/frame/local_frame.cc (Navigate), core/page/frame_tree.cc
//! (FindOrCreateFrameForNavigation), core/html/html_anchor_element.cc
//! (NavigateToHyperlink, SendPings), core/html/anchor_element_utils.cc
//! (the download navigate event), core/loader/frame_loader.cc
//! (ScheduleFormSubmission preconditions), core/loader/
//! frame_load_request.cc:87-135, core/editing/frame_selection.cc
//! (DidChangeInitialScrollState via LocalFrameClient::
//! DidChangeScrollOffset), core/html/html_anchor_element.cc
//! (PrefetchDNS through WebPrescientNetworking).
use std::rc::Rc;

use crate::bindings::core::v8::script_promise::ScriptInvocation;
use crate::core::html::anchor_element_utils::{DownloadNavigateEventParams, NavigateDispatchResult};
use crate::core::html::html_anchor_element::AnchorNavigationLookup;
use crate::core::loader::frame_load_request::{FrameLoadRequest, FrameNavigationTarget};
use crate::core::loader::navigation_policy::NavigationPolicy;
use crate::core::loader::resource_request::{ReferrerPolicy, ResourceRequest};
use crate::default_actions_unit::DefaultActionsHost;

/// Blink LocalFrameClient (local_frame_client.h) with LocalFrame::Navigate,
/// for one frame.
// Kept: Blink LocalFrameClient (virtual, local_frame_client.h), impls in browser (LocalFrameClientImpl, anchor_navigation).
pub trait LocalFrameClient {
    /// LocalFrame::Navigate(FrameLoadRequest, WebFrameLoadType::kStandard)
    /// of this frame with `policy` (local_frame.cc Navigate): an anchor
    /// activation, a dropped URL, a form submission.
    fn Navigate(&self, request: Rc<FrameLoadRequest>, policy: NavigationPolicy);
    /// DragController::PerformDrag's navigation of the local root to a
    /// dropped URL (drag_controller.cc: a FrameLoadRequest with no origin
    /// window, LocalFrame::Navigate): the first URL in the foreground, later
    /// ones in the background; `user_activation` is the frame's transient
    /// activation.
    fn NavigateDroppedURL(&self, url: &str, foreground: bool, user_activation: bool);
    /// FrameTree::FindOrCreateFrameForNavigation (frame_tree.cc): the frame
    /// `target` names from this frame, or a new window once the embedder
    /// admits it.
    fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup;
    /// LocalFrameClient::DownloadURL.
    fn DownloadURL(&self, request: Rc<ResourceRequest>);
    /// PingLoader::SendLinkAuditPing's keepalive fetch.
    fn FetchLinkAuditPing(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    );
    /// NavigationApi::DispatchNavigateEvent for a download navigation
    /// (anchor_element_utils.cc).
    fn DispatchNavigateEvent(
        &self,
        invocation: &dyn ScriptInvocation,
        params: DownloadNavigateEventParams,
    ) -> NavigateDispatchResult;
    /// NavigationApi::InformAboutCanceledNavigation for a dropped download
    /// navigation.
    fn InformAboutCanceledNavigationDropped(&self, invocation: &dyn ScriptInvocation);
    /// LocalDOMWindow::stop (local_dom_window.cc:1512-1517).
    fn StopAllLoaders(&self, events: &dyn DefaultActionsHost);
    /// FrameLoader's form-submission preconditions (frame_loader.cc
    /// ScheduleFormSubmission: the target frame may navigate, the source
    /// Document's parsing is cancelled with readystatechange through
    /// `events`). False when the submission must not navigate.
    fn PrepareFormNavigation(
        &self,
        target: &FrameNavigationTarget,
        events: &dyn DefaultActionsHost,
    ) -> bool;
    /// The FrameLoader's DocumentLoader initiator state token
    /// (LocalDOMWindow::GetPolicyContainer / navigation initiator state).
    fn InitiatorStateToken(&self) -> [u64; 2];
    /// ExecutionContext::GetReferrerPolicy: the DocumentLoader's current
    /// history item policy.
    fn DocumentReferrerPolicy(&self) -> ReferrerPolicy;
    /// AuditsIssue::ReportPartitioningBlobURLIssue (DevTools).
    fn ReportPartitioningBlobURLIssue(&self, url: &str);
    /// LocalFrameClient::DidChangeScrollOffset's initial-scroll notice:
    /// DocumentLoader::GetInitialScrollState().was_scrolled_by_user
    /// (frame_selection.cc, scroll by the user before load).
    fn DidChangeInitialScrollState(&self);
    /// WebPrescientNetworking::PrefetchDNS for a hovered link's host
    /// (html_anchor_element.cc HandleMouseOver).
    fn PrefetchDNS(&self, url: &str);
}
