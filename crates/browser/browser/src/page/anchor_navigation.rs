//! LocalFrameClient's navigation half as a frame's Interaction reaches it
//! (core/frame/local_frame_client.h, implemented by LocalFrameClientImpl):
//! LocalFrame::Navigate, FrameTree::FindOrCreateFrameForNavigation with the
//! frame-tree facts Frame::CanNavigate reads, DownloadURL, the link-audit
//! ping (PingLoader), the Navigation API's download navigate event, the
//! FrameLoader's form-submission preconditions, the DocumentLoader's
//! initiator and referrer facts, the initial-scroll notice and DNS prefetch.
//! One `FrameNavigationClient` serves one frame's Document; the frame's
//! Interaction is attached with it (`FrameAttachment::client`).
//!
//! Source hyperlink/download/ping policy, the anchor Document's facts (URL
//! completion, origin, base URL, outgoing referrer, blob-URL state, security
//! context, ad and sandbox state), SecurityPolicy::GenerateReferrer, runtime
//! features and use counters stay in interaction (anchor_element_utils,
//! frame_load_request). The browser routes the same FrameLoadRequest and
//! resumes target creation only after the embedding has admitted the actual
//! auxiliary context (ChromeClient::CreateWindow's asynchronous admission).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/exported/local_frame_client_impl.cc, core/frame/local_frame.cc
//! (Navigate), core/page/frame_tree.cc (FindOrCreateFrameForNavigation),
//! core/loader/ping_loader.cc, core/loader/frame_loader.cc
//! (ScheduleFormSubmission preconditions).
use super::local_frame::{FrameTree, LocalFrame};
use super::*;
use navigation_history::FrameLoadType;
use interaction::embedder::navigation::{
    DownloadNavigateEventParams, FrameLoadRequest, NavigateDispatchResult, NavigationPolicy,
    ReferrerPolicy, ResourceRequest, ScriptInvocation, html_anchor_element::*,
};
use interaction::embedder::navigation::navigation_api::NavigationApiEnvironment;
use interaction::events::TimeTicks;
use script_runner::navigation_window::{LoaderReferrerPolicy, NavigationWindowEnvironment};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_AUXILIARY_TARGET: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The auxiliary navigation targets awaiting the embedding's admission
    /// (ChromeClient::CreateWindow), by request id. Ids are unique across
    /// Pages; an entry holds its source frame's client weakly.
    static PENDING_AUXILIARY_TARGETS: RefCell<HashMap<u64, Rc<PendingAuxiliaryNavigation>>> =
        RefCell::new(HashMap::new());
}

pub(super) fn HostMetadata(
    request: &FrameLoadRequest,
    auxiliary_target: Option<u64>,
) -> NavigationHostMetadata {
    NavigationHostMetadata {
        policy: request.navigation_policy.get(),
        auxiliary_target,
        noopener: request.noopener.get(),
        explicit_opener: request.explicit_opener.get(),
        never_send_referrer: request.never_send_referrer.get(),
        href_translate: request.href_translate.borrow().clone(),
        suggested_filename: request.resource.Read(|r| r.suggested_filename.clone()),
        triggering_event_info: request.triggering_event_info.get(),
        input_start_time: request.input_start_time.get(),
        client_navigation_reason: request.client_navigation_reason.get(),
        initiator: Some(request.initiator.clone()),
        blob_url_token: request.blob_url_token.borrow().clone(),
    }
}
fn ResourceURLRequest(request: &ResourceRequest) -> URLRequest {
    request.Read(|r| URLRequest {
        url: r.url.clone(),
        referrer: r.referrer.clone(),
        referrer_policy: Some(LoaderReferrerPolicy(r.referrer_policy)),
        method: r.method.clone(),
        encoded_body: r.body.clone(),
        headers: r.headers.clone(),
        ..Default::default()
    })
}

/// One frame's LocalFrameClient for its Interaction, bound to the Document
/// it was attached with (LocalFrame::GetDocument at that time); it goes
/// inert once a navigation replaces that Document.
pub(crate) struct FrameNavigationClient {
    self_: Weak<Self>,
    frame: Weak<LocalFrame>,
    document: Weak<FrameDocument>,
}

