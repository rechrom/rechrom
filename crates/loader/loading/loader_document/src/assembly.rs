//! The selected document loader persists across frame navigations. Only the
//! current document owns its response stream, decoder and resident parser.
//! Blink document_loader.cc:1694-1712, 2018-2060, 2189-2215, 3439-3528.
use crate::DocumentLoader;
use dom::{document_policy::DocumentPolicyFeatureState, Document};
use html_parser::{
    document_parser::{DocumentParser, IDocumentParserEngine},
    HTMLParserHost,
};
use loader_document_base::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoaderNavigationState, DocumentLoaderStatus,
    DocumentParserDriver, IDocumentLoaderEngine, StaticDocumentCommit,
};
use loader_fetch::IResourceFetchEngine;
use loader_network::{URLRequest, URLResponseHead, URLWakeCallback};
use std::{io, rc::Rc};

pub fn default_document_loader_engine(
    resources: Rc<dyn IResourceFetchEngine>,
) -> Box<dyn IDocumentLoaderEngine> {
    Box::new(DocumentLoader::WithResourceEngine(resources))
}

/// Keep the selected parser engine for this frame. A committed document
/// gets its own parser after headers, origin and document policy are known.
pub fn document_loader_with_parser(
    resources: Rc<dyn IResourceFetchEngine>,
    parser: Rc<dyn IDocumentParserEngine>,
) -> Box<dyn IDocumentLoaderEngine> {
    Box::new(DocumentLoader::WithParserEngine(resources, parser))
}

impl DocumentParserDriver for DocumentLoader {
    fn Status(&self) -> DocumentLoaderStatus {
        self.Status()
    }
    fn ForcesSynchronousParsing(&self) -> bool {
        self.ForcesSynchronousParsing()
    }
    fn EnablePreloadScanning(&mut self, scripting: bool) {
        self.EnablePreloadScanning(scripting)
    }
    fn BeginParsing(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
    ) -> io::Result<()> {
        self.BeginParsing(document, host)
    }
    fn Append(&mut self, text: &str) -> io::Result<()> {
        self.Append(text)
    }
    fn FinishInput(&mut self) -> io::Result<()> {
        self.FinishInput()
    }
    fn Pump(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress> {
        self.Pump(document, host, budget)
    }
    fn RunParserTask(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        task: &mut dyn FnMut(&mut DocumentParser<'_, '_>) -> io::Result<()>,
    ) -> io::Result<()> {
        DocumentLoader::RunParserTask(self, document, host, task)
    }
}

impl IDocumentLoaderEngine for DocumentLoader {
    fn Resources(&self) -> Rc<dyn IResourceFetchEngine> {
        self.Resources()
    }
    fn NavigationState(&self) -> Rc<DocumentLoaderNavigationState> {
        self.NavigationState()
    }
    fn InitializeLocalFrameDocument(
        &mut self,
        document: &mut Document,
        policy: Rc<DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        self.InitializeLocalFrameDocument(document, policy)
    }
    fn ReplaceForNavigation(&mut self, resources: Rc<dyn IResourceFetchEngine>) {
        *self = Self::WithParserEngine(resources, self.parser_engine.clone());
    }
    fn ReplaceForStaticCommit(
        &mut self,
        resources: Rc<dyn IResourceFetchEngine>,
        commit: &StaticDocumentCommit,
    ) {
        *self = Self::WithStaticResponse(resources, self.parser_engine.clone(), commit);
    }
    fn BindRequiredDocumentPolicy(&mut self, policy: Rc<DocumentPolicyFeatureState>) {
        self.BindRequiredDocumentPolicy(policy)
    }
    fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.EnableDiagnosticReadAhead(scripting)
    }
    fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.SetWakeCallback(callback)
    }
    fn StartLoadingAbout(&mut self, request: &URLRequest, source: String) -> io::Result<()> {
        self.StartLoadingAbout(request, source)
    }
    fn StartLoading(&mut self, request: &URLRequest) -> io::Result<()> {
        self.StartLoading(request)
    }
    fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.PollResponse()
    }
    fn BodyProgress(&self) -> f64 {
        self.BodyProgress()
    }
    fn IsWaitingForParserBlockingScript(&self) -> bool {
        self.IsWaitingForParserBlockingScript()
    }
    fn StopLoading(&mut self) {
        self.StopLoading()
    }
}
