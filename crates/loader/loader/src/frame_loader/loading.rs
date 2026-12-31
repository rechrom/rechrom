//! Per-frame navigation, task turns and loader observations. The caller
//! lends the main Window task client for a turn and retains no loader borrow.
use super::*;

impl IFrameLoaderEngine for FrameLoader {
    fn InitializeLocalFrameDocument(
        &self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        FrameLoader::InitializeLocalFrameDocument(self, policy)
    }

    #[inline]
    fn Client(&self) -> Rc<dyn LocalFrameClient> {
        FrameLoader::Client(self)
    }
    #[inline]
    fn SetWakeCallback(&self, callback: URLWakeCallback) {
        FrameLoader::SetWakeCallback(self, callback)
    }
    #[inline]
    fn EnableDiagnosticReadAhead(&self, scripting: bool) {
        FrameLoader::EnableDiagnosticReadAhead(self, scripting)
    }
    #[inline]
    fn StartNavigation(&self, navigation: ProvisionalNavigation) {
        FrameLoader::StartNavigation(self, navigation)
    }
    #[inline]
    fn CommitNavigation(&self, request: URLRequest, budget: DocumentLoadBudget) -> io::Result<()> {
        FrameLoader::CommitNavigation(self, request, budget)
    }
    #[inline]
    fn CommitJavaScriptURL(
        &self,
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    ) -> io::Result<()> {
        FrameLoader::CommitJavaScriptURL(self, source, result, credentialless)
    }
    #[inline]
    fn ParseSuppliedDocument(
        &self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        FrameLoader::ParseSuppliedDocument(self, source, chunk_size, token_budget)
    }
    #[inline]
    fn AdoptDocument(&self) -> io::Result<()> {
        FrameLoader::AdoptDocument(self)
    }
    #[inline]
    fn RunTaskTurn(&self, milliseconds: f64) -> io::Result<()> {
        FrameLoader::RunTaskTurn(self, milliseconds)
    }
    #[inline]
    fn RegisterEmbeddedImage(&self) -> io::Result<u64> {
        FrameLoader::RegisterEmbeddedImage(self)
    }
    #[inline]
    fn DownloadImage(
        &self,
        request: URLRequest,
        preferred_size: u32,
    ) -> io::Result<crate::ImageDownloadId> {
        FrameLoader::DownloadImage(self, request, preferred_size)
    }
    #[inline]
    fn BeginTaskTurn(&self, milliseconds: f64) {
        FrameLoader::BeginTaskTurn(self, milliseconds)
    }
    #[inline]
    fn EndTaskTurn(&self) {
        FrameLoader::EndTaskTurn(self)
    }
    #[inline]
    fn Advance(&self) -> io::Result<()> {
        FrameLoader::Advance(self)
    }
    #[inline]
    fn RunScriptTaskTurn(
        &self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        FrameLoader::RunScriptTaskTurn(self, milliseconds, client)
    }
    #[inline]
    fn StopAllLoaders(&self) {
        FrameLoader::StopAllLoaders(self)
    }
    #[inline]
    fn DidBeginRendering(&self) {
        FrameLoader::DidBeginRendering(self)
    }
    #[inline]
    fn BeginRenderingOpportunity(&self) -> LoaderResourceCompletionScope {
        FrameLoader::BeginRenderingOpportunity(self)
    }
    #[inline]
    fn EndRenderingOpportunity(&self, scope: LoaderResourceCompletionScope) {
        FrameLoader::EndRenderingOpportunity(self, scope)
    }
    #[inline]
    fn GetDocumentLoader(&self) -> Rc<DocumentLoaderNavigationState> {
        FrameLoader::GetDocumentLoader(self)
    }
    #[inline]
    fn InitialScrollState(&self) -> Rc<InitialScrollState> {
        FrameLoader::InitialScrollState(self)
    }
    #[inline]
    fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        FrameLoader::LifecycleState(self)
    }
    #[inline]
    fn DocumentOwners(&self) -> LoaderDocumentOwners {
        FrameLoader::DocumentOwners(self)
    }
    #[inline]
    fn IsLoading(&self) -> bool {
        FrameLoader::IsLoading(self)
    }
    #[inline]
    fn SetIsLoading(&self, loading: bool) {
        FrameLoader::SetIsLoading(self, loading)
    }
    #[inline]
    fn HasProvisionalNavigation(&self) -> bool {
        FrameLoader::HasProvisionalNavigation(self)
    }
    #[inline]
    fn LoadType(&self) -> FrameLoadType {
        FrameLoader::LoadType(self)
    }
    #[inline]
    fn Query(&self) -> FrameLoaderQuery<'_> {
        FrameLoader::Query(self)
    }
    #[inline]
    fn HasResourceCompletionAllowance(&self) -> bool {
        FrameLoader::HasResourceCompletionAllowance(self)
    }
    #[inline]
    fn SetParentLoadEventDelay(&self, delay: Option<LoadEventDelayLease>) {
        FrameLoader::SetParentLoadEventDelay(self, delay)
    }
    #[inline]
    fn HasParentLoadEventDelay(&self) -> bool {
        FrameLoader::HasParentLoadEventDelay(self)
    }
    #[inline]
    fn TakeParentLoadEventDelay(&self) -> Option<LoadEventDelayLease> {
        FrameLoader::TakeParentLoadEventDelay(self)
    }
    #[inline]
    fn CommitSameDocumentHistoryTraversal(&self, dom: &mut DOM, item: &HistoryItemSnapshot) {
        FrameLoader::CommitSameDocumentHistoryTraversal(self, dom, item)
    }
}