#[allow(non_snake_case)]
impl FrameNavigationClient {
    /// The client of `frame` for its Document `document`.
    pub(crate) fn new(frame: &Rc<LocalFrame>, document: &Rc<FrameDocument>) -> Rc<Self> {
        Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            frame: Rc::downgrade(frame),
            document: Rc::downgrade(document),
        })
    }
    /// The client of the frame `token` of `domain` for its current Document.
    fn ForFrame(domain: &Rc<FrameTree>, token: u64) -> Option<Rc<Self>> {
        let frame = domain.FrameOrMain(token)?;
        let document = frame.CurrentDocument()?;
        Some(Self::new(&frame, &document))
    }
    fn Retain(&self) -> Rc<Self> {
        self.self_.upgrade().expect("live frame navigation client")
    }
    fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.frame.upgrade()
    }
    fn Tree(&self) -> Option<Rc<FrameTree>> {
        self.Frame()?.Tree()
    }
    /// The bound Document while it is the frame's current Document.
    fn Document(&self) -> Option<Rc<FrameDocument>> {
        let current = self.Frame()?.CurrentDocument()?;
        let bound = self.document.upgrade()?;
        Rc::ptr_eq(&bound, &current).then_some(bound)
    }
    fn Token(&self) -> u64 {
        self.Frame()
            .map(|frame| frame.state.Identity())
            .expect("live Frame")
    }
    fn FrameToken(&self) -> Option<u64> {
        self.Document()?;
        Some(self.Token())
    }
    fn DocumentEngine(&self) -> Rc<dyn document::engine::IDocumentEngine> {
        self.Document()
            .map(|document| document.engines.document.clone())
            .expect("live Frame Document")
    }
    fn Live(&self) -> bool {
        self.Document()
            .is_some_and(|document| document.engines.document.borrow().GetDocument().IsActive())
    }
    /// The frame's Interaction (its EventHandler's activation state).
    fn Engine(&self) -> Option<interaction::Interaction<'static>> {
        self.Frame()?.CurrentDocument()?.Interaction()
    }
    fn Active(&self) -> bool {
        self.Engine()
            .is_some_and(|engine| engine.Query().HasTransientUserActivation())
    }
    fn IsMainFrame(&self) -> bool {
        // Blink: LocalFrame::IsMainFrame, read by FrameLoadRequest and the
        // Navigation API top-level gate (navigation_api.cc).
        self.Frame().is_some_and(|frame| frame.IsMainFrame())
    }
    /// FrameLoader::GetDocumentLoader of the frame.
    fn DocumentLoader(&self) -> Rc<loader::document_loader::DocumentLoaderNavigationState> {
        self.Frame()
            .expect("live Frame")
            .Loader()
            .GetDocumentLoader()
    }
    /// LocalFrame::DomWindow()'s navigation owner while it serves the bound
    /// Document.
    fn WindowNavigation(&self) -> Option<Rc<NavigationWindowEnvironment>> {
        let document = self.Document()?.engines.document.clone();
        let window = self.Frame()?.DomWindow()?;
        let navigation = window.navigation.clone();
        (navigation.Live() && Rc::ptr_eq(&navigation.Document(), &document))
            .then_some(navigation)
    }
    /// The frame's WebLocalFrameClient binding (LocalFrameClientImpl's
    /// web frame client: the host's for the main frame, the subframe
    /// stand-in for a child).
    fn WebClient(&self) -> Option<Rc<RefCell<dyn WebLocalFrameClient>>> {
        Some(self.Frame()?.WebClient())
    }
    fn RequestCrossDocument(&self, request: Rc<FrameLoadRequest>, load: FrameLoadType) {
        let request = self.Request(&request, NavigationTarget::SelfFrame, None);
        if let Some(frame) = self.Frame() {
            frame.StartNavigation(request, load);
        }
    }
    fn Request(
        &self,
        request: &FrameLoadRequest,
        target: NavigationTarget,
        auxiliary_target: Option<u64>,
    ) -> NavigationRequest {
        let mut resource = ResourceURLRequest(&request.resource);
        resource.navigation = Some(navigation_history::NavigationRequestMetadata {
            load_type: FrameLoadType::Standard,
            navigation_type: navigation_history::WebNavigationType::Determine(
                FrameLoadType::Standard,
                false,
                false,
            ),
            is_browser_initiated: false,
            had_transient_user_activation: request.resource.Read(|r| r.has_user_gesture),
            requestor_origin: Some(request.initiator.origin.clone()),
            propagated_text_fragment_token: None,
            internal_scroll_to_text_fragment: None,
            history_item: None,
            back_entries: Arc::from([]),
            forward_entries: Arc::from([]),
            navigation_api_state: None,
        });
        NavigationRequest {
            request: resource,
            target,
            replace_history: false,
            host: Some(HostMetadata(request, auxiliary_target)),
        }
    }
    fn PendingAuxiliary(
        &self,
        request: Rc<FrameLoadRequest>,
        target: NavigationTarget,
    ) -> Rc<PendingAuxiliaryNavigation> {
        request.SetFrameType(true);
        let id = NEXT_AUXILIARY_TARGET.fetch_add(1, Ordering::Relaxed);
        let document = self.DocumentEngine();
        let pending = Rc::new(PendingAuxiliaryNavigation {
            source: self.self_.clone(),
            document_token: document.borrow().GetDocument().Token(),
            document: Rc::downgrade(&document),
            id,
            request: self.Request(&request, target.clone(), Some(id)),
            target,
            continuation: RefCell::new(None),
        });
        PENDING_AUXILIARY_TARGETS.with(|targets| {
            targets.borrow_mut().insert(id, pending.clone());
        });
        pending
    }
    /// LocalFrame::CanNavigate (local_frame.cc) of this frame's Document
    /// toward the frame `target` of its tree for `url`: the anchor / form
    /// target lookup's check and Location::SetLocation's
    /// (location.cc:293-302) for a WindowProxy's Location.
    pub(crate) fn CanNavigateTo(&self, target: u64, url: &str) -> bool {
        let (Some(domain), Some(document)) = (self.Tree(), self.Document()) else {
            return false;
        };
        let Ok(parsed) = url::Url::parse(url) else {
            return false;
        };
        let source_origin = document.engines
            .document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone();
        let destination_origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
            url,
            None,
            Rc::new(source_origin.SchemeRegistryForRequests()),
        );
        interaction::embedder::navigation::CanNavigate(
            &NativeNavigationContext {
                client: self,
                domain,
            },
            &target,
            &interaction::embedder::navigation::NavigationDestination {
                origin: destination_origin,
                protocol: parsed.scheme(),
                host: parsed.host_str().unwrap_or(""),
            },
        )
    }
}

