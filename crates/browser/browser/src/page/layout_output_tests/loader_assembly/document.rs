//! Observe below the normal commit loop, including the parser borrowed by
//! the script host. Failing the first request here must reach Page.
use super::Calls;
use dom::{document_policy::DocumentPolicyFeatureState, Document};
use html_parser::{
    document_parser::{
        DocumentParser, DocumentParserEngine, HTMLParserEngine, IDocumentParserEngine,
        IHTMLParserEngine, ScriptableDocumentParser, SelectedParser, XMLParserEngine,
    },
    html_parser::ParserSynchronizationPolicy,
    HTMLParserHost,
};
use loader::document_loader::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoaderNavigationState, DocumentLoaderStatus,
    StaticDocumentCommit,
};
use loader::{
    fetch::IResourceFetchEngine,
    network::{URLRequest, URLResponseHead, URLWakeCallback},
    DocumentParserDriver, IDocumentLoaderEngine,
};
use std::{io, rc::Rc};

pub(super) struct ObservedSelection {
    inner: DocumentParserEngine,
    calls: Rc<Calls>,
}

impl ObservedSelection {
    pub(super) fn new(calls: Rc<Calls>) -> Self {
        Self {
            inner: DocumentParserEngine::new(
                Box::new(ObservedParser(calls.clone())),
                Box::new(XMLParserEngine),
            ),
            calls,
        }
    }
}

impl IDocumentParserEngine for ObservedSelection {
    fn SelectParser(&self, mime: &str) -> io::Result<SelectedParser<'_>> {
        self.calls.selections.borrow_mut().push(mime.to_owned());
        if self.calls.reject_selection.replace(false) {
            return Err(io::Error::other("rejected parser selection"));
        }
        self.inner.SelectParser(mime)
    }
}

struct ObservedParser(Rc<Calls>);

impl IHTMLParserEngine for ObservedParser {
    fn CreateParser(
        &self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        policy: ParserSynchronizationPolicy,
    ) -> io::Result<Box<dyn ScriptableDocumentParser>> {
        self.0.parsers.borrow_mut().push(document.RootHandle());
        if self.0.reject_parser.replace(false) {
            return Err(io::Error::other("rejected parser"));
        }
        HTMLParserEngine.CreateParser(document, host, policy)
    }
}

pub(super) struct ObservedDocument {
    pub inner: Box<dyn IDocumentLoaderEngine>,
    pub calls: Rc<Calls>,
}

impl Drop for ObservedDocument {
    fn drop(&mut self) {
        self.calls.document_dropped.set(true);
    }
}

impl DocumentParserDriver for ObservedDocument {
    fn Status(&self) -> DocumentLoaderStatus {
        self.inner.Status()
    }
    fn ForcesSynchronousParsing(&self) -> bool {
        self.inner.ForcesSynchronousParsing()
    }
    fn EnablePreloadScanning(&mut self, scripting: bool) {
        self.inner.EnablePreloadScanning(scripting)
    }
    fn BeginParsing(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
    ) -> io::Result<()> {
        self.inner.BeginParsing(document, host)
    }
    fn Append(&mut self, text: &str) -> io::Result<()> {
        self.inner.Append(text)
    }
    fn FinishInput(&mut self) -> io::Result<()> {
        self.inner.FinishInput()
    }
    fn Pump(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress> {
        self.calls.pumps.set(self.calls.pumps.get() + 1);
        self.inner.Pump(document, host, budget)
    }
    fn RunParserTask(
        &mut self,
        document: &mut Document,
        task: &mut dyn FnMut(&mut DocumentParser<'_, '_>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.inner.RunParserTask(document, task)
    }
}

impl IDocumentLoaderEngine for ObservedDocument {
    fn Resources(&self) -> Rc<dyn IResourceFetchEngine> {
        self.inner.Resources()
    }
    fn NavigationState(&self) -> Rc<DocumentLoaderNavigationState> {
        self.inner.NavigationState()
    }
    fn InitializeLocalFrameDocument(
        &mut self,
        document: &mut Document,
        policy: Rc<DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        self.inner.InitializeLocalFrameDocument(document, policy)?;
        self.calls.initialized.set(self.calls.initialized.get() + 1);
        Ok(())
    }
    fn ReplaceForNavigation(&mut self, resources: Rc<dyn IResourceFetchEngine>) {
        let previous = self.NavigationState();
        let previous_resources = self.Resources();
        self.inner.ReplaceForNavigation(resources.clone());
        assert!(!Rc::ptr_eq(&previous, &self.NavigationState()));
        assert!(!Rc::ptr_eq(&previous_resources, &resources));
        assert!(Rc::ptr_eq(&resources, &self.Resources()));
        self.calls
            .replacements
            .set(self.calls.replacements.get() + 1);
    }
    fn ReplaceForStaticCommit(
        &mut self,
        resources: Rc<dyn IResourceFetchEngine>,
        commit: &StaticDocumentCommit,
    ) {
        self.inner.ReplaceForStaticCommit(resources, commit)
    }
    fn BindRequiredDocumentPolicy(&mut self, policy: Rc<DocumentPolicyFeatureState>) {
        self.inner.BindRequiredDocumentPolicy(policy)
    }
    fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.inner.EnableDiagnosticReadAhead(scripting)
    }
    fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.inner.SetWakeCallback(callback)
    }
    fn StartLoadingAbout(&mut self, request: &URLRequest, source: String) -> io::Result<()> {
        self.calls.about_bodies.borrow_mut().push(source.clone());
        self.inner.StartLoadingAbout(request, source)
    }
    fn StartLoading(&mut self, request: &URLRequest) -> io::Result<()> {
        self.calls.starts.set(self.calls.starts.get() + 1);
        if self.calls.reject_open.replace(false) {
            return Err(io::Error::other("rejected open"));
        }
        self.inner.StartLoading(request)
    }
    fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.inner.PollResponse()
    }
    fn BodyProgress(&self) -> f64 {
        self.inner.BodyProgress()
    }
    fn IsWaitingForParserBlockingScript(&self) -> bool {
        self.inner.IsWaitingForParserBlockingScript()
    }
    fn StopLoading(&mut self) {
        self.inner.StopLoading()
    }
}
