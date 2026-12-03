use crate::bindings::core::v8::script_promise::ScriptInvocation;
use crate::default_actions_unit::default_event_handler::anchor::{AnchorEnvironment, DefaultActions};
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/html_anchor_element.cc:137-206,366-430,441-531
// Source: core/html/anchor_element_utils.cc:279-287
// ResourceRequest/FrameLoadRequest remain with the loader owner. These narrow
// host calls preserve their source order and identity, including delayed tasks.

use crate::core::loader::frame_load_request::FrameLoadRequest;
use crate::core::loader::resource_request::{ReferrerPolicy, RequestorOrigin, ResourceRequest};
use crate::core::html::anchor_element_utils::AnchorNavigationApi;
use crate::core::loader::navigation_policy::{
    NavigationEventModifiers, NavigationPolicy, NavigationPolicyFromEvent,
};
use interaction_event_dispatch::core::{
    dom::events::event::{EventRef, EventTargetRef},
    events::keyboard_event::KeyboardEvent,
};
use interaction_input::base::time::time::TimeTicks;
use std::{cell::RefCell, rc::Rc};

// Kept: embedder service, the handle of a task posted on the frame's task runner.
pub trait AnchorNavigationTaskHandle {}
pub enum AnchorNavigationLookup {
    Ready(Rc<dyn AnchorNavigationTarget>),
    Pending(Rc<dyn AnchorNavigationPending>),
    Denied,
}
// Kept: documented upward facet, the one facet of the browser's pending
// auxiliary-window creation (PendingAuxiliaryNavigation): the continuation of
// FindOrCreateFrameForNavigation once the embedding admits the window.
pub trait AnchorNavigationPending {
    /// Resumes the source statements AFTER FindOrCreateFrameForNavigation.
    /// Pending never stands in for a fabricated Frame or an accepted window.
    fn Resume(&self, continuation: Box<dyn FnOnce(Option<Rc<dyn AnchorNavigationTarget>>)>);
}
// Kept: Blink virtual Frame::Navigate with two real impls (the local and the
// auxiliary navigation target).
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