impl IAnchorNavigationClient for FrameNavigationClient {
    fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup {
        let request = request.clone();
        let Some(domain) = self.Tree() else {
            return AnchorNavigationLookup::Denied;
        };
        let Some(source) = self.FrameToken() else {
            return AnchorNavigationLookup::Denied;
        };
        let target_name = NavigationTarget::from(target);
        let sandbox = self
            .DocumentEngine()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .SandboxFlags();
        let token = if request.NavigationUsesCurrentFrame(sandbox) {
            Some(source)
        } else {
            domain.ResolveNavigationTarget(source, &target_name)
        };
        let Some(token) = token else {
            return AnchorNavigationLookup::Pending(self.PendingAuxiliary(request, target_name));
        };
        let url = request.resource.Read(|r| r.url.clone());
        if !self.CanNavigateTo(token, &url) {
            return AnchorNavigationLookup::Denied;
        }
        let Some(destination) =
            FrameNavigationClient::ForFrame(&domain, token).filter(|client| client.Live())
        else {
            return AnchorNavigationLookup::Denied;
        };
        let document = Rc::downgrade(&destination.DocumentEngine());
        AnchorNavigationLookup::Ready(Rc::new(LocalNavigationTarget {
            source: self.self_.clone(),
            destination,
            document,
            current: token == source,
        }))
    }
    /// LocalFrameClient::DownloadURL → the frame's web client.
    fn DownloadURL(&self, request: Rc<ResourceRequest>) {
        let Some(client) = self.WebClient() else {
            return;
        };
        client.borrow_mut().DidRequestNavigation(&NavigationRequest {
            request: ResourceURLRequest(&request),
            target: NavigationTarget::SelfFrame,
            replace_history: false,
            host: Some(NavigationHostMetadata {
                policy: NavigationPolicy::kNavigationPolicyDownload,
                auxiliary_target: None,
                noopener: false,
                explicit_opener: false,
                never_send_referrer: request.Read(|r| r.referrer_policy == ReferrerPolicy::Never),
                href_translate: None,
                suggested_filename: request.Read(|r| r.suggested_filename.clone()),
                triggering_event_info:
                    interaction::embedder::navigation::TriggeringEventInfo::NotFromEvent,
                input_start_time: TimeTicks::default(),
                client_navigation_reason:
                    interaction::embedder::navigation::ClientNavigationReason::AnchorClick,
                initiator: None,
                blob_url_token: None,
            }),
        });
    }
    /// PingLoader::SendLinkAuditPing through the Document's fetcher.
    fn FetchLinkAuditPing(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) {
        let (Some(domain), Some(document)) = (self.Tree(), self.Document()) else {
            return;
        };
        let Some(resources) = document.Resources() else {
            return;
        };
        let world = invocation
            .filter(|invocation| invocation.WorldId() != 0)
            .map_or(weborigin::content_security_policy::CSPWorld::Main, |invocation| {
                weborigin::content_security_policy::CSPWorld::Isolated(invocation.WorldIdentity())
            });
        let source = document.engines.document.borrow();
        // PingLoader::SendLinkAuditPing reads the top frame's Document
        // (Frame::Tree().Top()) when the source is not that Document.
        let top = domain
            .Document(domain.root)
            .filter(|top| !Rc::ptr_eq(top, &document.engines.document));
        let top = top.as_ref().map(|top| top.borrow());
        document_resources::ping_loader::SendLinkAuditPing(
            &resources,
            source.GetDocument(),
            top.as_ref().map(|top| top.GetDocument()),
            ResourceURLRequest(&request),
            world,
        );
    }
    /// NavigationApi::DispatchNavigateEvent for a download navigation of
    /// the frame's Window.
    fn DispatchNavigateEvent(
        &self,
        invocation: &dyn ScriptInvocation,
        params: DownloadNavigateEventParams,
    ) -> NavigateDispatchResult {
        self.WindowNavigation()
            .expect("script invocation Window")
            .Api()
            .DispatchNavigateEvent(invocation, params)
    }
    fn InformAboutCanceledNavigationDropped(&self, invocation: &dyn ScriptInvocation) {
        self.WindowNavigation()
            .expect("script invocation Window")
            .Api()
            .InformAboutCanceledNavigationDropped(invocation);
    }
    fn InitiatorStateToken(&self) -> [u64; 2] {
        self.DocumentLoader().InitiatorStateToken()
    }
}

