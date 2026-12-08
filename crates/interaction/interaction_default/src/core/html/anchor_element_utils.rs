// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/anchor_element_utils.h:30-39; .cc:197-230.
// Shared pure parser; canonical DOM anchor classes retain the result.
pub use dom_values::anchor_element_utils::ParseRelAttribute;

// Source .cc:43-97,120-194,233-277; PingLoader.cc:132-169.
// The helpers read the anchor's own Document (GetDocument() in the source:
// URL completion, SecurityContext, ad and sandbox state) directly; only the
// frame-tree, loader, network and NavigationApi leaves cross the
// AnchorNavigationHost.
use crate::bindings::core::v8::script_promise::ScriptInvocation;
use crate::core::html::html_anchor_element::AnchorNavigationHost;
use crate::core::loader::resource_request::*;
use dom::DOM;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use std::{cell::RefCell, collections::HashSet, rc::Rc};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigateDispatchResult {
    Continue,
    Abort,
    Intercept,
}
/// Precise required NavigationApi entrypoints, never an automatic Continue.
/// Owner translation: core/navigation_api/navigation_api.cc:715-1003,1043-1110
/// DispatchNavigateEvent and InformAboutCanceledNavigation. Script event/promise
/// and HistoryItem owners must be admitted together with this capability.
pub trait AnchorNavigationApi {
    fn DispatchNavigateEvent(
        &self,
        invocation: &dyn ScriptInvocation,
        params: DownloadNavigateEventParams,
    ) -> NavigateDispatchResult;
    fn InformAboutCanceledNavigationDropped(&self, invocation: &dyn ScriptInvocation);
}
pub struct DownloadNavigateEventParams {
    pub url: String,
    pub source_element: EventTargetRef,
    pub download_filename: String,
    /// The source event type is CrossDocument, load type Standard; activation is
    /// present only for a trusted triggering event.
    pub activation: bool,
}

