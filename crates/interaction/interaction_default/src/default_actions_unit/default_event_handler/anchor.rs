//! Production HTMLAnchorElementBase/HTMLAreaElement default-action projection.
//! Chromium: html_anchor_element.cc:137-206,366-430,441-531; node.cc:3407-3426.
//! Live DOM facts, canonical EventRef, resident Layout and the anchor's
//! LocalFrame (`AnchorFrame`, its LocalFrameClient behind it) reach the
//! translated source directly. This projection makes no navigation policy.
use super::*;
use crate::core::{
    html::{
        anchor_element_utils::{self, ParseRelAttribute, ReferrerPolicyForAttribute},
        html_anchor_element::*,
    },
    loader::{
        frame_load_request::{FrameLoadRequest, FrameLoadRequestEnvironment, NavigationInitiator},
        navigation_policy::NavigationEventModifiers,
        resource_request::{RequestContext, RequestorOriginFor, ResourceRequest},
    },
};
use interaction_event_dispatch::{
    bindings::script_invocation::ScriptInvocation,
    core::{
        dom::events::event::{EventRef, EventTargetRef},
        events::keyboard_event::KeyboardEvent,
    },
};
use std::{cell::RefCell, rc::Rc};

pub(super) fn IsLink(context: &InputTypeContext<'_>, node: u64) -> bool {
    ReadNode(&context.document, node, |_, node, _| {
        (node.IsHTMLElement("a") || node.IsHTMLElement("area"))
            && node.FindAttribute("href").is_some()
    })
    .unwrap_or(false)
}

pub(super) fn HandleDefaultEvent(
    context: &InputTypeContext<'_>,
    node: u64,
    event: &DefaultEvent<'_>,
) -> bool {
    let owner = ReadNode(&context.document, node, |document, element, index| {
        (element.IsHTMLElement("a") || element.IsHTMLElement("area"))
            .then(|| document.NodeHandle(index))
    })
    .flatten();
    let Some(owner) = owner else {
        return false;
    };
    // HTMLElement/Node retain the fallback for non-links and ordinary keys.
    if !IsLink(context, node) {
        return false;
    }
    let Some(host) = context.anchor_navigation.clone() else {
        panic!("anchor default action requires its LocalFrame and LocalFrameClient");
    };
    let anchor = context.default_action_state.Anchor(owner, || {
        HTMLAnchorElementBase::new(Rc::new(AnchorEnvironment {
            meta_accelerator: context.default_action_state.input_preferences.get().keyboard.meta_accelerator,
            document: context.document.clone(),
            node,
            targets: context.event_targets.clone(),
            state: context.interaction_state.clone(),
            host,
        }))
    });
    let native = event.Native().clone();
    anchor.DefaultEventHandler(
        &native,
        context.script_invocation,
        &DefaultActions {
            context,
            node,
            event: *event,
        },
    );
    true
}

pub(crate) struct DefaultActions<'a, 'scope> {
    context: &'a InputTypeContext<'scope>,
    node: u64,
    event: DefaultEvent<'a>,
}
impl DefaultActions<'_, '_> {
    pub(crate) fn DispatchSimulatedClick(&self, _: &EventRef) {
        self.context.host.DispatchSimulatedClick(self.node, self.event.Native());
    }
    pub(crate) fn BaseDefaultEventHandler(&self, event: &EventRef) {
        // Node::DefaultEventHandler only runs the click default for RawTarget.
        if self.event.IsType("click") && self.event.TargetNodeId() == self.node {
            if node::HandleClickDefaultAction(|| {
                self.context.host.DispatchDOMActivate(self.node, self.event.Native())
            }) {
                event.borrow_mut().BaseEventMut().SetDefaultHandled();
            }
        }
    }
    pub(crate) fn ServerMapPoint(&self, event: &EventRef) -> Option<(f32, f32, f32)> {
        let (target, point) = {
            let event = event.borrow();
            let mouse = event.AsMouseEvent()?;
            (
                interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(&event.BaseEvent().RawTarget()?)?,
                *mouse.AbsoluteLocation(),
            )
        };
        if !ReadNode(&self.context.document, target, |_, node, _| {
            node.IsHTMLElement("img") && node.FindAttribute("ismap").is_some()
        })
        .unwrap_or(false)
        {
            return None;
        }
        // HTMLAnchorElement::HandleClick (html_anchor_element.cc) reads the
        // image's LayoutObject after Document::UpdateStyleAndLayoutForNode,
        // in the frame's own Document.
        let frame = self.context.frame_host.as_ref()?;
        let _ = frame.UpdateLifecycle(
            interaction_hit_testing::frame::LifecycleTarget::StyleAndLayoutForNode(target),
        );
        frame
            .Read(|view| view.LayoutOutput()?.Node(target)?.ServerMapContentPoint(&point))
            .ok()
            .flatten()
    }
}