impl interaction::embedder::frame::doors::LocalFrameClient for FrameNavigationClient {
    /// LocalFrame::Navigate(request, kStandard) of this frame: the request's
    /// `_self` target resolves to this frame.
    fn Navigate(&self, request: Rc<FrameLoadRequest>, policy: NavigationPolicy) {
        request.navigation_policy.set(policy);
        match self.FindOrCreateFrameForNavigation(&request, "_self") {
            AnchorNavigationLookup::Ready(target) => target.NavigateStandard(request),
            AnchorNavigationLookup::Pending(pending) => pending.Resume(Box::new(
                move |target: Option<Rc<dyn AnchorNavigationTarget>>| {
                    if let Some(target) = target {
                        target.NavigateStandard(request);
                    }
                },
            )),
            AnchorNavigationLookup::Denied => {}
        }
    }
    /// DragController::PerformDrag's navigation of the local root
    /// (drag_controller.cc: FrameLoadRequest with no origin window).
    fn NavigateDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        if let Some(frame) = self.Frame() {
            frame.NavigateDroppedURL(url, foreground, user_activation);
        }
    }
    fn StopAllLoaders(&self, events: &dyn interaction::embedder::navigation::DefaultActionsHost) {
        if let Some(frame) = self.Frame() {
            frame.StopAllLoaders(Some(events));
        }
    }
    /// FrameLoader's form-submission preconditions (frame_loader.cc
    /// ScheduleFormSubmission) for the target frame.
    fn PrepareFormNavigation(
        &self,
        target: &interaction::embedder::navigation::FrameNavigationTarget,
        events: &dyn interaction::embedder::navigation::DefaultActionsHost,
    ) -> bool {
        let Some(frame) = self.Frame() else {
            return false;
        };
        frame.PrepareFormNavigation(target, events)
    }
    /// ExecutionContext::GetReferrerPolicy: the DocumentLoader's current
    /// history item policy.
    fn DocumentReferrerPolicy(&self) -> ReferrerPolicy {
        self.DocumentLoader()
            .CurrentHistoryItem()
            .map_or(ReferrerPolicy::Default, |item| item.ReferrerPolicy())
    }
    fn ReportPartitioningBlobURLIssue(&self, url: &str) {
        browser_tracing::instant_with_text("navigation", "PartitioningBlobURLIssue", url, &[]);
    }
    /// LocalFrameClient::DidChangeScrollOffset's initial-scroll notice:
    /// DocumentLoader::GetInitialScrollState().was_scrolled_by_user.
    fn DidChangeInitialScrollState(&self) {
        if let Some(frame) = self.Frame() {
            frame.Loader().InitialScrollState().was_scrolled_by_user.set(true);
        }
    }
    /// WebPrescientNetworking::PrefetchDNS: Rechrom's network stack has no
    /// DNS prefetcher; the hint is traced.
    fn PrefetchDNS(&self, url: &str) {
        browser_tracing::instant_with_text("navigation", "PrefetchDNS", url, &[]);
    }
}

