// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/html_anchor_element.cc:137-206,366-430,441-531
// Source: core/html/anchor_element_utils.cc:279-287
// ResourceRequest/FrameLoadRequest remain with the loader owner. The anchor's
// LocalFrame answers its own state (clock, CurrentInputEvent, activation,
// task runner) through `AnchorFrame`; every navigation, download, ping and
// Navigation API call goes to the frame's LocalFrameClient.

use ::dom::IDocumentToken as _;
use super::{
    navigation::{AnchorFrame, AnchorNavigationLookup, AnchorNavigationTarget},
    utils::{self, ParseRelAttribute, ReferrerPolicyForAttribute},
    AnchorInput,
};
use interaction_event_dispatch::{
    bindings::script_invocation::ScriptInvocation,
    core::{
        dom::events::{
            event::{EventRef, EventTargetRef},
            node_event_targets::DomEventTargets,
        },
        events::{keyboard_event::KeyboardEvent, ui_event_with_key_state::UIEventWithKeyState},
    },
};
use interaction_input::base::time::time::TimeTicks;
use navigation_request::{
    frame::{FrameLoadRequest, FrameLoadRequestEnvironment, NavigationInitiator},
    policy::{NavigationEventModifiers, NavigationPolicy, NavigationPolicyFromEvent},
    resource::{RequestContext, RequestorOriginFor, ResourceRequest},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

pub(super) struct HTMLAnchorElementBase<'a> {
    node: u64,
    document: &'a Rc<RefCell<dom::DOM>>,
    targets: &'a Rc<DomEventTargets>,
    host: &'a Rc<dyn AnchorFrame>,
}

