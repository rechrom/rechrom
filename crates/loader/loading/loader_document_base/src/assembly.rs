//! The live document service lent to the loading engine and its script host.
//! Blink document_loader.cc:1694–1712, 2018–2060, 2189–2215, 3439–3528.
use super::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoaderNavigationState, DocumentLoaderStatus,
    StaticDocumentCommit,
};
use dom::{document_policy::DocumentPolicyFeatureState, Document};
use html_parser::{document_parser::DocumentParser, HTMLParserHost};
use loader_fetch::IResourceFetchEngine;
use loader_network::{URLRequest, URLResponseHead, URLWakeCallback};
use std::{io, rc::Rc};

/// The parser side lent to ScriptHost. Script can feed supplied input and
/// run a synchronous parser task, but cannot replace the navigation.
// Kept: Blink DocumentLoader::CommitData and ScriptableDocumentParser.
pub trait DocumentParserDriver {
    fn Status(&self) -> DocumentLoaderStatus;
    fn ForcesSynchronousParsing(&self) -> bool;
    fn EnablePreloadScanning(&mut self, scripting: bool);
    fn BeginParsing(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
    ) -> io::Result<()>;
    fn Append(&mut self, text: &str) -> io::Result<()>;
    fn FinishInput(&mut self) -> io::Result<()>;
    fn Pump(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress>;
    /// Lend this document's resident parser exactly once on success. The
    /// parser may be paused, or at EOF with deferred script still pending.
    fn RunParserTask(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        task: &mut dyn FnMut(&mut DocumentParser<'_, '_>) -> io::Result<()>,
    ) -> io::Result<()>;
}

/// One selected implementation per loading engine. It starts with an idle
/// document and its fetch context. The parent orders detach, replacement,
/// policy, history transfer, commit and completion.
// Kept: FrameLoader's DocumentLoader, default implementation in loader_document.
pub trait IDocumentLoaderEngine: DocumentParserDriver + 'static {
    fn Resources(&self) -> Rc<dyn IResourceFetchEngine>;
    fn NavigationState(&self) -> Rc<DocumentLoaderNavigationState>;
    fn InitializeLocalFrameDocument(
        &mut self,
        document: &mut Document,
        policy: Rc<DocumentPolicyFeatureState>,
    ) -> io::Result<()>;
    /// After StopLoading, retire the old document state and install a fresh
    /// idle load. Previously published navigation handles remain valid.
    fn ReplaceForNavigation(&mut self, resources: Rc<dyn IResourceFetchEngine>);
    /// Install the commit's navigation identity and static body, with no
    /// network request (frame_loader.cc:1508-1544).
    fn ReplaceForStaticCommit(
        &mut self,
        resources: Rc<dyn IResourceFetchEngine>,
        commit: &StaticDocumentCommit,
    );
    fn BindRequiredDocumentPolicy(&mut self, policy: Rc<DocumentPolicyFeatureState>);
    fn EnableDiagnosticReadAhead(&mut self, scripting: bool);
    fn SetWakeCallback(&mut self, callback: URLWakeCallback);
    /// Admit the request and prepare the local HTML response. Like a
    /// transport response it is ready for BeginParsing at commit.
    fn StartLoadingAbout(&mut self, request: &URLRequest, source: String) -> io::Result<()>;
    fn StartLoading(&mut self, request: &URLRequest) -> io::Result<()>;
    fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>>;
    fn BodyProgress(&self) -> f64;
    fn IsWaitingForParserBlockingScript(&self) -> bool;
    fn StopLoading(&mut self);
}