type TargetContinuation = Box<dyn FnOnce(Option<Rc<dyn AnchorNavigationTarget>>)>;
pub(super) struct PendingAuxiliaryNavigation {
    source: Weak<FrameNavigationClient>,
    document: Weak<dyn document::engine::IDocumentEngine>,
    document_token: [u64; 2],
    id: u64,
    request: NavigationRequest,
    target: NavigationTarget,
    continuation: RefCell<Option<TargetContinuation>>,
}
impl AnchorNavigationPending for PendingAuxiliaryNavigation {
    fn Resume(&self, continuation: TargetContinuation) {
        assert!(self
            .continuation
            .borrow_mut()
            .replace(continuation)
            .is_none());
        if let Some(source) = self.source.upgrade().filter(|source| source.Live()) {
            if let Some(page) = source.Frame().and_then(|frame| frame.Page()) {
                page.view_client
                    .borrow_mut()
                    .DidRequestAuxiliaryNavigationTarget(&AuxiliaryNavigationTargetRequest {
                        request_id: self.id,
                        request: self.request.clone(),
                    });
            }
        }
    }
}
impl PendingAuxiliaryNavigation {
    /// ChromeClient::CreateWindow's admission of the auxiliary context:
    /// the continuation resumes with the new target, or with none when the
    /// embedder refused or the source Document went away.
    fn Complete(&self, accepted: bool) {
        let continuation = self.continuation.borrow_mut().take();
        let Some(continuation) = continuation else {
            return;
        };
        let source = self.source.upgrade().filter(|source| source.Live());
        let current = source.as_ref().is_some_and(|source| {
            self.document.upgrade().is_some_and(|document| {
                Rc::ptr_eq(&document, &source.DocumentEngine())
                    && document.borrow().GetDocument().Token() == self.document_token
            })
        });
        continuation((accepted && current).then(|| {
            Rc::new(AuxiliaryNavigationTarget {
                source: self.source.clone(),
                id: self.id,
                target: self.target.clone(),
            }) as Rc<dyn AnchorNavigationTarget>
        }));
    }
}
struct AuxiliaryNavigationTarget {
    source: Weak<FrameNavigationClient>,
    id: u64,
    target: NavigationTarget,
}
impl AnchorNavigationTarget for AuxiliaryNavigationTarget {
    fn IsCurrentFrame(&self) -> bool {
        false
    }
    fn NavigateStandard(&self, request: Rc<FrameLoadRequest>) {
        let Some(source) = self.source.upgrade().filter(|source| source.Live()) else {
            return;
        };
        let Some(client) = source.WebClient() else {
            return;
        };
        let request = source.Request(&request, self.target.clone(), Some(self.id));
        client.borrow_mut().DidRequestNavigation(&request);
    }
}
struct LocalNavigationTarget {
    source: Weak<FrameNavigationClient>,
    destination: Rc<FrameNavigationClient>,
    document: Weak<dyn document::engine::IDocumentEngine>,
    current: bool,
}
impl AnchorNavigationTarget for LocalNavigationTarget {
    fn IsCurrentFrame(&self) -> bool {
        self.current
    }
    fn NavigateStandard(&self, request: Rc<FrameLoadRequest>) {
        self.NavigateStandardWithInvocation(request, None);
    }
    fn NavigateStandardWithInvocation(
        &self,
        request: Rc<FrameLoadRequest>,
        invocation: Option<&dyn ScriptInvocation>,
    ) {
        let destination = &self.destination;
        if !destination.Live() {
            return;
        }
        let Some(document) = self
            .document
            .upgrade()
            .filter(|doc| Rc::ptr_eq(doc, &destination.DocumentEngine()))
        else {
            return;
        };
        if request.navigation_policy.get() != NavigationPolicy::kNavigationPolicyCurrentTab {
            let Some(source) = self.source.upgrade().filter(|source| source.Live()) else {
                return;
            };
            if request.navigation_policy.get() == NavigationPolicy::kNavigationPolicyDownload {
                if let Some(client) = source.WebClient() {
                    client.borrow_mut().DidRequestNavigation(&source.Request(
                        &request,
                        NavigationTarget::SelfFrame,
                        None,
                    ));
                }
                return;
            }
            let pending = source.PendingAuxiliary(request.clone(), NavigationTarget::NewContext);
            pending.Resume(Box::new(move |target| {
                if let Some(target) = target {
                    target.NavigateStandard(request);
                }
            }));
            return;
        }
        // Blink: FrameLoader::StartNavigation's SetRequestContextFrameType
        // (frame_loader.cc: kTopLevel for the main frame, kNested otherwise).
        request.SetFrameType(destination.IsMainFrame());
        if let (Some(invocation), Some(window)) = (invocation, destination.WindowNavigation()) {
            NavigationApiEnvironment::Navigate(
                window.as_ref(),
                invocation,
                request,
                FrameLoadType::Standard,
            );
        } else {
            destination.RequestCrossDocument(request, FrameLoadType::Standard);
        }
        drop(document);
    }
}

