//! Assemble the loading workflow over an installed document loader.
use super::*;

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
