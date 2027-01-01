//! The embedding's per-frame navigation boundary and callbacks.
#![allow(non_snake_case)]

mod client;
mod navigation;
pub use client::LocalFrameClient;
pub use navigation::{ChildFrameDocumentRequest, ProvisionalFrameOwner, ProvisionalNavigation};

use dom::{load_event_delay_count::LoadEventDelayLease, DOM};
use document_state::{DocumentLoadBudget, DocumentLoaderNavigationState, InitialScrollState};
use loader_contracts::{
    FrameLoaderQueries, ImageDownloadId, LoaderDocumentLifecycleState, LoaderDocumentOwners,
    LoaderResourceCompletionScope, ModuleTaskClient,
};
use resources::IResourceFetchEngine;
use url_loader::{URLRequest, URLWakeCallback};
use navigation_history::{FrameLoadType, HistoryItemSnapshot};
use std::{
    cell::{Ref, RefCell},
    io,
    rc::Rc,
};

/// A Page can attach many frames. Every frame owns an exclusive loading
/// loop and binds exactly the DOM and client supplied by its LocalFrame.
// Kept: LocalFrame::Init attachment service, default impl in frame.
pub trait IFrameAttachmentEngine {
    fn attach(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> Rc<dyn IFrameLoaderEngine>;
}

/// Query is available outside a loader turn. While a parser script
/// executes the frame can still read the last published document owners.
pub type FrameLoaderQuery<'a> = Ref<'a, dyn FrameLoaderQueries>;

pub trait IFrameLoaderEngine: 'static {
    /// Check the owner's origin, CSP and sandbox before starting a child
    /// navigation. The parent frame supplies its own policy and URL store.
    fn AllowRequestForThisFrame(
        &self,
        origin: &dom::persistent_document::SecurityOrigin,
        url: &dom::document_base_url::DocumentURLValue,
        public_urls: &dom::public_url_manager::PublicURLManager,
        origin_csp: &dyn weborigin::content_security_policy::CSPRequestPolicy,
        owner_sandbox: weborigin::security::SandboxFlags,
    ) -> bool;
    fn InitializeLocalFrameDocument(
        &self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) -> io::Result<()>;
    fn Client(&self) -> Rc<dyn LocalFrameClient>;
    fn SetWakeCallback(&self, callback: URLWakeCallback);
    fn EnableDiagnosticReadAhead(&self, scripting: bool);
    fn StartNavigation(&self, navigation: ProvisionalNavigation);
    fn CommitNavigation(&self, request: URLRequest, budget: DocumentLoadBudget) -> io::Result<()>;
    fn CommitJavaScriptURL(
        &self,
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    ) -> io::Result<()>;
    fn ParseSuppliedDocument(
        &self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()>;
    fn AdoptDocument(&self) -> io::Result<()>;
    fn RunTaskTurn(&self, milliseconds: f64) -> io::Result<()>;
    fn RegisterEmbeddedImage(&self) -> io::Result<u64>;
    fn DownloadImage(
        &self,
        request: URLRequest,
        preferred_size: u32,
    ) -> io::Result<ImageDownloadId>;
    fn BeginTaskTurn(&self, milliseconds: f64);
    fn EndTaskTurn(&self);
    fn Advance(&self) -> io::Result<()>;
    fn RunScriptTaskTurn(
        &self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool>;
    fn StopAllLoaders(&self);
    fn DidBeginRendering(&self);
    fn BeginRenderingOpportunity(&self) -> LoaderResourceCompletionScope;
    fn EndRenderingOpportunity(&self, scope: LoaderResourceCompletionScope);
    fn GetDocumentLoader(&self) -> Rc<DocumentLoaderNavigationState>;
    fn InitialScrollState(&self) -> Rc<InitialScrollState>;
    fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState>;
    fn DocumentOwners(&self) -> LoaderDocumentOwners;
    fn IsLoading(&self) -> bool;
    fn SetIsLoading(&self, loading: bool);
    fn HasProvisionalNavigation(&self) -> bool;
    fn LoadType(&self) -> FrameLoadType;
    fn Query(&self) -> FrameLoaderQuery<'_>;
    fn HasResourceCompletionAllowance(&self) -> bool;
    fn SetParentLoadEventDelay(&self, delay: Option<LoadEventDelayLease>);
    fn HasParentLoadEventDelay(&self) -> bool;
    fn TakeParentLoadEventDelay(&self) -> Option<LoadEventDelayLease>;
    fn CommitSameDocumentHistoryTraversal(&self, dom: &mut DOM, item: &HistoryItemSnapshot);
}