/// Neither an input event nor its script invocation survives a task boundary.
/// Recheck native identity before following a deferred link or resuming a
/// pending target lookup. A new Document can reuse the numeric node ID.
struct DeferredAnchor {
    node: u64,
    identity: u128,
    document: Weak<RefCell<dom::DOM>>,
    targets: Weak<DomEventTargets>,
    host: Weak<dyn AnchorFrame>,
}
impl DeferredAnchor {
    fn Resume(self, run: impl FnOnce(&HTMLAnchorElementBase<'_>)) {
        let (Some(document), Some(targets), Some(host)) = (
            self.document.upgrade(),
            self.targets.upgrade(),
            self.host.upgrade(),
        ) else {
            return;
        };
        let anchor = HTMLAnchorElementBase {
            node: self.node,
            document: &document,
            targets: &targets,
            host: &host,
        };
        if anchor.Read(|d, _, i| d.IsActive() && d.NodeHandle(i).Identity() == self.identity)
            == Some(true)
        {
            run(&anchor);
        }
    }
}
impl<'a> HTMLAnchorElementBase<'a> {
    pub(super) fn new(input: &AnchorInput<'a>) -> Self {
        Self {
            node: input.node,
            document: input.document,
            targets: input.targets,
            host: input.frame,
        }
    }
    fn Read<R>(
        &self,
        read: impl FnOnce(&dom::Document, &dom::persistent_document::DOMNode, usize) -> R,
    ) -> Option<R> {
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        let i = d.FindNodeById(self.node)?;
        Some(read(d, d.Node(i), i))
    }
    fn Defer(&self) -> Option<DeferredAnchor> {
        Some(DeferredAnchor {
            node: self.node,
            identity: self.Read(|d, _, i| d.NodeHandle(i).Identity())?,
            document: Rc::downgrade(self.document),
            targets: Rc::downgrade(self.targets),
            host: Rc::downgrade(self.host),
        })
    }
    pub(super) fn DefaultEventHandler(&self, input: &AnchorInput<'_>) {
        let event = input.event;
        let keyboard = self.KeyboardEvent(event);
        let enter = keyboard
            .as_ref()
            .is_some_and(|event| KeyboardEvent::IsEnterKeyKeydownEvent(Some(&event.borrow())));
        if input.focused && enter && !self.IsEditable() {
            event.borrow_mut().BaseEventMut().SetDefaultHandled();
            input.actions.DispatchSimulatedClick();
            return;
        }
        let is_click = {
            let event = event.borrow();
            matches!(event.BaseEvent().r#type(), "click" | "auxclick") && event.IsMouseEvent()
        };
        if is_click && matches!(self.MouseButton(event), Some(0 | 1)) && !self.IsEditable() {
            self.HandleClick(input);
            return;
        }

        input.actions.BaseDefaultEventHandler();
    }
    fn HandleClick(&self, input: &AnchorInput<'_>) {
        let event = input.event;
        let invocation = input.invocation;
        event.borrow_mut().BaseEventMut().SetDefaultHandled();
        if !self.HasDOMWindow() {
            return;
        }
        if !self.IsConnected() && self.IsAreaElement() {
            return;
        }
        self.OnClickEvent(event);
        let mut url = self
            .HrefAttribute()
            .trim_matches(|c| matches!(c, '\t' | '\n' | '\u{000c}' | '\r' | ' '))
            .to_owned();
        if let Some((x, y, zoom)) = input.actions.ServerMapPoint() {
            // gfx::ToRoundedPoint and SetToMax(Point()) at source cc:165-168.
            let scale_factor = 1.0_f32 / zoom;
            url.push_str(&format!(
                "?{},{}",
                (x * scale_factor).round().max(0.0) as i32,
                (y * scale_factor).round().max(0.0) as i32
            ));
        }
        let completed_url = self.CompleteURL(&url);
        self.SendPings(invocation, &completed_url, self.PingAttribute().as_deref());
        let request = self.CreateResourceRequest(&completed_url);
        self.HandleReferrerPolicyAttribute(&request);
        let policy = NavigationPolicyFromEvent(
            self.EventNavigationModifiers(event),
            self.CurrentInputNavigationModifiers(),
            input.meta_accelerator,
            UIEventWithKeyState::NewTabModifierSetFromIsolatedWorld(input.meta_accelerator),
        );
        let (is_trusted, time) = {
            let event = event.borrow();
            (
                event.BaseEvent().isTrusted(),
                event.BaseEvent().PlatformTimeStamp(),
            )
        };
        if let Some(download) = self.DownloadAttribute() {
            if policy != NavigationPolicy::kNavigationPolicyDownload
                && self.CanReadContent(&completed_url)
            {
                self.HandleDownloadAttribute(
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
            let Some(anchor) = self.Defer() else {
                return;
            };
            self.host.PostDelayedNavigationTask(Box::new(move || {
                anchor.Resume(|owner| {
                    owner.NavigateToHyperlink(
                        None,
                        request,
                        policy,
                        is_trusted,
                        time,
                        completed_url,
                    )
                });
            }));
        } else {
            self.NavigateToHyperlink(invocation, request, policy, is_trusted, time, completed_url);
        }
    }
    fn NavigateToHyperlink(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
        policy: NavigationPolicy,
        is_trusted: bool,
        time: TimeTicks,
        completed_url: String,
    ) {
        let Some(request) = self.CreateHyperlinkFrameLoadRequest(invocation, request) else {
            return;
        };
        request.SetNavigationPolicy(policy);
        request.SetClientNavigationReasonAnchorClick();
        request.SetSourceElement(&self.Target());
        let target = request.CleanNavigationTarget(&self.EffectiveTarget());
        request.HandleRelAttribute(&target, self.LinkRelations());
        request.EnforceBlobUrlNoopenerIfNeeded(&completed_url);
        request.SetTriggeringEventInfo(is_trusted);
        request.SetInputStartTime(time);
        match self.FindOrCreateFrameForNavigation(&request, &target) {
            AnchorNavigationLookup::Ready(frame) => {
                self.FinishHyperlinkNavigation(request, Some(frame), invocation)
            }
            AnchorNavigationLookup::Denied => {
                self.FinishHyperlinkNavigation(request, None, invocation)
            }
            AnchorNavigationLookup::Pending(pending) => {
                let Some(anchor) = self.Defer() else {
                    return;
                };
                pending.Resume(Box::new(move |frame| {
                    anchor.Resume(|owner| owner.FinishHyperlinkNavigation(request, frame, None));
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
        if self.HrefTranslateEnabled() {
            if let Some(value) = self.HrefTranslateAttribute() {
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
    fn Attribute(&self, name: &str) -> Option<String> {
        self.Read(|_, node, _| {
            node.FindAttribute(name)
                .map(|attribute| attribute.value.clone())
        })
        .flatten()
    }
    fn Target(&self) -> EventTargetRef {
        self.targets
            .ResolveTarget(self.node)
            .expect("resident anchor target")
    }
    fn IsEditable(&self) -> bool {
        self.Read(|document, _, index| document.IsEditableForEditing(index))
            .unwrap_or(false)
    }
    fn IsConnected(&self) -> bool {
        self.Read(|document, _, index| document.IsConnectedToDocument(index))
            .unwrap_or(false)
    }
    fn IsAreaElement(&self) -> bool {
        self.Read(|_, node, _| node.IsHTMLElement("area"))
            .unwrap_or(false)
    }
    fn KeyboardEvent(&self, event: &EventRef) -> Option<Rc<RefCell<KeyboardEvent>>> {
        event.Typed()
    }
    fn MouseButton(&self, event: &EventRef) -> Option<i16> {
        event.borrow().AsMouseEvent().map(|mouse| mouse.button())
    }
    fn HasDOMWindow(&self) -> bool {
        self.targets.WindowDocument().IsAttached()
    }
    fn OnClickEvent(&self, _: &EventRef) { /* AnchorElementInteractionTracker metrics only. */
    }
    fn HrefAttribute(&self) -> String {
        self.Attribute("href").unwrap_or_default()
    }
    fn CompleteURL(&self, url: &str) -> String {
        self.document
            .borrow()
            .GetDocument()
            .BaseURL()
            .CompleteURL(url)
            .map(|url| url.into())
            .unwrap_or_default()
    }
    fn PingAttribute(&self) -> Option<String> {
        self.Attribute("ping")
    }
    fn SendPings(&self, invocation: Option<&dyn ScriptInvocation>, url: &str, ping: Option<&str>) {
        utils::SendPings(self.host.as_ref(), self.document, invocation, url, ping);
    }
    fn CreateResourceRequest(&self, url: &str) -> Rc<ResourceRequest> {
        ResourceRequest::new(url)
    }
    fn HandleReferrerPolicyAttribute(&self, request: &Rc<ResourceRequest>) {
        let relations = self.LinkRelations();
        if let Some(policy) = self
            .Attribute("referrerpolicy")
            .and_then(|value| ReferrerPolicyForAttribute(&value, relations))
        {
            request.Mutate(|request| request.referrer_policy = policy);
        }
    }
    fn EventNavigationModifiers(&self, event: &EventRef) -> Option<NavigationEventModifiers> {
        let event = event.borrow();
        let keys = event.AsUIEventWithKeyState()?;
        let button = event.AsMouseEvent().map_or(0, |mouse| mouse.button());
        Some(NavigationEventModifiers {
            button,
            ctrl: keys.ctrlKey(),
            shift: keys.shiftKey(),
            alt: keys.altKey(),
            meta: keys.metaKey(),
        })
    }
    fn CurrentInputNavigationModifiers(&self) -> Option<NavigationEventModifiers> {
        self.host.CurrentInputNavigationModifiers()
    }
    fn DownloadAttribute(&self) -> Option<String> {
        self.Attribute("download")
    }
    fn CanReadContent(&self, url: &str) -> bool {
        utils::CanReadContent(self.document, url)
    }
    fn HandleDownloadAttribute(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        download: &str,
        url: &str,
        trusted: bool,
        request: Rc<ResourceRequest>,
    ) {
        utils::HandleDownloadAttributeWithInvocation(
            invocation,
            self.host.as_ref(),
            self.document,
            self.Target(),
            download,
            url,
            trusted,
            request,
        );
    }
    /// The hyperlink FrameLoadRequest of HTMLAnchorElement::NavigateToHyperlink
    /// (html_anchor_element.cc:500-531): `FrameLoadRequest(GetDocument().
    /// domWindow(), request)` with the hyperlink request context, initiated
    /// by the anchor's own (active) Document and the frame's DocumentLoader
    /// state. None once the Document is no longer active.
    fn CreateHyperlinkFrameLoadRequest(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) -> Option<Rc<FrameLoadRequest>> {
        let (origin, document_token) = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if !document.IsActive() {
                return None;
            }
            (
                RequestorOriginFor(document.SecurityContext().Origin()),
                document.Token(),
            )
        };
        request.Mutate(|r| r.context = RequestContext::Hyperlink);
        let environment: Rc<dyn FrameLoadRequestEnvironment> = self.host.clone();
        Some(FrameLoadRequest::new(
            &request,
            self.document,
            environment,
            NavigationInitiator {
                origin,
                state_token: self.host.Client().InitiatorStateToken(),
                document_token: Some(document_token),
                world_id: invocation.map_or(0, |i| i.WorldId()),
                source_location: invocation.and_then(|i| i.CaptureStackSourceLocation()),
                script_tool_invocation_id: invocation.and_then(|i| i.ScriptToolInvocationId()),
            },
        ))
    }
    fn EffectiveTarget(&self) -> String {
        self.Attribute("target").unwrap_or_else(|| {
            self.document
                .borrow()
                .GetDocument()
                .HTMLDocumentBaseTarget()
        })
    }
    fn LinkRelations(&self) -> u32 {
        ParseRelAttribute(&self.Attribute("rel").unwrap_or_default())
    }
    fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup {
        self.host
            .Client()
            .FindOrCreateFrameForNavigation(request, target)
    }
    /// RuntimeEnabledFeatures::HrefTranslateEnabled (origin trial, off by
    /// default; html_anchor_element.cc:516).
    fn HrefTranslateEnabled(&self) -> bool {
        false
    }
    fn HrefTranslateAttribute(&self) -> Option<String> {
        self.Attribute("hreftranslate")
    }
}
