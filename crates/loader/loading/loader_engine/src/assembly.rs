//! Loading and read-only queries over the same document owners.
use super::*;

/// Shared status view for the duration of one loader read.
pub trait FrameLoaderQueries: 'static {
    fn DocumentOwners(&self) -> LoaderDocumentOwners;
    fn HasResourceCompletionAllowance(&self) -> bool;
    fn IsLoading(&self) -> bool;
    fn Status(&self) -> LoaderStatus;
    fn BodyProgress(&self) -> f64;
    fn LoaderStatus(&self) -> DocumentLoaderStatus;
    fn HasCommittedDocument(&self) -> bool;
    /// Document::CheckCompleted after a JavaScript URL task. The initial
    /// empty Document has no live parser pipeline to advance.
    fn InitialDocumentNeedsLoadEvent(&self) -> bool;
    fn LoadingFailure(&self) -> Option<&str>;
    fn CurrentURL(&self) -> &str;
    fn ImageDownloadResult(&self, id: &crate::ImageDownloadId) -> crate::ImageDownloadResult;
    fn Resources(&self) -> Rc<dyn IResourceFetchEngine>;
    fn HasPendingRenderBlockingStyleSheets(&self) -> bool;
}

/// The document-loading side of FrameLoader. While Update runs script, the
/// frame can still read the last published owners without borrowing this
/// engine. Only Apply can replace those owners.
// Kept: FrameLoader's document loading service, default impl in loader_engine.
pub trait ILoaderEngine: 'static {
    fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>>;
    fn Update(&mut self, update: LoaderUpdate<'_>) -> io::Result<Vec<LoaderEffect>>;
    fn Query(&self) -> &dyn FrameLoaderQueries;
    fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope;
    fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope);
    /// Advance the module graph at most once, only for a script-enabled pipeline
    /// with budget remaining in this turn.
    fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool>;
}

/// Retain the ordinary commit, resource and completion protocol with a
/// caller-selected document engine. Its first fetch context is authoritative.
pub fn loader_engine_with_document(
    document: Box<dyn IDocumentLoaderEngine>,
) -> Box<dyn ILoaderEngine> {
    Box::new(LoaderEngine::new(document, None))
}

impl ILoaderEngine for LoaderEngine {
    fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        LoaderEngine::Apply(self, mutation)
    }

    fn Update(&mut self, update: LoaderUpdate<'_>) -> io::Result<Vec<LoaderEffect>> {
        LoaderEngine::Update(self, update)
    }

    fn Query(&self) -> &dyn FrameLoaderQueries {
        self
    }

    fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope {
        LoaderEngine::BeginRenderingOpportunity(self)
    }

    fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope) {
        LoaderEngine::EndRenderingOpportunity(self, scope)
    }

    fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        LoaderEngine::RunScriptTaskTurn(self, milliseconds, client)
    }
}