/// The frame-tree facts Frame::CanNavigate reads (local_frame.cc), for the
/// navigation's source frame.
struct NativeNavigationContext<'a> {
    client: &'a FrameNavigationClient,
    domain: Rc<FrameTree>,
}
impl interaction::embedder::navigation::LocalFrameNavigationContext
    for NativeNavigationContext<'_>
{
    type Frame = u64;
    fn SourceFrame(&self) -> u64 {
        self.client.Token()
    }
    fn Parent(&self, frame: &u64) -> Option<u64> {
        self.domain.Frame(*frame).map(|frame| frame.parent)
    }
    // The native FrameTree currently has no cross-Page opener Frame owner.
    // Auxiliary context creation and its opener policy stay with the embedding.
    fn Opener(&self, _frame: &u64) -> Option<u64> {
        None
    }
    fn IsInSamePage(&self, a: &u64, b: &u64) -> bool {
        self.domain.Document(*a).is_some() && self.domain.Document(*b).is_some()
    }
    fn SecurityOrigin(&self, frame: &u64) -> Rc<dyn weborigin::security::SecurityOriginOwner> {
        self.domain
            .Document(*frame)
            .expect("live target Frame")
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone()
    }
    fn IsMainFrame(&self, frame: &u64) -> bool {
        *frame == self.domain.root
    }
    fn IsPageMainFrameFencedFrameRoot(&self, _frame: &u64) -> bool {
        false
    }
    fn IsInFencedFrameTree(&self) -> bool {
        false
    }
    fn SandboxFlags(&self) -> weborigin::security::SandboxFlags {
        self.client
            .DocumentEngine()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .SandboxFlags()
    }
    fn HasTransientUserActivation(&self) -> bool {
        self.client.Active()
    }
    fn HasStickyUserActivation(&self) -> bool {
        self.client
            .Engine()
            .is_some_and(|engine| engine.Query().HasStickyUserActivation())
    }
    fn CanNavigateTopWithoutUserGesture(&self) -> bool {
        self.client
            .DocumentEngine()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .CanNavigateTopWithoutUserGesture()
    }
    fn AllowPopup(&self) -> bool {
        self.client
            .WebClient()
            .is_some_and(|client| client.borrow().AllowsPopupNavigation())
    }
    fn CountOpenerNavigationWithoutGesture(&self) {
        browser_tracing::instant("navigation", "OpenerNavigationWithoutGesture", &[]);
    }
    fn ReportNavigationError(
        &self,
        target: &u64,
        reason: interaction::embedder::navigation::NavigationError,
    ) {
        browser_tracing::instant_with_text(
            "navigation",
            "NavigationError",
            reason.Message(),
            &[
                ("source_frame", self.client.Token() as f64),
                ("target_frame", *target as f64),
            ],
        );
    }
    fn DidBlockNavigation(
        &self,
        reason: interaction::embedder::navigation::NavigationBlockedReason,
    ) {
        if !browser_tracing::enabled() {
            return;
        }
        browser_tracing::instant_with_text(
            "navigation",
            "DidBlockNavigation",
            &format!("{reason:?}"),
            &[("source_frame", self.client.Token() as f64)],
        );
    }
}

impl Page {
    /// The embedder's answer to an auxiliary navigation target request
    /// (ChromeClient::CreateWindow's admission, WebViewClient).
    pub fn CompleteAuxiliaryNavigationTarget(&self, request_id: u64, accepted: bool) {
        let pending =
            PENDING_AUXILIARY_TARGETS.with(|targets| targets.borrow_mut().remove(&request_id));
        if let Some(pending) = pending {
            pending.Complete(accepted);
        }
    }
}
