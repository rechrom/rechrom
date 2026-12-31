// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/html_anchor_element.cc:137-206,366-430,441-531
// Source: core/html/anchor_element_utils.cc:279-287

use crate::utils::{DownloadNavigateEventParams, NavigateDispatchResult};
use interaction_event_dispatch::bindings::script_invocation::ScriptInvocation;
use navigation_request::{
    frame::{FrameLoadRequest, FrameLoadRequestEnvironment},
    policy::NavigationEventModifiers,
    resource::ResourceRequest,
};
use std::rc::Rc;
pub enum AnchorNavigationLookup {
    Ready(Rc<dyn AnchorNavigationTarget>),
    Pending(Rc<dyn AnchorNavigationPending>),
    Denied,
}
// Kept: Blink FrameLoader's pending navigation of HTMLAnchorElement::NavigateToHyperlink (html_anchor_element.cc), impl in browser (anchor_navigation).
pub trait AnchorNavigationPending {
    /// Resumes the source statements AFTER FindOrCreateFrameForNavigation.
    /// Pending never stands in for a fabricated Frame or an accepted window.
    fn Resume(&self, continuation: Box<dyn FnOnce(Option<Rc<dyn AnchorNavigationTarget>>)>);
}
// Kept: Blink Frame::Navigate (virtual: LocalFrame and RemoteFrame), impls in browser (anchor_navigation).
pub trait AnchorNavigationTarget {
    fn IsCurrentFrame(&self) -> bool;
    fn NavigateStandard(&self, request: Rc<FrameLoadRequest>);
    fn NavigateStandardWithInvocation(
        &self,
        request: Rc<FrameLoadRequest>,
        invocation: Option<&dyn ScriptInvocation>,
    ) {
        let _ = invocation;
        self.NavigateStandard(request);
    }
}

/// The anchor's LocalFrame as HTMLAnchorElement::HandleClick /
/// NavigateToHyperlink and anchor_element_utils.cc reach it: the frame's own
/// state FrameLoadRequest reads (its event clock, CurrentInputEvent's start
/// time, transient user activation; the DocumentLoader referrer policy and
/// DevTools issue report through the client), CurrentInputEvent's
/// navigation modifiers, the frame's task runner with EventHandler's delayed
/// navigation task handle, and LocalFrame::Client(). Document facts (URL
/// completion, origin, outgoing referrer, security context, ad and sandbox
/// state), SecurityPolicy::GenerateReferrer, runtime features and use
/// counters are read by the source helpers from the anchor's own Document;
/// the server-side image map point is read from the frame's own LayoutView
/// (`IAnchorActions::ServerMapPoint`, over the FrameHost).
// Kept: Blink LocalFrame of HTMLAnchorElement::HandleClick (html_anchor_element.cc), impl in interaction (frame.rs).
pub trait AnchorFrame: FrameLoadRequestEnvironment {
    /// CurrentInputEvent::Get()'s navigation modifiers (navigation_policy.cc).
    fn CurrentInputNavigationModifiers(&self) -> Option<NavigationEventModifiers>;
    /// GetDocument().GetTaskRunner(kDOMManipulation)->PostDelayedTask
    /// (html_anchor_element.cc:192-199), its handle kept by
    /// LocalFrame::GetEventHandler().SetDelayedNavigationTaskHandle: a later
    /// post replaces (cancels) the earlier, and EventHandler::Clear cancels
    /// it.
    fn PostDelayedNavigationTask(&self, task: Box<dyn FnOnce()>);
    /// LocalFrame::Client().
    fn Client(&self) -> Rc<dyn IAnchorNavigationClient>;
}

/// Only the LocalFrameClient operations reached by links and areas.
// Kept: Blink LocalFrameClient and FrameTree navigation operations (local_frame_client.h, frame_tree.cc).
pub trait IAnchorNavigationClient {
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
    /// The FrameLoader's DocumentLoader initiator state token
    /// (LocalDOMWindow::GetPolicyContainer / navigation initiator state).
    fn InitiatorStateToken(&self) -> [u64; 2];
}
