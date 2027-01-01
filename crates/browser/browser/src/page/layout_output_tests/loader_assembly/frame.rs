//! Give Page a distinct frame implementation while keeping the real
//! navigation, commit callbacks, rendering and task scheduling underneath.
use super::Calls;
use dom::{load_event_delay_count::LoadEventDelayLease, DOM};
use loader::{
    document_loader::{DocumentLoadBudget, DocumentLoaderNavigationState, InitialScrollState},
    network::{URLRequest, URLWakeCallback},
    FrameLoaderQuery, IFrameLoaderEngine, ImageDownloadId, LoaderDocumentLifecycleState,
    LoaderDocumentOwners, LoaderResourceCompletionScope, LocalFrameClient, ModuleTaskClient,
    ProvisionalNavigation,
};
use navigation_history::{FrameLoadType, HistoryItemSnapshot};
use std::{io, rc::Rc};

pub(super) struct Frame {
    inner: crate::FrameLoaderEngine,
    pub calls: Rc<Calls>,
}

impl Frame {
    pub(super) fn new(observer: Rc<super::ObservedLoader>) -> Rc<Self> {
        let calls = Rc::new(Calls::default());
        let frame = Rc::new(Self {
            inner: crate::FrameLoaderEngine::default(),
            calls: calls.clone(),
        });
        *calls.frame.borrow_mut() = Rc::downgrade(&frame);
        observer.frames.borrow_mut().push(calls);
        frame
    }
}

impl IFrameLoaderEngine for Frame {
    fn Init(
        &self,
        fetcher: Rc<dyn crate::IResourceFetchEngine>,
        owner: Rc<std::cell::RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> io::Result<()> {
        let document = super::document::ObservedDocument {
            inner: crate::document_loader_with_parser(
                fetcher,
                Rc::new(super::document::ObservedSelection::new(self.calls.clone())),
            ),
            calls: self.calls.clone(),
        };
        let engine = super::ObservedEngine {
            inner: crate::loader_engine_with_document(Box::new(document)),
            calls: self.calls.clone(),
        };
        self.inner.InitWithEngine(Box::new(engine), owner, client)
    }
    fn AllowRequestForThisFrame(
        &self,
        origin: &dom::persistent_document::SecurityOrigin,
        url: &dom::document_base_url::DocumentURLValue,
        public_urls: &dom::public_url_manager::PublicURLManager,
        origin_csp: &dyn weborigin::content_security_policy::CSPRequestPolicy,
        owner_sandbox: weborigin::security::SandboxFlags,
    ) -> bool {
        self.calls.admissions.set(self.calls.admissions.get() + 1);
        self.inner.AllowRequestForThisFrame(origin, url, public_urls, origin_csp, owner_sandbox)
    }
    fn InitializeLocalFrameDocument(
        &self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        self.calls.frame_inits.set(self.calls.frame_inits.get() + 1);
        self.inner.InitializeLocalFrameDocument(policy)
    }
    fn Client(&self) -> Rc<dyn LocalFrameClient> {
        self.inner.Client()
    }
    fn SetWakeCallback(&self, callback: URLWakeCallback) {
        self.inner.SetWakeCallback(callback)
    }
    fn EnableDiagnosticReadAhead(&self, scripting: bool) {
        self.inner.EnableDiagnosticReadAhead(scripting)
    }
    fn StartNavigation(&self, navigation: ProvisionalNavigation) {
        self.inner.StartNavigation(navigation)
    }
    fn CommitNavigation(&self, request: URLRequest, budget: DocumentLoadBudget) -> io::Result<()> {
        self.calls.commits.set(self.calls.commits.get() + 1);
        self.inner.CommitNavigation(request, budget)
    }
    fn CommitJavaScriptURL(
        &self,
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    ) -> io::Result<()> {
        self.inner
            .CommitJavaScriptURL(source, result, credentialless)
    }
    fn ParseSuppliedDocument(
        &self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.inner
            .ParseSuppliedDocument(source, chunk_size, token_budget)
    }
    fn AdoptDocument(&self) -> io::Result<()> {
        self.inner.AdoptDocument()
    }
    fn RunTaskTurn(&self, milliseconds: f64) -> io::Result<()> {
        self.inner.RunTaskTurn(milliseconds)
    }
    fn RegisterEmbeddedImage(&self) -> io::Result<u64> {
        self.inner.RegisterEmbeddedImage()
    }
    fn DownloadImage(
        &self,
        request: URLRequest,
        preferred_size: u32,
    ) -> io::Result<ImageDownloadId> {
        self.inner.DownloadImage(request, preferred_size)
    }
    fn BeginTaskTurn(&self, milliseconds: f64) {
        self.inner.BeginTaskTurn(milliseconds)
    }
    fn EndTaskTurn(&self) {
        self.inner.EndTaskTurn()
    }
    fn Advance(&self) -> io::Result<()> {
        self.inner.Advance()
    }
    fn RunScriptTaskTurn(
        &self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        self.inner.RunScriptTaskTurn(milliseconds, client)
    }
    fn StopAllLoaders(&self) {
        self.inner.StopAllLoaders()
    }
    fn DidBeginRendering(&self) {
        self.inner.DidBeginRendering()
    }
    fn BeginRenderingOpportunity(&self) -> LoaderResourceCompletionScope {
        self.inner.BeginRenderingOpportunity()
    }
    fn EndRenderingOpportunity(&self, scope: LoaderResourceCompletionScope) {
        self.inner.EndRenderingOpportunity(scope)
    }
    fn GetDocumentLoader(&self) -> Rc<DocumentLoaderNavigationState> {
        self.inner.GetDocumentLoader()
    }
    fn InitialScrollState(&self) -> Rc<InitialScrollState> {
        self.inner.InitialScrollState()
    }
    fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.inner.LifecycleState()
    }
    fn DocumentOwners(&self) -> LoaderDocumentOwners {
        self.inner.DocumentOwners()
    }
    fn IsLoading(&self) -> bool {
        self.inner.IsLoading()
    }
    fn SetIsLoading(&self, loading: bool) {
        self.inner.SetIsLoading(loading)
    }
    fn HasProvisionalNavigation(&self) -> bool {
        self.inner.HasProvisionalNavigation()
    }
    fn LoadType(&self) -> FrameLoadType {
        self.inner.LoadType()
    }
    fn Query(&self) -> FrameLoaderQuery<'_> {
        self.inner.Query()
    }
    fn HasResourceCompletionAllowance(&self) -> bool {
        self.inner.HasResourceCompletionAllowance()
    }
    fn SetParentLoadEventDelay(&self, delay: Option<LoadEventDelayLease>) {
        self.inner.SetParentLoadEventDelay(delay)
    }
    fn HasParentLoadEventDelay(&self) -> bool {
        self.inner.HasParentLoadEventDelay()
    }
    fn TakeParentLoadEventDelay(&self) -> Option<LoadEventDelayLease> {
        self.inner.TakeParentLoadEventDelay()
    }
    fn CommitSameDocumentHistoryTraversal(&self, dom: &mut DOM, item: &HistoryItemSnapshot) {
        self.inner.CommitSameDocumentHistoryTraversal(dom, item)
    }
}