pub(crate) struct AnchorEnvironment {
    meta_accelerator: bool,
    document: super::super::InteractionDocument,
    node: u64,
    targets: Rc<interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets>,
    state: Rc<RefCell<dom::UserInteractionState>>,
    host: Rc<dyn AnchorFrame>,
}
impl AnchorEnvironment {
    fn Attribute(&self, name: &str) -> Option<String> {
        ReadNode(&self.document, self.node, |_, node, _| {
            node.FindAttribute(name)
                .map(|attribute| attribute.value.clone())
        })
        .flatten()
    }
}
impl AnchorEnvironment {
    pub(crate) fn Target(&self) -> EventTargetRef {
        self.targets
            .ResolveTarget(self.node)
            .expect("resident anchor target")
    }
    pub(crate) fn IsLink(&self) -> bool {
        self.Attribute("href").is_some()
    }
    pub(crate) fn IsFocused(&self) -> bool {
        self.state
            .borrow()
            .focused_element
            .is_some_and(|focused| focused.Id() == self.node)
    }
    pub(crate) fn IsEditable(&self) -> bool {
        ReadNode(&self.document, self.node, |document, _, index| {
            document.IsEditableForEditing(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn IsConnected(&self) -> bool {
        ReadNode(&self.document, self.node, |document, _, index| {
            document.IsConnectedToDocument(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn IsAreaElement(&self) -> bool {
        ReadNode(&self.document, self.node, |_, node, _| {
            node.IsHTMLElement("area")
        })
        .unwrap_or(false)
    }
    pub(crate) fn SetBaseActive(&self, active: bool) {
        let mut document = self.document.borrow_mut();
        let document = document.GetDocumentMut();
        if let Some(index) = document.FindNodeById(self.node) {
            document.SetElementActive(index, active);
        }
    }
    pub(crate) fn KeyboardEvent(&self, event: &EventRef) -> Option<Rc<RefCell<KeyboardEvent>>> {
        event.Typed()
    }
    pub(crate) fn MouseButton(&self, event: &EventRef) -> Option<i16> {
        event.borrow().AsMouseEvent().map(|mouse| mouse.button())
    }
    pub(crate) fn HasDOMWindow(&self) -> bool {
        self.targets.WindowDocument().IsAttached()
    }
    pub(crate) fn OnClickEvent(&self, _: &EventRef) { /* AnchorElementInteractionTracker metrics only. */
    }
    pub(crate) fn HrefAttribute(&self) -> String {
        self.Attribute("href").unwrap_or_default()
    }
    pub(crate) fn CompleteURL(&self, url: &str) -> String {
        self.document
            .borrow()
            .GetDocument()
            .BaseURL()
            .CompleteURL(url)
            .map(|url| url.into())
            .unwrap_or_default()
    }
    pub(crate) fn PingAttribute(&self) -> Option<String> {
        self.Attribute("ping")
    }
    pub(crate) fn SendPings(&self, invocation: Option<&dyn ScriptInvocation>, url: &str, ping: Option<&str>) {
        anchor_element_utils::SendPings(self.host.as_ref(), &self.document, invocation, url, ping);
    }
    pub(crate) fn CreateResourceRequest(&self, url: &str) -> Rc<ResourceRequest> {
        ResourceRequest::new(url)
    }
    pub(crate) fn HandleReferrerPolicyAttribute(&self, request: &Rc<ResourceRequest>) {
        let relations = self.LinkRelations();
        if let Some(policy) = self
            .Attribute("referrerpolicy")
            .and_then(|value| ReferrerPolicyForAttribute(&value, relations))
        {
            request
                .Mutate(|request| request.referrer_policy = policy);
        }
    }
    pub(crate) fn EventNavigationModifiers(&self, event: &EventRef) -> Option<NavigationEventModifiers> {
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
    pub(crate) fn CurrentInputNavigationModifiers(&self) -> Option<NavigationEventModifiers> {
        self.host.CurrentInputNavigationModifiers()
    }
    pub(crate) fn UsesMetaAccelerator(&self) -> bool {
        self.meta_accelerator
    }
    pub(crate) fn NewTabModifierSetFromIsolatedWorld(&self) -> bool {
        interaction_event_dispatch::core::events::ui_event_with_key_state::UIEventWithKeyState::NewTabModifierSetFromIsolatedWorld(self.meta_accelerator)
    }
    pub(crate) fn DownloadAttribute(&self) -> Option<String> {
        self.Attribute("download")
    }
    pub(crate) fn CanReadContent(&self, url: &str) -> bool {
        anchor_element_utils::CanReadContent(&self.document, url)
    }
    pub(crate) fn HandleDownloadAttribute(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        download: &str,
        url: &str,
        trusted: bool,
        request: Rc<ResourceRequest>,
    ) {
        anchor_element_utils::HandleDownloadAttributeWithInvocation(
            invocation,
            self.host.as_ref(),
            &self.document,
            self.Target(),
            download,
            url,
            trusted,
            request,
        );
    }
    pub(crate) fn PostDelayedNavigationTask(&self, task: Box<dyn FnOnce()>) {
        self.host.PostDelayedNavigationTask(task)
    }
    /// The hyperlink FrameLoadRequest of HTMLAnchorElement::NavigateToHyperlink
    /// (html_anchor_element.cc:500-531): `FrameLoadRequest(GetDocument().
    /// domWindow(), request)` with the hyperlink request context, initiated
    /// by the anchor's own (active) Document and the frame's DocumentLoader
    /// state. None once the Document is no longer active.
    pub(crate) fn CreateHyperlinkFrameLoadRequest(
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
            (RequestorOriginFor(document.SecurityContext().Origin()), document.Token())
        };
        request.Mutate(|r| r.context = RequestContext::Hyperlink);
        let environment: Rc<dyn FrameLoadRequestEnvironment> = self.host.clone();
        Some(FrameLoadRequest::new(
            &request,
            &self.document,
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
    pub(crate) fn EffectiveTarget(&self) -> String {
        self.Attribute("target").unwrap_or_else(|| {
            self.document
                .borrow()
                .GetDocument()
                .HTMLDocumentBaseTarget()
        })
    }
    pub(crate) fn LinkRelations(&self) -> u32 {
        ParseRelAttribute(&self.Attribute("rel").unwrap_or_default())
    }
    pub(crate) fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup {
        self.host.Client().FindOrCreateFrameForNavigation(request, target)
    }
    /// RuntimeEnabledFeatures::HrefTranslateEnabled (origin trial, off by
    /// default; html_anchor_element.cc:516).
    pub(crate) fn HrefTranslateEnabled(&self) -> bool {
        false
    }
    pub(crate) fn HrefTranslateAttribute(&self) -> Option<String> {
        self.Attribute("hreftranslate")
    }
}