/// LocalFrame's retained loader/navigation services. DOM facts and source
/// hyperlink decisions stay in HTMLAnchorElementBase; the embedding supplies
/// the live request, FrameTree, network and task owners at this small boundary.
/// anchor_element_utils.cc reads the same LocalFrame / Document (download
/// policy, referrer, pings), formerly `AnchorElementUtilsEnvironment`.
// Kept: documented upward facet, the one anchor-navigation facet the browser
// frame (NativeAnchorNavigationHost) implements.
pub trait AnchorNavigationHost {
    fn ServerMapContentPoint(
        &self,
        target: u64,
        absolute: &foundation::gfx::PointF,
    ) -> Option<(f32, f32, f32)>;
    fn CurrentInputNavigationModifiers(&self) -> Option<NavigationEventModifiers>;
    fn NewTabModifierSetFromIsolatedWorld(&self) -> bool;
    fn SendPings(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        completed_url: &str,
        ping_attribute: Option<&str>,
    );
    fn CanReadContent(&self, completed_url: &str) -> bool;
    fn HandleDownloadAttribute(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        source: EventTargetRef,
        download: &str,
        completed_url: &str,
        is_trusted: bool,
        request: Rc<ResourceRequest>,
    );
    fn PostDelayedNavigationTask(
        &self,
        task: Box<dyn FnOnce()>,
    ) -> Rc<dyn AnchorNavigationTaskHandle>;
    fn SetDelayedNavigationTaskHandle(&self, handle: Rc<dyn AnchorNavigationTaskHandle>);
    fn CreateHyperlinkFrameLoadRequest(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) -> Option<Rc<FrameLoadRequest>>;
    fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup;
    fn HrefTranslateEnabled(&self) -> bool;
    // anchor_element_utils.cc and PingLoader.
    fn HasTransientUserActivation(&self) -> bool;
    fn IsAdFrame(&self) -> bool;
    fn IsAdScriptInStack(&self) -> bool;
    fn SandboxedDownloads(&self) -> bool;
    fn RequestorOrigin(&self) -> RequestorOrigin;
    fn DocumentReferrerPolicy(&self) -> ReferrerPolicy;
    fn OutgoingReferrer(&self) -> String;
    fn GenerateReferrer(&self, policy: ReferrerPolicy, url: &str, source: &str) -> String;
    fn NavigationApi(&self) -> &dyn AnchorNavigationApi;
    fn DownloadURL(&self, request: Rc<ResourceRequest>);
    fn HyperlinkAuditingEnabled(&self) -> bool;
    fn HasArchive(&self) -> bool;
    fn CompleteURL(&self, url: &str) -> String;
    fn DocumentURL(&self) -> String;
    fn IsHTTPFamily(&self, url: &str) -> bool;
    fn IsHTTP(&self, url: &str) -> bool;
    fn CanAccessPingOrigin(&self, url: &str) -> bool;
    fn FetchLinkAuditPing(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    );
    fn CountUse(&self, feature: &'static str);
    fn CountDeprecation(&self, feature: &'static str);
    fn DownloadAttributeTooLong(&self, length: usize);
}
pub struct HTMLAnchorElementBase {
    environment: Rc<AnchorEnvironment>,
}
impl HTMLAnchorElementBase {
    pub fn new(environment: Rc<AnchorEnvironment>) -> Rc<Self> {
        Rc::new(Self { environment })
    }
    pub fn IsLiveLink(&self) -> bool {
        self.environment.IsLink() && !self.environment.IsEditable()
    }
    pub fn HasActivationBehavior(&self) -> bool {
        self.environment.IsLink()
    }
    pub fn SetActive(&self, active: bool) {
        if active && self.environment.IsEditable() {
            return;
        }
        self.environment.SetBaseActive(active);
    }
    pub fn DefaultEventHandler(
        self: &Rc<Self>,
        event: &EventRef,
        invocation: Option<&dyn ScriptInvocation>,
        actions: &DefaultActions<'_, '_>,
    ) {
        if self.environment.IsLink() {
            let keyboard = self.environment.KeyboardEvent(event);
            let enter = keyboard
                .as_ref()
                .is_some_and(|event| KeyboardEvent::IsEnterKeyKeydownEvent(Some(&event.borrow())));
            if self.environment.IsFocused() && enter && self.IsLiveLink() {
                event.borrow_mut().BaseEventMut().SetDefaultHandled();
                actions.DispatchSimulatedClick(event);
                return;
            }
            let is_click = {
                let event = event.borrow();
                matches!(event.BaseEvent().r#type(), "click" | "auxclick") && event.IsMouseEvent()
            };
            if is_click
                && matches!(self.environment.MouseButton(event), Some(0 | 1))
                && self.IsLiveLink()
            {
                self.HandleClick(event, invocation, actions);
                return;
            }
        }
        actions.BaseDefaultEventHandler(event);
    }
    pub fn HandleClick(
        self: &Rc<Self>,
        event: &EventRef,
        invocation: Option<&dyn ScriptInvocation>,
        actions: &DefaultActions<'_, '_>,
    ) {
        event.borrow_mut().BaseEventMut().SetDefaultHandled();
        if !self.environment.HasDOMWindow() {
            return;
        }
        if !self.environment.IsConnected() && self.environment.IsAreaElement() {
            return;
        }
        self.environment.OnClickEvent(event);
        let mut url = self
            .environment
            .HrefAttribute()
            .trim_matches(|c| matches!(c, '\t' | '\n' | '\u{000c}' | '\r' | ' '))
            .to_owned();
        if let Some((x, y, zoom)) = actions.ServerMapPoint(event) {
            // gfx::ToRoundedPoint and SetToMax(Point()) at source cc:165-168.
            let scale_factor = 1.0_f32 / zoom;
            url.push_str(&format!(
                "?{},{}",
                (x * scale_factor).round().max(0.0) as i32,
                (y * scale_factor).round().max(0.0) as i32
            ));
        }
        let completed_url = self.environment.CompleteURL(&url);
        self.environment.SendPings(
            invocation,
            &completed_url,
            self.environment.PingAttribute().as_deref(),
        );
        let request = self.environment.CreateResourceRequest(&completed_url);
        self.environment.HandleReferrerPolicyAttribute(&request);
        let policy = NavigationPolicyFromEvent(
            self.environment.EventNavigationModifiers(event),
            self.environment.CurrentInputNavigationModifiers(),
            self.environment.IsMac(),
            self.environment.NewTabModifierSetFromIsolatedWorld(),
        );
        let (is_trusted, time) = {
            let event = event.borrow();
            (
                event.BaseEvent().isTrusted(),
                event.BaseEvent().PlatformTimeStamp(),
            )
        };
        if let Some(download) = self.environment.DownloadAttribute() {
            if policy != NavigationPolicy::kNavigationPolicyDownload
                && self.environment.CanReadContent(&completed_url)
            {
                self.environment.HandleDownloadAttribute(
                    invocation,
                    &download,
                    &completed_url,
                    is_trusted,
                    request,
                );
                return;
            }
        }
        if policy == NavigationPolicy::kNavigationPolicyDownload {
            let weak = Rc::downgrade(self);
            let task = self
                .environment
                .PostDelayedNavigationTask(Box::new(move || {
                    if let Some(owner) = weak.upgrade() {
                        owner.NavigateToHyperlink(
                            None,
                            request,
                            policy,
                            is_trusted,
                            time,
                            completed_url,
                        );
                    }
                }));
            self.environment.SetDelayedNavigationTaskHandle(task);
        } else {
            self.NavigateToHyperlink(invocation, request, policy, is_trusted, time, completed_url);
        }
    }
    pub fn NavigateToHyperlink(
        self: &Rc<Self>,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
        policy: NavigationPolicy,
        is_trusted: bool,
        time: TimeTicks,
        completed_url: String,
    ) {
        let Some(request) = self
            .environment
            .CreateHyperlinkFrameLoadRequest(invocation, request)
        else {
            return;
        };
        request.SetNavigationPolicy(policy);
        request.SetClientNavigationReasonAnchorClick();
        request.SetSourceElement(&self.environment.Target());
        let target = request.CleanNavigationTarget(&self.environment.EffectiveTarget());
        request.HandleRelAttribute(&target, self.environment.LinkRelations());
        request.EnforceBlobUrlNoopenerIfNeeded(&completed_url);
        request.SetTriggeringEventInfo(is_trusted);
        request.SetInputStartTime(time);
        match self
            .environment
            .FindOrCreateFrameForNavigation(&request, &target)
        {
            AnchorNavigationLookup::Ready(frame) => {
                self.FinishHyperlinkNavigation(request, Some(frame), invocation)
            }
            AnchorNavigationLookup::Denied => {
                self.FinishHyperlinkNavigation(request, None, invocation)
            }
            AnchorNavigationLookup::Pending(pending) => {
                let owner = Rc::downgrade(self);
                pending.Resume(Box::new(move |frame| {
                    if let Some(owner) = owner.upgrade() {
                        owner.FinishHyperlinkNavigation(request, frame, None);
                    }
                }));
            }
        }
    }
    fn FinishHyperlinkNavigation(
        &self,
        request: Rc<FrameLoadRequest>,
        frame: Option<Rc<dyn AnchorNavigationTarget>>,
        invocation: Option<&dyn ScriptInvocation>,
    ) {
        if self.environment.HrefTranslateEnabled() {
            if let Some(value) = self.environment.HrefTranslateAttribute() {
                if frame.as_ref().is_some_and(|frame| frame.IsCurrentFrame()) || request.Noopener()
                {
                    request.SetHrefTranslate(&value);
                }
            }
        }
        if let Some(frame) = frame {
            frame.NavigateStandardWithInvocation(request, invocation);
        }
    }
}
