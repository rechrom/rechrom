//! Per-frame loading state. The frame routes replies and manages reentrant
//! client calls. Its selected engine retains one navigation at a time.
use super::*;
use crate::{default_document_loader_engine, IDocumentLoaderEngine, LoaderEngine};

/// The document-loading side of FrameLoader. While Update runs script, the
/// frame can still read the last published owners without borrowing this
/// engine. Only Apply can replace those owners.
// Kept: FrameLoader's document loading service, default impl in loader.
pub trait ILoaderEngine: 'static {
    fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>>;
    fn Update(
        &mut self,
        host: &mut dyn ScriptHost,
        update: LoaderUpdate<'_>,
    ) -> io::Result<Vec<LoaderEffect>>;
    fn Query(&self) -> &dyn FrameLoaderQueries;
    fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope;
    fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope);
    /// Run the borrowed pump at most once, only for a script-enabled pipeline
    /// with budget remaining in this turn.
    fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        pump: &mut dyn FnMut(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
    ) -> io::Result<bool>;
}

/// The same instance used by FrameLoader::Init, available to decorators
/// without exposing the concrete navigation state to the browser.
pub fn default_loader_engine(fetcher: Rc<dyn IResourceFetchEngine>) -> Box<dyn ILoaderEngine> {
    loader_engine_with_document(default_document_loader_engine(fetcher))
}

/// Retain the ordinary commit, resource and completion protocol with a
/// caller-selected document engine. Its first fetch context is authoritative.
pub fn loader_engine_with_document(document: Box<dyn IDocumentLoaderEngine>) -> Box<dyn ILoaderEngine> {
    Box::new(LoaderEngine::new(document, None))
}

impl ILoaderEngine for LoaderEngine {
    fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        LoaderEngine::Apply(self, mutation)
    }

    fn Update(
        &mut self,
        host: &mut dyn ScriptHost,
        update: LoaderUpdate<'_>,
    ) -> io::Result<Vec<LoaderEffect>> {
        LoaderEngine::Update(self, host, update)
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
        pump: &mut dyn FnMut(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
    ) -> io::Result<bool> {
        LoaderEngine::RunScriptTaskTurn(self, milliseconds, pump)
    }
}