// UseCounter::Count / Deprecation::CountDeprecation. Rechrom records no use
// counters yet; the calls keep the source order.
fn CountUse(_feature: &'static str) {}
fn CountDeprecation(_feature: &'static str) {}
/// LocalFrame::IsAdFrame through the Document's ad state.
fn IsAdFrame(document: &RefCell<DOM>) -> bool {
    document.borrow().GetDocument().IsAdFrame()
}
/// AdTracker::IsAdScriptInStack. Rechrom has no AdTracker: no script is
/// tagged as an ad script.
fn IsAdScriptInStack() -> bool {
    false
}
/// ExecutionContext::IsSandboxed(network::mojom::WebSandboxFlags::kDownloads).
fn SandboxedDownloads(document: &RefCell<DOM>) -> bool {
    document
        .borrow()
        .GetDocument()
        .SecurityContext()
        .IsSandboxed(weborigin::security::SandboxFlags::DOWNLOADS)
}
/// Document::CompleteURL against the Document's base URL.
fn CompleteURL(document: &RefCell<DOM>, url: &str) -> String {
    document
        .borrow()
        .GetDocument()
        .BaseURL()
        .CompleteURL(url)
        .map(|url| url.into())
        .unwrap_or_default()
}
/// Document::Url().
fn DocumentURL(document: &RefCell<DOM>) -> String {
    document.borrow().GetDocument().DocumentURL().to_owned()
}
/// Document::OutgoingReferrer: the document URL (srcdoc and about:blank
/// inheritance is carried by the URL the DocumentLoader committed).
fn OutgoingReferrer(document: &RefCell<DOM>) -> String {
    DocumentURL(document)
}
/// SecurityOrigin::CanReadContent of the Document's origin, with its
/// PublicURLManager's blob origins (html_anchor_element.cc:174).
pub fn CanReadContent(document: &RefCell<DOM>, url: &str) -> bool {
    document
        .borrow()
        .GetDocument()
        .SecurityContext()
        .CanReadContent(url)
}
/// KURL::ProtocolIsInHTTPFamily.
fn IsHTTPFamily(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}
/// KURL::ProtocolIs("http").
fn IsHTTP(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| u.scheme() == "http")
}
/// ping_loader.cc:150-153: SecurityOrigin::Create(ping_url) is same-origin
/// with the Document's origin.
fn CanAccessPingOrigin(document: &RefCell<DOM>, url: &str) -> bool {
    let document = document.borrow();
    let origin = document.GetDocument().SecurityContext().Origin();
    let destination = dom::persistent_document::SecurityOrigin::CreateForNavigation(
        url,
        None,
        Rc::new(origin.SchemeRegistryForRequests()),
    );
    origin.IsSameOriginWith(&destination)
}
/// Settings::GetHyperlinkAuditingEnabled (settings.json5 default true).
fn HyperlinkAuditingEnabled() -> bool {
    true
}
/// Document::Loader()->Archive(): Rechrom loads no MHTML archives.
fn HasArchive() -> bool {
    false
}

pub fn ShouldInterveneDownloadByFramePolicy(
    e: &dyn AnchorNavigationHost,
    document: &RefCell<DOM>,
) -> bool {
    CountUse("DownloadPrePolicyCheck");
    let has_gesture = e.HasTransientUserActivation();
    if !has_gesture {
        CountUse("DownloadWithoutUserGesture");
    }
    let mut intervene = false;
    if IsAdFrame(document) {
        CountUse("DownloadInAdFrame");
        if !has_gesture {
            CountUse("DownloadInAdFrameWithoutUserGesture");
            intervene = true;
        }
    } else if IsAdScriptInStack() {
        CountUse("DownloadFromAdScript");
    }
    if SandboxedDownloads(document) {
        CountUse("DownloadInSandbox");
        intervene = true;
    }
    if !intervene {
        CountUse("DownloadPostPolicyCheck");
    }
    intervene
}
pub fn HandleDownloadAttribute(
    invocation: &dyn ScriptInvocation,
    e: &dyn AnchorNavigationHost,
    document: &RefCell<DOM>,
    source: EventTargetRef,
    download: &str,
    url: &str,
    trusted: bool,
    request: Rc<ResourceRequest>,
) {
    HandleDownloadAttributeWithInvocation(
        Some(invocation),
        e,
        document,
        source,
        download,
        url,
        trusted,
        request,
    );
}
pub fn HandleDownloadAttributeWithInvocation(
    invocation: Option<&dyn ScriptInvocation>,
    e: &dyn AnchorNavigationHost,
    document: &RefCell<DOM>,
    source: EventTargetRef,
    download: &str,
    url: &str,
    trusted: bool,
    request: Rc<ResourceRequest>,
) {
    if ShouldInterveneDownloadByFramePolicy(e, document) {
        return;
    }
    let length = download.encode_utf16().count();
    if length > 1_000_000 {
        // The console warning of DownloadAttributeTooLong; no console owner yet.
        return;
    }
    if let Some(invocation) = invocation {
        if e.NavigationApi().DispatchNavigateEvent(
            invocation,
            DownloadNavigateEventParams {
                url: url.into(),
                source_element: source,
                download_filename: download.into(),
                activation: trusted,
            },
        ) != NavigateDispatchResult::Continue
        {
            return;
        }
        e.NavigationApi()
            .InformAboutCanceledNavigationDropped(invocation);
    }
    let mut policy = request.Read(|r| r.referrer_policy);
    if policy == ReferrerPolicy::Default {
        policy = e.DocumentReferrerPolicy();
    }
    let referrer = GenerateReferrer(policy, url, &OutgoingReferrer(document));
    // ResourceRequest::SetRequestorOrigin(GetDocument().GetSecurityOrigin()).
    let requestor_origin =
        RequestorOriginFor(document.borrow().GetDocument().SecurityContext().Origin());
    request.Mutate(|r| {
        r.suggested_filename = Some(download.into());
        r.context = RequestContext::Download;
        r.requestor_origin = Some(requestor_origin);
        r.has_user_gesture = e.HasTransientUserActivation();
        r.referrer = referrer;
        r.referrer_policy = policy;
    });
    e.DownloadURL(request);
}
pub fn ReferrerPolicyFromStringLegacy(value: &str) -> Option<ReferrerPolicy> {
    // SecurityPolicy.cc:245-301: no whitespace trimming, legacy aliases admitted.
    Some(match value.to_ascii_lowercase().as_str() {
        "no-referrer" | "never" | "none" => ReferrerPolicy::Never,
        "unsafe-url" | "always" => ReferrerPolicy::Always,
        "origin" => ReferrerPolicy::Origin,
        "origin-when-cross-origin" | "origin-when-crossorigin" => {
            ReferrerPolicy::OriginWhenCrossOrigin
        }
        "same-origin" => ReferrerPolicy::SameOrigin,
        "strict-origin" => ReferrerPolicy::StrictOrigin,
        "strict-origin-when-cross-origin" => ReferrerPolicy::StrictOriginWhenCrossOrigin,
        "no-referrer-when-downgrade" => ReferrerPolicy::NoReferrerWhenDowngrade,
        "default" => ReferrerPolicy::StrictOriginWhenCrossOrigin,
        _ => return None,
    })
}
pub fn HandleReferrerPolicyAttribute(request: &ResourceRequest, value: &str, relations: u32) {
    if let Some(policy) = ReferrerPolicyForAttribute(value, relations) {
        CountUse("HTMLAnchorElementReferrerPolicyAttribute");
        request.Mutate(|r| r.referrer_policy = policy);
    }
}
/// Source .cc:233-244. The policy decision is shared by the native DOM adapter
/// and the instrumented host projection, without a second attribute parser.
pub fn ReferrerPolicyForAttribute(value: &str, relations: u32) -> Option<ReferrerPolicy> {
    if value.is_empty() || relations & 0x1000 != 0 {
        return None;
    }
    ReferrerPolicyFromStringLegacy(value)
}
pub fn SendPings(
    e: &dyn AnchorNavigationHost,
    document: &RefCell<DOM>,
    invocation: Option<&dyn ScriptInvocation>,
    destination: &str,
    ping: Option<&str>,
) {
    let Some(ping) = ping else {
        return;
    };
    if !HyperlinkAuditingEnabled() || HasArchive() {
        return;
    }
    if ping.contains(['\n', '\r', '\t']) && ping.contains('<') {
        CountDeprecation("CanRequestURLHTTPContainingNewline");
        return;
    }
    CountUse("HTMLAnchorElementPingAttribute");
    let mut seen = HashSet::new();
    for value in ping
        .split(|c| matches!(c, '\t' | '\n' | '\u{000c}' | '\r' | ' '))
        .filter(|v| !v.is_empty())
    {
        if !seen.insert(value) {
            continue;
        }
        SendLinkAuditPing(
            e,
            document,
            invocation,
            &CompleteURL(document, value),
            destination,
        );
    }
}
pub fn SendLinkAuditPing(
    e: &dyn AnchorNavigationHost,
    document: &RefCell<DOM>,
    invocation: Option<&dyn ScriptInvocation>,
    ping: &str,
    destination: &str,
) {
    if !IsHTTPFamily(ping) {
        return;
    }
    let request = ResourceRequest::new(ping);
    let document_url = DocumentURL(document);
    let ping_from = IsHTTP(&document_url) || CanAccessPingOrigin(document, ping);
    request.Mutate(|r| {
        r.method = "POST".into();
        r.body = Some(
            interaction_event_dispatch::core::fileapi::encoded_form_data::EncodedFormData::FromBytes(
                std::sync::Arc::<[u8]>::from(&b"PING"[..]),
            ),
        );
        r.headers = vec![
            ("Content-Type".into(), "text/ping".into()),
            ("Cache-Control".into(), "max-age=0".into()),
            ("Ping-To".into(), destination.into()),
        ];
        if ping_from {
            r.headers.push(("Ping-From".into(), document_url));
        }
        r.keepalive = true;
        r.referrer.clear();
        r.referrer_policy = ReferrerPolicy::Never;
        r.context = RequestContext::Ping;
    });
    e.FetchLinkAuditPing(invocation, request);
}
