//! Keep the host's own script and resource clients. Identify the pipeline
//! returned at commit, then observe which one the loader actually drives.
use super::Calls;
use dom::DOM;
use loader::{
    document_loader::{DocumentLoadBudget, DocumentLoadProgress},
    fetch::IResourceFetchEngine,
    DocumentParserDriver, LoaderDocumentPipeline, LoaderParserServices, ParserServices,
    ScriptExecutor, ScriptHost,
};
use std::{cell::RefCell, io, rc::Rc};

pub(super) struct Services {
    pub inner: ParserServices,
    pub resources: Rc<dyn IResourceFetchEngine>,
    pub calls: Rc<Calls>,
}

impl LoaderParserServices for Services {
    fn ScriptExecutor(&self) -> Option<ScriptExecutor> {
        self.inner.ScriptExecutor()
    }

    fn CreateDocumentPipeline(
        self: Box<Self>,
        document: Rc<RefCell<DOM>>,
        resources: Rc<dyn IResourceFetchEngine>,
        url: &str,
    ) -> io::Result<Box<dyn LoaderDocumentPipeline>> {
        assert!(Rc::ptr_eq(&self.resources, &resources));
        let inner = self
            .inner
            .CreateDocumentPipeline(document, resources, url)?;
        let id = self.calls.pipelines.get() + 1;
        self.calls.pipelines.set(id);
        Ok(Box::new(Pipeline {
            inner,
            id,
            calls: self.calls,
        }))
    }
}

struct Pipeline {
    inner: Box<dyn LoaderDocumentPipeline>,
    id: usize,
    calls: Rc<Calls>,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let count = &self.calls.pipeline_drops;
        count.set(count.get() + 1);
    }
}

impl LoaderDocumentPipeline for Pipeline {
    fn RunsScripts(&self) -> bool {
        self.inner.RunsScripts()
    }
    fn BeginDocument(&mut self, loader: &mut dyn DocumentParserDriver) -> io::Result<()> {
        if self.calls.reject_pipeline.replace(false) {
            return Err(io::Error::other("rejected pipeline"));
        }
        self.inner.BeginDocument(loader)
    }
    fn BeginTaskTurn(&mut self, nonblocking: bool) {
        self.inner.BeginTaskTurn(nonblocking)
    }
    fn HasTaskBudget(&self) -> bool {
        self.inner.HasTaskBudget()
    }
    fn ConsumeTaskBudget(&mut self) {
        self.inner.ConsumeTaskBudget()
    }
    fn PumpModuleScripts(&mut self, limit: usize) -> io::Result<usize> {
        assert!(self.inner.RunsScripts());
        self.calls.script_turns.set(self.calls.script_turns.get() + 1);
        self.inner.PumpModuleScripts(limit)
    }
    fn HasPendingDynamicScripts(&self) -> bool {
        self.inner.HasPendingDynamicScripts()
    }
    fn StopModuleLoading(&self) {
        self.inner.StopModuleLoading()
    }
    fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.inner.HasPendingRenderBlockingStyleSheets()
    }
    fn DidBeginRendering(&self) {
        self.inner.DidBeginRendering()
    }
}

impl ScriptHost for Pipeline {
    fn PumpDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress> {
        let mut ids = self.calls.pumped.borrow_mut();
        if ids.last() != Some(&self.id) {
            ids.push(self.id);
        }
        drop(ids);
        self.inner.PumpDocument(loader, budget)
    }
    fn PollDocumentCompletion(&mut self) -> io::Result<bool> {
        self.inner.PollDocumentCompletion()
    }
    fn ParseSuppliedDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.inner
            .ParseSuppliedDocument(loader, source, chunk_size, token_budget)
    }
    fn DispatchLoadEvent(&mut self) {
        self.inner.DispatchLoadEvent()
    }
}
