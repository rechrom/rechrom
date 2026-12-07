//! Native loader, FrameTree, network and task leaves for HTMLAnchorElement.
//! Source hyperlink/download/ping policy remains in interaction. Browser
//! routes the same FrameLoadRequest and resumes target creation only after the
//! embedding has admitted the actual auxiliary context.
use super::*;
use super::super::frame_client::FrameClient;
use super::super::local_frame::{FrameTree, LocalFrame};
use interaction::embedder::navigation::{
    AnchorNavigationApi,
    DownloadNavigateEventParams,
    NavigateDispatchResult,
    NavigationEventModifiers,
    NavigationPolicy,
    RequestContext,
    ResourceRequest,
    anchor_element_utils::{self},
    html_anchor_element::*,
};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_AUXILIARY_TARGET: AtomicU64 = AtomicU64::new(1);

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
/// LocalFrame's anchor-navigation state: the frame's `FrameClient` for its
/// current Document (the one object that implements AnchorNavigationHost,
/// FrameLoadRequestEnvironment and AnchorNavigationApi for the frame) and the
/// auxiliary targets awaiting the embedding. An iframe's client is bound to
/// its Document, so a replaced Document gets a new client.
pub(in crate::page) struct NativeAnchorNavigationHost {
    client: RefCell<Option<Rc<FrameClient>>>,
    pending_anchor_targets: RefCell<HashMap<u64, Rc<PendingAuxiliaryNavigation>>>,
}
impl NativeAnchorNavigationHost {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            client: RefCell::new(None),
            pending_anchor_targets: Default::default(),
        })
    }
    /// The frame's client for its current Document.
    fn Client(&self, frame: &Rc<LocalFrame>) -> Rc<FrameClient> {
        let mut client = self.client.borrow_mut();
        if let Some(current) = client.as_ref().filter(|client| client.Document().is_some()) {
            return current.clone();
        }
        let current = FrameClient::For(frame);
        *client = Some(current.clone());
        current
    }
}
impl FrameClient {
    fn AnchorToken(&self) -> u64 {
        self.Frame()
            .map(|frame| frame.state.Identity())
            .expect("live Frame")
    }
    fn AnchorState(&self) -> Option<Rc<NativeAnchorNavigationHost>> {
        self.Frame()?.anchor_navigation.get().cloned()
    }
    /// The frame's retained client: the one its anchor-navigation state holds
    /// for the current Document.
    fn AnchorRetain(&self) -> Rc<FrameClient> {
        self.Tree()
            .and_then(|tree| tree.AnchorNavigationHost(self.AnchorToken()))
            .expect("retained Frame loader service")
    }
    fn AnchorFrameToken(&self) -> Option<u64> {
        self.Document()?;
        Some(self.AnchorToken())
    }
    fn AnchorDocument(&self) -> Rc<DocumentEngine> {
        self.Document()
            .map(|document| document.document.clone())
            .expect("live Frame Document")
    }
    fn AnchorEngine(&self) -> Option<interaction::Interaction<'static>> {
        let token = self.Frame()?.state.Identity();
        self.Tree()?.FocusInteraction(token)
    }
    fn AnchorWindowEnvironment(&self) -> Option<Rc<NavigationWindowEnvironment>> {
        let domain = self.Tree()?;
        let document = self.Document()?.document.clone();
        // Rechrom ownership split, not a Blink branch: the main frame's
        // Window registers its navigation environment with the FrameTree
        // (NavigationPageHost::RegisterRootNavigation); a child frame's is
        // held by its FrameWindow.
        if self.IsMainFrame() {
            return domain.root_navigation.borrow().upgrade().filter(|window| {
                window.Live() && Rc::ptr_eq(&window.Document(), &document)
            });
        }
        let window = self.Frame()?.DomWindow()?;
        let navigation = window.navigation.clone();
        (navigation.Live() && Rc::ptr_eq(&navigation.Document(), &document))
            .then_some(navigation)
    }
    /// The live Window's task runner (ExecutionContext::GetTaskRunner), held
    /// by its navigation environment: posting never borrows the Window
    /// bindings, which a running script call (a.click()) may hold.
    fn AnchorWindowTaskRunner(&self) -> Option<webapi::realm_global::WindowTaskQueue> {
        let environment = self.AnchorWindowEnvironment()?;
        environment.LiveTaskRunner()
    }
    fn AnchorLive(&self) -> bool {
        self.Document()
            .is_some_and(|document| document.document.borrow().GetDocument().IsActive())
    }
    fn AnchorURL(&self) -> String {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .DocumentURL()
            .to_owned()
    }
    fn AnchorComplete(&self, url: &str) -> Option<String> {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .BaseURL()
            .CompleteURL(url)
            .map(|u| u.into())
    }
    fn AnchorActive(&self) -> bool {
        self.AnchorEngine()
            .is_some_and(|e| e.Query().HasTransientUserActivation())
    }
    fn AnchorSameOrigin(&self, url: &str) -> bool {
        let doc = self.AnchorDocument();
        let doc = doc.borrow();
        let origin = doc.GetDocument().SecurityContext().Origin();
        let destination = dom::persistent_document::SecurityOrigin::CreateForNavigation(
            url,
            None,
            Rc::new(origin.SchemeRegistryForRequests()),
        );
        origin.IsSameOriginWith(&destination)
    }
    fn AnchorLoader(&self) -> Rc<loader::document_loader::DocumentLoaderNavigationState> {
        // Rechrom ownership split: the main frame's DocumentLoader is the
        // Page's LoaderEngine; a child frame's is its FrameDocument's.
        if self.IsMainFrame() {
            return self.Page().expect("live Page").DocumentLoaderNavigation();
        }
        self.Document()
            .and_then(|document| document.navigation_state.get().cloned())
            .expect("Frame DocumentLoader precedes navigation")
    }
    fn AnchorRequestCrossDocument(
        &self,
        request: Rc<FrameLoadRequest>,
        load: FrameLoadType,
        _history: Option<Rc<HistoryItem>>,
    ) {
        let request = self.AnchorRequest(&request, NavigationTarget::SelfFrame, None);
        // Rechrom ownership split: the main frame's navigation goes to the
        // embedding (the Page's client); a child frame navigates through its
        // own FrameLoader.
        if self.IsMainFrame() {
            if let Some(page) = self.Page() {
                page.client.borrow_mut().DidRequestNavigation(&request);
            }
        } else if let Some(frame) = self.Frame() {
            frame.RequestScriptNavigationRequest(request.request, load);
        }
    }
    fn AnchorRequest(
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
    fn AnchorPendingAuxiliary(
        &self,
        request: Rc<FrameLoadRequest>,
        target: NavigationTarget,
    ) -> Rc<PendingAuxiliaryNavigation> {
        request.SetFrameType(true);
        let id = NEXT_AUXILIARY_TARGET.fetch_add(1, Ordering::Relaxed);
        let pending = Rc::new(PendingAuxiliaryNavigation {
            environment: Rc::downgrade(&self.AnchorRetain()),
            document: Rc::downgrade(&self.AnchorDocument()),
            document_token: self.AnchorDocument().borrow().GetDocument().Token(),
            id,
            request: self.AnchorRequest(&request, target.clone(), Some(id)),
            target,
            continuation: RefCell::new(None),
        });
        self.AnchorState()
            .expect("live Frame anchor navigation state")
            .pending_anchor_targets
            .borrow_mut()
            .insert(id, pending.clone());
        pending
    }
    fn AnchorCompleteAuxiliary(&self, id: u64, accepted: bool) -> bool {
        let Some(state) = self.AnchorState() else {
            return false;
        };
        let pending = state.pending_anchor_targets.borrow_mut().remove(&id);
        let Some(pending) = pending else {
            return false;
        };
        let continuation = pending.continuation.borrow_mut().take();
        if let Some(continuation) = continuation {
            let current = self.AnchorLive()
                && pending.document.upgrade().is_some_and(|document| {
                    Rc::ptr_eq(&document, &self.AnchorDocument())
                        && document.borrow().GetDocument().Token() == pending.document_token
                });
            continuation((accepted && current).then(|| {
                Rc::new(AuxiliaryNavigationTarget {
                    environment: Rc::downgrade(&self.AnchorRetain()),
                    id,
                    target: pending.target.clone(),
                }) as Rc<dyn AnchorNavigationTarget>
            }));
        }
        true
    }
}
impl FrameTree {
    /// The frame's client for its current Document: the frame's
    /// AnchorNavigationHost, FrameLoadRequestEnvironment and
    /// AnchorNavigationApi.
    pub(in crate::page) fn AnchorNavigationHost(
        self: &Rc<Self>,
        token: u64,
    ) -> Option<Rc<FrameClient>> {
        let frame = self.FrameOrMain(token)?;
        frame.CurrentDocument()?;
        let state = frame
            .anchor_navigation
            .get_or_init(NativeAnchorNavigationHost::new)
            .clone();
        Some(state.Client(&frame))
    }
}
impl FrameLoadRequestEnvironment for FrameClient {
    fn InitiatorSecurityOriginOwner(&self) -> Rc<dyn weborigin::security::SecurityOriginOwner> {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone()
    }
    fn Now(&self) -> TimeTicks {
        self.Page()
            .expect("Frame clock")
            .InteractionEventClock()
            .Now()
    }
    fn CurrentInputStartTime(&self) -> Option<TimeTicks> {
        super::super::native_event_handler_host::CurrentInputStartTime()
    }
    fn BaseURL(&self) -> String {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .BaseURL()
            .AsStr()
            .to_owned()
    }
    fn OutgoingReferrer(&self) -> String {
        self.AnchorURL()
    }
    fn DocumentReferrerPolicy(&self) -> ReferrerPolicy {
        self.AnchorLoader()
            .CurrentHistoryItem()
            .map_or(ReferrerPolicy::Default, |i| i.ReferrerPolicy())
    }
    fn GenerateReferrer(&self, policy: ReferrerPolicy, url: &str, source: &str) -> String {
        LoaderReferrerPolicy(policy).GenerateReferrer(source, url)
    }
    fn HasTransientUserActivation(&self) -> bool {
        self.AnchorActive()
    }
    fn RemoveDanglingMarkupInTargetEnabled(&self) -> bool {
        true
    }
    fn TargetBlankImpliesNoOpener(&self) -> bool {
        true
    }
    fn RelOpenerBcgDependencyHintEnabled(&self) -> bool {
        false
    }
    fn BlobURLSiteDiffersFromTopLevelSite(&self, url: &str) -> bool {
        let document = self.AnchorDocument();
        let document = document.borrow();
        let manager = document.GetDocument().SecurityContext().PublicURLManager();
        let Some(origin) = manager.OriginForURL(url) else {
            return false;
        };
        let differs = &weborigin::security::SchemefulSite::FromOrigin(&origin)
            != manager.StorageKey().TopLevelSite();
        differs
    }
    fn EnforceNoopenerOnBlobURLNavigation(&self) -> bool {
        true
    }
    fn BlobURLPartitioningDisabled(&self) -> bool {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .PublicURLManager()
            .PartitioningDisabled()
    }
    fn ResolveBlobURLToken(
        &self,
        url: &str,
        top_level: bool,
    ) -> Arc<interaction::embedder::events::BlobURLToken> {
        let document = self.AnchorDocument();
        let document = document.borrow();
        let manager = document.GetDocument().SecurityContext().PublicURLManager();
        manager
            .ResolveAsBlobURLToken(
                url,
                top_level,
                true,
                manager.PartitioningDisabled(),
                manager.HasStorageAccess(),
                dom::navigation_tokens::CreateNavigationToken(),
            )
            .0
    }
    fn CountUse(&self, _feature: &'static str) {}
    fn ReportPartitioningBlobURLIssue(&self, url: &str) {
        browser_tracing::instant_with_text("navigation", "PartitioningBlobURLIssue", url, &[]);
    }
}
type TargetContinuation = Box<dyn FnOnce(Option<Rc<dyn AnchorNavigationTarget>>)>;
pub(super) struct PendingAuxiliaryNavigation {
    environment: Weak<FrameClient>,
    document: Weak<DocumentEngine>,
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
        if let Some(environment) = self.environment.upgrade().filter(|e| e.AnchorLive()) {
            if let Some(page) = environment.Page() {
                page.client
                    .borrow_mut()
                    .DidRequestAuxiliaryNavigationTarget(&AuxiliaryNavigationTargetRequest {
                        request_id: self.id,
                        request: self.request.clone(),
                    });
            }
        }
    }
}
struct AuxiliaryNavigationTarget {
    environment: Weak<FrameClient>,
    id: u64,
    target: NavigationTarget,
}
impl AnchorNavigationTarget for AuxiliaryNavigationTarget {
    fn IsCurrentFrame(&self) -> bool {
        false
    }
    fn NavigateStandard(&self, request: Rc<FrameLoadRequest>) {
        let Some(environment) = self.environment.upgrade().filter(|e| e.AnchorLive()) else {
            return;
        };
        let Some(page) = environment.Page() else {
            return;
        };
        let request = environment.AnchorRequest(&request, self.target.clone(), Some(self.id));
        page.client.borrow_mut().DidRequestNavigation(&request);
    }
}
struct LocalNavigationTarget {
    source: Weak<FrameClient>,
    destination: Weak<FrameClient>,
    document: Weak<DocumentEngine>,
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
        let Some(destination) = self.destination.upgrade().filter(|e| e.AnchorLive()) else {
            return;
        };
        let Some(document) = self
            .document
            .upgrade()
            .filter(|doc| Rc::ptr_eq(doc, &destination.AnchorDocument()))
        else {
            return;
        };
        if request.navigation_policy.get() != NavigationPolicy::kNavigationPolicyCurrentTab {
            let Some(source) = self.source.upgrade().filter(|e| e.AnchorLive()) else {
                return;
            };
            if request.navigation_policy.get() == NavigationPolicy::kNavigationPolicyDownload {
                if let Some(page) = source.Page() {
                    page.client
                        .borrow_mut()
                        .DidRequestNavigation(&source.AnchorRequest(
                            &request,
                            NavigationTarget::SelfFrame,
                            None,
                        ));
                }
                return;
            }
            let pending = source.AnchorPendingAuxiliary(request.clone(), NavigationTarget::NewContext);
            pending.Resume(Box::new(move |target| {
                if let Some(target) = target {
                    target.NavigateStandard(request);
                }
            }));
            return;
        }
        request.SetFrameType(destination.IsMainFrame());
        if let (Some(invocation), Some(window)) = (invocation, destination.AnchorWindowEnvironment()) {
            NavigationApiEnvironment::Navigate(
                window.as_ref(),
                invocation,
                request,
                FrameLoadType::Standard,
            );
        } else {
            destination.AnchorRequestCrossDocument(request, FrameLoadType::Standard, None);
        }
        drop(document);
    }
}
struct DelayedNavigationTask(Rc<RefCell<Option<Box<dyn FnOnce()>>>>);
impl AnchorNavigationTaskHandle for DelayedNavigationTask {}
impl Drop for DelayedNavigationTask {
    fn drop(&mut self) {
        self.0.borrow_mut().take();
    }
}
impl AnchorNavigationHost for FrameClient {
    fn ServerMapContentPoint(
        &self,
        target: u64,
        absolute: &gfx::PointF,
    ) -> Option<(f32, f32, f32)> {
        // Rechrom ownership split: the main frame's Layout is the Page's,
        // brought up to date for the node first.
        if !self.IsMainFrame() {
            let runtime = self.Document()?;
            let _document_lease = crate::page::LeaseLayoutDocument(&runtime.document);
            let layout = runtime.layout.borrow();
            layout
                .Query().Output()?
                .Node(target)?
                .ServerMapContentPoint(absolute)
        } else {
            let page = self.Page()?;
            page.EnsureLayoutOutputForNode(target);
            let _document_lease = crate::page::LeaseLayoutDocument(&page.main.Current().document);
            let current_main = page.main.Current();
            let layout = current_main.layout.borrow();
            layout
                .Query().Output()?
                .Node(target)?
                .ServerMapContentPoint(absolute)
        }
    }
    fn CurrentInputNavigationModifiers(&self) -> Option<NavigationEventModifiers> {
        super::super::native_event_handler_host::CurrentInputNavigationModifiers()
    }
    fn NewTabModifierSetFromIsolatedWorld(&self) -> bool {
        interaction::events::UIEventWithKeyState::NewTabModifierSetFromIsolatedWorld()
    }
    fn SendPings(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        completed_url: &str,
        ping_attribute: Option<&str>,
    ) {
        anchor_element_utils::SendPings(self, invocation, completed_url, ping_attribute);
    }
    fn CanReadContent(&self, completed_url: &str) -> bool {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .CanReadContent(completed_url)
    }
    fn HandleDownloadAttribute(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        source: EventTargetRef,
        download: &str,
        completed_url: &str,
        is_trusted: bool,
        request: Rc<ResourceRequest>,
    ) {
        anchor_element_utils::HandleDownloadAttributeWithInvocation(
            invocation,
            self,
            source,
            download,
            completed_url,
            is_trusted,
            request,
        );
    }
    fn PostDelayedNavigationTask(
        &self,
        task: Box<dyn FnOnce()>,
    ) -> Rc<dyn AnchorNavigationTaskHandle> {
        let document = Rc::downgrade(&self.AnchorDocument());
        let token = self.AnchorDocument().borrow().GetDocument().Token();
        let task = Rc::new(RefCell::new(Some(Box::new(move || {
            if document.upgrade().is_some_and(|document| {
                let document = document.borrow();
                document.GetDocument().IsActive() && document.GetDocument().Token() == token
            }) {
                task();
            }
        }) as Box<dyn FnOnce()>)));
        if let Some(task_runner) = self.AnchorWindowTaskRunner() {
            let scheduled = task.clone();
            // ui/events/event_constants.h::kDoubleClickTimeMs.
            task_runner.EnqueueDelayedNativeTask(
                Duration::from_millis(500),
                Box::new(move || {
                    let task = scheduled.borrow_mut().take();
                    if let Some(task) = task {
                        task();
                    }
                }),
            );
        } else if let Some(page) = self.Page() {
            page.popup_tasks.Post(
                page.main.Current().document.borrow().GetDocument().RootHandle(),
                0.5,
                super::super::popup_tasks::PageInteractionTask::AnchorNavigation(task.clone()),
            );
        }
        Rc::new(DelayedNavigationTask(task))
    }
    fn SetDelayedNavigationTaskHandle(&self, handle: Rc<dyn AnchorNavigationTaskHandle>) {
        if let Some(interaction) = self.AnchorEngine() {
            interaction.Bind(
                interaction::mutation::InteractionBinding::DelayedNavigationTaskHandle(handle),
            );
        }
    }
    fn CreateHyperlinkFrameLoadRequest(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) -> Option<Rc<FrameLoadRequest>> {
        if !self.AnchorLive() {
            return None;
        }
        request.Mutate(|r| r.context = RequestContext::Hyperlink);
        let document = self.AnchorDocument();
        let document = document.borrow();
        let document = document.GetDocument();
        Some(FrameLoadRequest::new(
            &request,
            self.AnchorRetain(),
            NavigationInitiator {
                origin: RequestorOriginFor(document.SecurityContext().Origin()),
                state_token: self.AnchorLoader().InitiatorStateToken(),
                document_token: Some(document.Token()),
                world_id: invocation.map_or(0, |i| i.WorldId()),
                source_location: invocation.and_then(|i| i.CaptureStackSourceLocation()),
                script_tool_invocation_id: invocation.and_then(|i| i.ScriptToolInvocationId()),
            },
        ))
    }
    fn FindOrCreateFrameForNavigation(
        &self,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup {
        let request = request.clone();
        let Some(domain) = self.Tree() else {
            return AnchorNavigationLookup::Denied;
        };
        let Some(source) = self.AnchorFrameToken() else {
            return AnchorNavigationLookup::Denied;
        };
        let target_name = NavigationTarget::from(target);
        let sandbox = self
            .AnchorDocument()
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
            return AnchorNavigationLookup::Pending(self.AnchorPendingAuxiliary(request, target_name));
        };
        let url = request.resource.Read(|r| r.url.clone());
        let Ok(parsed) = url::Url::parse(&url) else {
            return AnchorNavigationLookup::Denied;
        };
        let source_origin = self
            .AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone();
        let destination_origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
            &url,
            None,
            Rc::new(source_origin.SchemeRegistryForRequests()),
        );
        if !interaction::embedder::navigation::CanNavigate(
            &NativeNavigationContext {
                host: self,
                domain: domain.clone(),
            },
            &token,
            &interaction::embedder::navigation::NavigationDestination {
                origin: destination_origin,
                protocol: parsed.scheme(),
                host: parsed.host_str().unwrap_or(""),
            },
        ) {
            return AnchorNavigationLookup::Denied;
        }
        let Some(destination) = domain.AnchorNavigationHost(token).filter(|e| e.AnchorLive()) else {
            return AnchorNavigationLookup::Denied;
        };
        AnchorNavigationLookup::Ready(Rc::new(LocalNavigationTarget {
            source: Rc::downgrade(&self.AnchorRetain()),
            destination: Rc::downgrade(&destination),
            document: Rc::downgrade(&destination.AnchorDocument()),
            current: token == source,
        }))
    }
    fn HrefTranslateEnabled(&self) -> bool {
        false
    }
    fn HasTransientUserActivation(&self) -> bool {
        self.AnchorActive()
    }
    fn IsAdFrame(&self) -> bool {
        self.AnchorDocument().borrow().GetDocument().IsAdFrame()
    }
    fn IsAdScriptInStack(&self) -> bool {
        false
    }
    fn SandboxedDownloads(&self) -> bool {
        self.AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .IsSandboxed(weborigin::security::SandboxFlags::DOWNLOADS)
    }
    fn RequestorOrigin(&self) -> RequestorOrigin {
        RequestorOriginFor(
            self.AnchorDocument()
                .borrow()
                .GetDocument()
                .SecurityContext()
                .Origin(),
        )
    }
    fn DocumentReferrerPolicy(&self) -> ReferrerPolicy {
        FrameLoadRequestEnvironment::DocumentReferrerPolicy(self)
    }
    fn OutgoingReferrer(&self) -> String {
        self.AnchorURL()
    }
    fn GenerateReferrer(&self, policy: ReferrerPolicy, url: &str, source: &str) -> String {
        FrameLoadRequestEnvironment::GenerateReferrer(self, policy, url, source)
    }
    fn NavigationApi(&self) -> &dyn AnchorNavigationApi {
        self
    }
    fn DownloadURL(&self, request: Rc<ResourceRequest>) {
        let Some(page) = self.Page() else {
            return;
        };
        page.client.borrow_mut().DidRequestNavigation(&NavigationRequest {
            request: ResourceURLRequest(&request), target: NavigationTarget::SelfFrame, replace_history: false,
            host: Some(NavigationHostMetadata {
                policy: NavigationPolicy::kNavigationPolicyDownload, auxiliary_target: None,
                noopener: false, explicit_opener: false, never_send_referrer: request.Read(|r| r.referrer_policy == ReferrerPolicy::Never),
                href_translate: None, suggested_filename: request.Read(|r| r.suggested_filename.clone()),
                triggering_event_info: interaction::embedder::navigation::TriggeringEventInfo::NotFromEvent,
                input_start_time: TimeTicks::default(), client_navigation_reason: interaction::embedder::navigation::ClientNavigationReason::AnchorClick,
                initiator: None, blob_url_token: None,
            }),
        });
    }
    fn HyperlinkAuditingEnabled(&self) -> bool {
        true
    }
    fn HasArchive(&self) -> bool {
        false
    }
    fn CompleteURL(&self, url: &str) -> String {
        self.AnchorComplete(url).unwrap_or_default()
    }
    fn DocumentURL(&self) -> String {
        self.AnchorURL()
    }
    fn IsHTTPFamily(&self, url: &str) -> bool {
        url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
    }
    fn IsHTTP(&self, url: &str) -> bool {
        url::Url::parse(url).is_ok_and(|u| u.scheme() == "http")
    }
    fn CanAccessPingOrigin(&self, url: &str) -> bool {
        self.AnchorSameOrigin(url)
    }
    fn FetchLinkAuditPing(
        &self,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) {
        let Some(domain) = self.Tree() else {
            return;
        };
        let Some(resources) = self.AnchorFrameToken().and_then(|token| domain.Resources(token)) else {
            return;
        };
        let document = self.AnchorDocument();
        let document = document.borrow();
        let document = document.GetDocument();
        let origin = document.SecurityContext().Origin();
        let requestor_origin = match origin.Tuple() {
            Some(tuple) => loader::network::FetchOrigin::Tuple {
                scheme: tuple.scheme.clone(),
                host: tuple.host.clone(),
                port: tuple.port,
            },
            None => loader::network::FetchOrigin::Opaque(
                origin
                    .OpaqueNonce()
                    .expect("original opaque request origin"),
            ),
        };
        let mut security = FrameFetchSecurity(document);
        if !self.IsMainFrame() {
            let top = domain.Document(domain.root).expect("live top Frame");
            let top = top.borrow();
            let top_security = FrameFetchSecurity(top.GetDocument());
            let security = Arc::get_mut(&mut security).expect("new request security inputs");
            security.current_frame_is_top = false;
            security.top_frame = top_security.current_frame.clone();
        }
        resources.FetchRawKeepalive(
            ResourceURLRequest(&request),
            document_resources::RawResourceFetchOptions {
                security,
                context: weborigin::content_security_policy::CSPRequestContext::Ping,
                world: invocation
                    .filter(|i| i.WorldId() != 0)
                    .map_or(weborigin::content_security_policy::CSPWorld::Main, |i| {
                        weborigin::content_security_policy::CSPWorld::Isolated(i.WorldIdentity())
                    }),
                requestor_origin,
                mode: loader::network::FetchMode::NoCors,
                credentials: loader::network::FetchCredentialsMode::Include,
                redirect: loader::network::FetchRedirectMode::Follow,
            },
        );
    }
    fn CountUse(&self, _feature: &'static str) {}
    fn CountDeprecation(&self, _feature: &'static str) {}
    fn DownloadAttributeTooLong(&self, _length: usize) {}
}
struct NativeNavigationContext<'a> {
    host: &'a FrameClient,
    domain: Rc<super::super::local_frame::FrameTree>,
}
impl interaction::embedder::navigation::LocalFrameNavigationContext
    for NativeNavigationContext<'_>
{
    type Frame = u64;
    fn SourceFrame(&self) -> u64 {
        self.host.AnchorToken()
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
        self.host
            .AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .SandboxFlags()
    }
    fn HasTransientUserActivation(&self) -> bool {
        self.host.AnchorActive()
    }
    fn HasStickyUserActivation(&self) -> bool {
        self.host
            .AnchorEngine()
            .is_some_and(|e| e.Query().HasStickyUserActivation())
    }
    fn CanNavigateTopWithoutUserGesture(&self) -> bool {
        self.host
            .AnchorDocument()
            .borrow()
            .GetDocument()
            .SecurityContext()
            .CanNavigateTopWithoutUserGesture()
    }
    fn AllowPopup(&self) -> bool {
        self.host
            .Page()
            .is_some_and(|page| page.client.borrow().AllowsPopupNavigation())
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
                ("source_frame", self.host.AnchorToken() as f64),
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
            &[("source_frame", self.host.AnchorToken() as f64)],
        );
    }
}
impl AnchorNavigationApi for FrameClient {
    fn DispatchNavigateEvent(
        &self,
        invocation: &dyn ScriptInvocation,
        params: DownloadNavigateEventParams,
    ) -> NavigateDispatchResult {
        let mut event = NavigateEventDispatchParams::new(
            params.url,
            NavigateEventType::CrossDocument,
            FrameLoadType::Standard,
        );
        *event.source_element.borrow_mut() = Some(params.source_element);
        event.download_filename = Some(params.download_filename);
        event.involvement = if params.activation {
            UserNavigationInvolvement::Activation
        } else {
            UserNavigationInvolvement::None
        };
        self.AnchorWindowEnvironment()
            .expect("script invocation Window")
            .Api()
            .Dispatch(invocation, Rc::new(event))
    }
    fn InformAboutCanceledNavigationDropped(&self, invocation: &dyn ScriptInvocation) {
        self.AnchorWindowEnvironment().expect("script invocation Window").Api().InformAboutCanceledNavigation(invocation, interaction::embedder::navigation::CancelNavigationReason::Dropped);
    }
}
impl Page {
    pub fn CompleteAuxiliaryNavigationTarget(&self, request_id: u64, accepted: bool) {
        let domain = self.state.FrameTree();
        if domain
            .AnchorNavigationHost(domain.root)
            .is_some_and(|root| root.AnchorCompleteAuxiliary(request_id, accepted))
        {
            return;
        }
        let frames = domain.frames.borrow().keys().copied().collect::<Vec<_>>();
        for token in frames {
            if domain
                .AnchorNavigationHost(token)
                .is_some_and(|host| host.AnchorCompleteAuxiliary(request_id, accepted))
            {
                return;
            }
        }
    }
}
