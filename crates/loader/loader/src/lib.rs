#![allow(non_snake_case)]

//! Per-frame navigation and loading orchestration.
//!
//! FrameLoader binds an `ILoaderEngine` for the life of each frame. The
//! default `LoaderEngine` owns the current document loader, URL, script
//! scheduling state and completion policy. See crates/loader/README.md.
//!
//! The Loader names no script, binding or style package. The document's
//! parser pipeline (HTMLParserScriptRunner / ScriptRunner and the parser's
//! resource host) is created by the services of the committed document.
//! The Loader owns it as an opaque `LoaderDocumentPipeline` and
//! decides when it is pumped, polled and completed.

pub mod document_loader;
mod fetch_context;
/// One FrameLoader per LocalFrame, talking up through its `LocalFrameClient`.
pub mod frame_loader;

/// platform/loader/fetch as the embedding and its resource clients name it:
/// ResourceFetcher, its resources, decode jobs and the XHR transport.
pub mod fetch {
    pub use crate::fetch_context::{
        DocumentRequestOrigin, FetchContext, FetchClientSettings, FrameFetchSecurity,
        FrameFetchSecurityForChildFrame, RawResourceFetchOptions,
    };
    pub use loader_fetch::{
        decode, default_resource_fetch_engine, resource_fetch_engine_with_transport, xhr_transport,
        IResourceFetchEngine, ResourceFetchContext,
        AwaitResource, DecodedImageResource, DecodedVideoFrame,
        FetcherTaskRunner, ImageDownloads, RawResource, RawResourceObserver, RegisterEmbeddedImage,
        RequireResponse, ResourceCancellationClient, ResourceFetcher, ResourceLoadEventPolicy,
        ResourceLoader, ResourceLoadStatus, ResourceMemoryDiagnostics,
        ResourceTimingContext, ResourceTimingInfo, TextTrackResource, TextTrackResourceClient,
    };
}

/// services/network and net as the embedding names them: URL requests and
/// loaders, fetch security policy, content disposition and the cookie store
/// (net/cookies, RestrictedCookieManager).
pub mod network {
    pub use loader_network::http_transport::{HTTPTransport, NetworkTransport};
    pub use loader_network::websocket::WebSocketTransport;
    pub use loader_network::{
        cookies, cors, fetch_policy, net_filename, websocket, DecodeStaticDataURL, DefaultURLLoader,
        DefaultURLLoaderOptions,
        FetchCredentialsMode, FetchKeepaliveMetricsSnapshot, FetchMode, FetchOrigin,
        FetchRedirectMode, NetworkFetchOptions, RedirectInfo, ReferrerPolicy, RequestDefer,
        RequestDestination,
        ResourceLoadPriority, ScriptType, URLLoadEvent, URLLoadOperation, URLLoader, URLRequest,
        URLResponse, URLResponseHead, URLStreamOperation, URLWakeCallback, PRODUCT_MAJOR_VERSION,
        PRODUCT_VERSION,
    };
}
mod frame_navigation;
mod navigation_document;
mod static_document_commit;
pub use frame_navigation::{
    ChildFrameNavigation, HistoryItemRequest, HistoryReferrerPolicy, LoaderReferrerPolicy,
    RestoreChildFrameNavigation, RestoreHistoryRequest,
};
pub use navigation_document::{
    ChildFrameOwner, ChildNavigationDocumentInputs, CreateChildFrameDocument, CreateNavigationDocument,
    FrameCredentialless, NavigationDocument,
};
pub use frame_loader::{
    default_loader_engine, loader_engine_with_document, DecodeJavaScriptURL, FrameLoader, FrameLoaderQuery, FrameLoaderQueries,
    IFrameLoaderEngine, ILoaderEngine, LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use static_document_commit::{LoaderCommitReason, LoaderDocumentOwners};

pub use document_loader::{
    default_document_loader_engine, document_loader_with_parser, DocumentParserDriver,
    IDocumentLoaderEngine,
};
use crate::document_loader::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoaderStatus,
};
use dom::DOM;
use loader_fetch::IResourceFetchEngine;
pub use loader_fetch::{ImageDownloadId, ImageDownloadResult};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};
use loader_network::{URLRequest, URLResponseHead, URLWakeCallback};

/// Stable services supplied by the embedding document. The Loader keeps the
/// document owner (the parser builds into it, load completion reads it) and
/// consumes `parser` exactly once to create its pipeline.
pub struct LoaderDocumentServices {
    pub document: Rc<RefCell<DOM>>,
    /// The host's per-document parser services (resource clients, script
    /// bindings, the render-blocking media evaluator). Opaque to the Loader.
    pub parser: ParserServices,
}

/// The embedding installed a replacement Document/Window. Its scheduler must
/// retain the executor selected by that same Window transition.
pub struct LoaderDocumentWindowInstallation {
    pub script_executor: Option<ScriptExecutor>,
}

/// The script executor the committed Window selected (opaque to the Loader).
pub trait LoaderScriptExecutor {
    /// A reused global can leave an old Window record alive after replacement.
    fn IsCurrent(&self) -> bool;
    /// Route module compilation completions to the navigation's wake
    /// callback (the executor outlives any one pipeline).
    fn SetModuleCompilationWake(&self, wake: Option<URLWakeCallback>);
}
/// The frame retains its Window. Neither the Loader nor the script pipeline
/// may extend its lifetime through this connection.
pub type ScriptExecutor = std::rc::Weak<dyn LoaderScriptExecutor>;

/// Per-document services assemble the pipeline for their own Window, or
/// a scriptless parser. No concrete service, Window or scheduler crosses.
pub trait LoaderParserServices {
    fn ScriptExecutor(&self) -> Option<ScriptExecutor>;
    fn CreateDocumentPipeline(
        self: Box<Self>,
        document: Rc<RefCell<DOM>>,
        resources: Rc<dyn IResourceFetchEngine>,
        url: &str,
    ) -> io::Result<Box<dyn LoaderDocumentPipeline>>;
}
pub type ParserServices = Box<dyn LoaderParserServices>;

impl LoaderDocumentServices {
    // InitializeWindow precedes InstallNewDocument (document_loader.cc:
    // 3044–3045, 3179–3192). Two script-enabled Windows can still differ.
    fn ValidateWindow(&self, installed: Option<&ScriptExecutor>) -> io::Result<()> {
        match (installed, self.parser.ScriptExecutor()) {
            (None, None) => Ok(()),
            (Some(window), Some(parser))
                if window.ptr_eq(&parser) && window.upgrade().is_some_and(|w| w.IsCurrent()) =>
            {
                Ok(())
            }
            _ => Err(io::Error::other(
                "parser services must belong to the installed Window",
            )),
        }
    }
}

/// The main Window's task queue around a module step. The loader owns
/// admission and the pipeline owns its executor (script_runner.cc:206–272,
/// module_script_loader.cc:290–401). Child turns run the step directly.
pub trait ModuleTaskClient {
    fn FlushTasks(&self);
    fn PerformMicrotaskCheckpoint(&self);
}

/// The parsing pipeline for one opened document: HTMLDocumentParser's host
/// side (html_parser_script_runner.cc, core/script/script_runner.cc and the
/// parser's resource discovery). The parser services create it per
/// committed document; LoaderEngine retains it and drives it.
///
/// A script-disabled document has a pipeline without a script schedule: its
/// task budget is always available, it has no dynamic scripts and dispatches
/// no script-visible load event.
pub trait LoaderDocumentPipeline: ScriptHost {
    /// True when this pipeline runs the document's script schedule.
    fn RunsScripts(&self) -> bool;
    /// DocumentLoader::CommitData → HTMLDocumentParser creation.
    fn BeginDocument(&mut self, loader: &mut dyn DocumentParserDriver) -> io::Result<()>;
    fn BeginTaskTurn(&mut self, nonblocking: bool);
    fn HasTaskBudget(&self) -> bool;
    fn ConsumeTaskBudget(&mut self);
    /// Advance up to `limit` module steps in the committed Window's realm.
    fn PumpModuleScripts(&mut self, limit: usize) -> io::Result<usize>;
    fn HasPendingDynamicScripts(&self) -> bool;
    fn StopModuleLoading(&self);
    fn HasPendingRenderBlockingStyleSheets(&self) -> bool;
    fn DidBeginRendering(&self);
}

/// Synchronous part of the installed pipeline. The script side borrows
/// its client for one call. A parser-blocking script still runs mid-pump
/// (html_parser_script_runner.cc), before the parser sees later tokens.
pub trait ScriptHost {
    /// HTMLDocumentParser::PumpTokenizer, running parser-blocking scripts.
    fn PumpDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress>;
    /// After the parser finished: deferred scripts, DOMContentLoaded and the
    /// remaining parser-inserted sheets. True once parsing is complete.
    fn PollDocumentCompletion(&mut self) -> io::Result<bool>;
    /// Parse an embedding-supplied body to completion in one blocking turn.
    fn ParseSuppliedDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()>;
    fn FinishSuppliedStyleSheets(&mut self) -> io::Result<()>;
    /// Script-visible part of Document::ImplicitClose / LocalDOMWindow load:
    /// readystatechange and load dispatch for a script-enabled document.
    fn DispatchLoadEvent(&mut self);
}

/// The host's half of a document commit (document_loader.cc CommitNavigation
/// → InstallNewDocument). The Loader names what must happen; the host owns the
/// Page/Frame state that changes with the Document.
#[derive(Clone)]
pub struct LoaderCommitRequest {
    pub url: String,
    /// Create and install a new Document/Window (InitializeWindow and
    /// InstallNewDocument). False when the host already prepared it.
    pub initialize_document: bool,
    /// Select ordinary navigation, a supplied body or a static replacement.
    pub reason: LoaderCommitReason,
    pub resources: Rc<dyn IResourceFetchEngine>,
    pub owners: LoaderDocumentOwners,
    /// The Document the Loader created for this commit, with its Window
    /// decision. Present when `initialize_document` is set and the host bound
    /// its current Document (`LoaderMutation::BindDocument`).
    pub document: Option<Rc<NavigationDocument>>,
}

impl std::fmt::Debug for LoaderCommitRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoaderCommitRequest")
            .field("url", &self.url)
            .field("initialize_document", &self.initialize_document)
            .field("replacement", &self.reason.IsReplacement())
            .finish_non_exhaustive()
    }
}

impl PartialEq for LoaderCommitRequest {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
            && self.initialize_document == other.initialize_document
            && std::mem::discriminant(&self.reason) == std::mem::discriminant(&other.reason)
            && Rc::ptr_eq(&self.resources, &other.resources)
            && Rc::ptr_eq(&self.owners.navigation, &other.owners.navigation)
            && match (&self.document, &other.document) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
impl Eq for LoaderCommitRequest {}

/// The host's reply to `LoaderEffect::CommitNavigation`.
pub struct LoaderCommittedDocument {
    /// Present when the host installed a new Window; it selects the script
    /// executor the parser schedules against.
    pub installation: Option<LoaderDocumentWindowInstallation>,
    pub services: LoaderDocumentServices,
}

/// The host's reply to `LoaderEffect::UpdateDocumentResources`: how many
/// completions it delivered and the load-blocking facts it owns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoaderResourceReport {
    pub completed: usize,
    pub pending_image_events: bool,
    pub pending_load_blocking_images: bool,
}

pub enum LoaderMutation {
    /// WebContents::DownloadImage -> ImageDownloaderImpl::DownloadImage
    /// (modules/image_downloader/image_downloader_impl.cc:181-230).
    DownloadImage { request: URLRequest, preferred_size: u32 },
    /// TabIcon::SetData (tab_icon.cc:157-181) supplies a decoded image
    /// to the UI. Register it in the receiving document's resource namespace.
    RegisterEmbeddedImage,
    /// FrameLoader::StartNavigation → DocumentLoader::StartLoading.
    Open {
        request: URLRequest,
        budget: DocumentLoadBudget,
    },
    CommitURL(String),
    /// ScriptController::ExecuteJavaScriptURL, script_controller.cc:270–301.
    /// The Window has checked CSP and obtained a primitive string result.
    CommitJavaScriptURL {
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    },
    /// Reply to `LoaderEffect::CommitNavigation`.
    DocumentCommitted(LoaderCommittedDocument),
    /// Reply to `LoaderEffect::UpdateDocumentResources`.
    DocumentResourcesUpdated(LoaderResourceReport),
    /// The frame's current Document owner. The Loader creates the next
    /// Document from it at commit (blob registry, Window reuse).
    BindDocument(Rc<RefCell<DOM>>),
    /// FrameLoader::Init (frame_loader.cc:251-306), before a child is
    /// installed. No script, network request or load notification.
    InitializeLocalFrameDocument(Rc<dom::document_policy::DocumentPolicyFeatureState>),
    /// A child frame's owner facts (FrameLoader's `frame_->Owner()` and
    /// parent Document): the Loader creates the child's next Document from
    /// the parent and the owner policy at commit
    /// (DocumentLoader::InitializeWindow, SecurityContextInit for a child).
    BindFrameOwner(ChildFrameOwner),
    UpdateReadiness(LoaderReadiness),
    /// FrameLoader::StopAllLoaders.
    Stop,
    /// DocumentLoader::LoadFailed.
    Fail {
        kind: io::ErrorKind,
        message: String,
    },
    /// The container policy the frame owner requires
    /// (DocumentLoader::CalculateRequiredDocumentPolicy), applied before the
    /// response commit.
    BindRequiredDocumentPolicy(Rc<dom::document_policy::DocumentPolicyFeatureState>),
    /// Diagnostic read-ahead of the body (Rechrom tracing only).
    EnableDiagnosticReadAhead { scripting: bool },
    /// The task-runner wake the URL loaders and module compilation post to.
    SetWakeCallback(URLWakeCallback),
    /// FrameLoader::DetachDocumentLoader before a new navigation reuses the
    /// frame (keeps the previous history item).
    PrepareForDocumentNavigation,
    /// A document the embedding built without the network loader starts parsing.
    AdoptDocument,
    /// An embedding-supplied body: request the commit for the current URL.
    PrepareSuppliedDocument,
    /// Admit the request an embedding-supplied body answers.
    AdmitSuppliedDocumentRequest(URLRequest),
    /// A host task turn begins (`milliseconds` is its budget; 0 = one step).
    BeginTaskTurn { milliseconds: f64 },
    EndTaskTurn,
    /// Document::BeginLifecycleUpdatesIfRenderingReady: the first rendering
    /// opportunity was taken.
    DidBeginRendering,
}

/// The host-driven lifecycle steps: each may run script (a parser-blocking
/// `<script>` runs mid-parse), using the installed pipeline's `ScriptHost`.
pub enum LoaderUpdate<'a> {
    /// One bounded navigation turn: body, parser, resources, completion.
    Advance,
    /// Parse an embedding-supplied body to completion in one blocking turn.
    ParseSuppliedDocument { source: &'a str, chunk_size: usize, token_budget: usize },
    FinishSuppliedStyleSheets,
    FinishSuppliedLoad,
}

/// Where a bounded navigation turn stopped. The Loader suspends at the two
/// points where the host owns the work (document commit and resource
/// delivery) and resumes on the next `Advance` after the host replies.
enum AdvancePhase {
    Running,
    AwaitingCommit {
        url: String,
        /// The Document this commit creates, with its Window's
        /// credentialless state.
        created: Option<(Rc<RefCell<DOM>>, bool)>,
    },
    Committed { url: String, services: LoaderDocumentServices },
    AwaitingResources { parser_finished: bool },
    ResourcesReady { parser_finished: bool, report: LoaderResourceReport },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoaderReadiness {
    pub parser_finished: bool,
    pub resource_turn_available: bool,
    pub script_task_available: bool,
    pub dynamic_scripts_finished: bool,
    pub image_events_finished: bool,
    pub load_blocking_images_finished: bool,
    pub load_event_delay_finished: bool,
}

impl LoaderReadiness {
    fn IsComplete(self) -> bool {
        self.parser_finished
            && self.resource_turn_available
            && self.script_task_available
            && self.dynamic_scripts_finished
            && self.image_events_finished
            && self.load_blocking_images_finished
            && self.load_event_delay_finished
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderEffect {
    /// Opaque client identity. Only Query exposes the completed bitmap.
    ImageDownloadStarted(ImageDownloadId),
    EmbeddedImageRegistered(u64),
    LoadingStarted,
    URLCommitted(String),
    /// The host must commit the document, then reply with
    /// `LoaderMutation::DocumentCommitted` and call `Advance` again.
    CommitNavigation(LoaderCommitRequest),
    DocumentInstalled,
    DocumentBound,
    DocumentStarted,
    /// The host must deliver resource completions within `allowance`, then
    /// reply with `LoaderMutation::DocumentResourcesUpdated` and call
    /// `Advance` again.
    UpdateDocumentResources {
        allowance: usize,
        drain_render_blocking_styles: bool,
    },
    AwaitingCompletion,
    LoadFinished,
    Stopped,
    LoadFailed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderStatus {
    Idle,
    Loading,
    Parsing,
    WaitingForCompletion,
    Finished,
    Stopped,
    Failed(String),
}

/// The original open/load lifecycle state. Synchronous document consumers
/// retain an alias to this owner; they never infer completion from network IO.
#[derive(Default)]
pub struct LoaderDocumentLifecycleState {
    loading: Cell<bool>,
}
impl LoaderDocumentLifecycleState {
    pub fn IsLoading(&self) -> bool {
        self.loading.get()
    }
}

/// The engine keeps the sole writer. Old frame and Window aliases can
/// observe completion but cannot change the state of a new navigation.
#[derive(Default)]
pub struct LoaderDocumentLifecycle(Rc<LoaderDocumentLifecycleState>);

impl LoaderDocumentLifecycle {
    pub fn State(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.0.clone()
    }
    pub fn SetIsLoading(&mut self, loading: bool) {
        self.0.loading.set(loading);
    }
    pub fn IsLoading(&self) -> bool {
        self.0.IsLoading()
    }
}

/// One frame's selected engine. A navigation replaces the document loader,
/// resource context, lifecycle and parser pipeline together.
pub struct LoaderEngine {
    image_downloads: loader_fetch::ImageDownloads,
    resources: Rc<dyn IResourceFetchEngine>,
    loader: Box<dyn IDocumentLoaderEngine>,
    current_url: String,
    document_started: bool,
    document_initialized: bool,
    lifecycle: LoaderDocumentLifecycle,
    stopped: bool,
    failure: Option<String>,
    budget: DocumentLoadBudget,
    /// Built once by the committed document's parser services.
    pipeline: Option<Box<dyn LoaderDocumentPipeline>>,
    script_executor: Option<ScriptExecutor>,
    resource_completion_budget: Option<usize>,
    wake_callback: Option<URLWakeCallback>,
    diagnostic_read_ahead: Option<bool>,
    required_document_policy: Option<Rc<dom::document_policy::DocumentPolicyFeatureState>>,
    phase: AdvancePhase,
    /// The committed document's owner. The parser builds into it; load
    /// completion reads and writes its load state (Document::CheckCompleted).
    document: Option<Rc<RefCell<DOM>>>,
    /// The frame's current Document owner, bound by the host and replaced by
    /// the Document this Loader creates at each commit.
    current_document: Option<Rc<RefCell<DOM>>>,
    /// A child frame's owner facts; `None` for the outermost frame.
    frame_owner: Option<ChildFrameOwner>,
    /// The credentialless state of the current Document's Window, once this
    /// Loader committed one (ShouldReuseDOMWindow's anonymous match).
    current_window_credentialless: Option<bool>,
}

/// Opaque saved admission state while a rendering opportunity runs. Rendering
/// may resolve styles, but it must not admit unrelated network completions.
pub struct LoaderResourceCompletionScope(Option<usize>);

impl LoaderResourceCompletionScope {
    pub fn suspend(allowance: &mut Option<usize>) -> Self {
        Self(allowance.replace(0))
    }

    pub fn restore(self, allowance: &mut Option<usize>) {
        *allowance = self.0;
    }
}

impl LoaderEngine {
    pub(crate) fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.lifecycle.State()
    }
    pub(crate) fn NavigationState(&self) -> Rc<crate::document_loader::DocumentLoaderNavigationState> {
        self.loader.NavigationState()
    }
    pub(crate) fn InitialScrollState(&self) -> Rc<crate::document_loader::InitialScrollState> {
        self.loader.NavigationState().InitialScrollState()
    }
    pub fn new(
        loader: Box<dyn IDocumentLoaderEngine>,
        script_executor: Option<ScriptExecutor>,
    ) -> Self {
        let resources = loader.Resources();
        Self {
            image_downloads: Default::default(),
            loader,
            resources,
            current_url: String::new(),
            document_started: false,
            document_initialized: false,
            lifecycle: LoaderDocumentLifecycle::default(),
            stopped: false,
            failure: None,
            budget: DocumentLoadBudget::default(),
            pipeline: None,
            script_executor,
            resource_completion_budget: None,
            wake_callback: None,
            diagnostic_read_ahead: None,
            required_document_policy: None,
            phase: AdvancePhase::Running,
            document: None,
            current_document: None,
            frame_owner: None,
            current_window_credentialless: None,
        }
    }

    /// Container policy belongs to the Frame's actual DocumentLoader and is
    /// applied before the response/parser commit, including child navigations.
    pub(crate) fn BindRequiredDocumentPolicy(
        &mut self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) {
        self.required_document_policy = Some(policy.clone());
        self.loader.BindRequiredDocumentPolicy(policy);
    }

    pub(crate) fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.diagnostic_read_ahead = Some(scripting);
        self.loader.EnableDiagnosticReadAhead(scripting);
    }
    /// Every outside input to the load lifecycle (the Page's and Frame's
    /// navigation calls); each `LoaderMutation` names the Blink call it
    /// stands for.
    pub fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        match mutation {
            LoaderMutation::Open { request, budget } => Ok(vec![self.Open(request, budget)?]),
            LoaderMutation::CommitURL(url) => self.CommitURL(url),
            LoaderMutation::CommitJavaScriptURL { source, result, credentialless } => {
                Ok(vec![self.CommitJavaScriptURL(source, &result, credentialless)?])
            }
            LoaderMutation::Stop => Ok(vec![self.Stop()]),
            LoaderMutation::Fail { kind, message } => {
                Ok(vec![self.Fail(&io::Error::new(kind, message))])
            }
            LoaderMutation::BindRequiredDocumentPolicy(policy) => {
                self.BindRequiredDocumentPolicy(policy);
                Ok(Vec::new())
            }
            LoaderMutation::EnableDiagnosticReadAhead { scripting } => {
                self.EnableDiagnosticReadAhead(scripting);
                Ok(Vec::new())
            }
            LoaderMutation::SetWakeCallback(callback) => {
                self.SetWakeCallback(callback);
                Ok(Vec::new())
            }
            LoaderMutation::PrepareForDocumentNavigation => {
                self.PrepareForDocumentNavigation();
                Ok(Vec::new())
            }
            LoaderMutation::AdoptDocument => Ok(vec![self.AdoptDocument()?]),
            LoaderMutation::PrepareSuppliedDocument => self.PrepareSuppliedDocument(),
            LoaderMutation::AdmitSuppliedDocumentRequest(request) => {
                self.AdmitSuppliedDocumentRequest(&request)?;
                Ok(Vec::new())
            }
            LoaderMutation::BeginTaskTurn { milliseconds } => {
                self.BeginTaskTurn(milliseconds);
                Ok(Vec::new())
            }
            LoaderMutation::EndTaskTurn => {
                self.EndTaskTurn();
                Ok(Vec::new())
            }
            LoaderMutation::DidBeginRendering => {
                self.DidBeginRendering();
                Ok(Vec::new())
            }
            LoaderMutation::InitializeLocalFrameDocument(policy) => {
                let initial = self.current_document.as_ref()
                    .ok_or_else(|| io::Error::other("missing initial frame document"))?;
                self.loader.InitializeLocalFrameDocument(
                    initial.borrow_mut().GetDocumentMut(), policy,
                )?;
                Ok(Vec::new())
            }
            LoaderMutation::BindFrameOwner(owner) => {
                self.frame_owner = Some(owner);
                Ok(Vec::new())
            }
            other => Ok(vec![self.ApplyOne(other)?]),
        }
    }

    /// Load lifecycle steps that may synchronously run script.
    pub fn Update(
        &mut self,
        update: LoaderUpdate<'_>,
    ) -> io::Result<Vec<LoaderEffect>> {
        match update {
            LoaderUpdate::Advance => self.Advance(),
            LoaderUpdate::ParseSuppliedDocument { source, chunk_size, token_budget } => {
                Ok(vec![self.ParseSuppliedDocument(source, chunk_size, token_budget)?])
            }
            LoaderUpdate::FinishSuppliedStyleSheets => {
                self.FinishSuppliedStyleSheets()?;
                Ok(Vec::new())
            }
            LoaderUpdate::FinishSuppliedLoad => Ok(vec![self.FinishSuppliedLoad()]),
        }
    }

    fn ApplyOne(&mut self, mutation: LoaderMutation) -> io::Result<LoaderEffect> {
        match mutation {
            LoaderMutation::RegisterEmbeddedImage => {
                let id = loader_fetch::RegisterEmbeddedImage(self.resources.as_ref())?;
                Ok(LoaderEffect::EmbeddedImageRegistered(id))
            }
            LoaderMutation::DownloadImage { request, preferred_size } => {
                if !self.document_started || self.stopped || self.failure.is_some() {
                    return Err(io::Error::other("image download requires a live document"));
                }
                let id = self.image_downloads.Start(self.resources.as_ref(), request, preferred_size)?;
                Ok(LoaderEffect::ImageDownloadStarted(id))
            }
            LoaderMutation::Open { request, budget } => {
                if request.url.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Open URL is empty",
                    ));
                }
                if budget.body_bytes == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "input_chunk_size must be positive",
                    ));
                }
                if budget.parser_tokens == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "parser_token_budget must be positive",
                    ));
                }
                if self.document_started || self.loader.Status() != DocumentLoaderStatus::kIdle {
                    return Err(io::Error::other("Page already has a document"));
                }
                self.budget = budget;
                self.loader.StartLoading(&request)?;
                self.lifecycle.SetIsLoading(true);
                self.stopped = false;
                self.failure = None;
                Ok(LoaderEffect::LoadingStarted)
            }
            LoaderMutation::CommitURL(url) => {
                self.loader
                    .NavigationState()
                    .CommitNewDocumentInitiatorState();
                self.loader
                    .NavigationState()
                    .SetDocumentNavigationURL(url.clone());
                self.current_url = url;
                self.resources.Context().SetDocumentURL(self.current_url.clone());
                Ok(LoaderEffect::URLCommitted(self.current_url.clone()))
            }
            LoaderMutation::DocumentCommitted(committed) => {
                let AdvancePhase::AwaitingCommit { url, created } =
                    std::mem::replace(&mut self.phase, AdvancePhase::Running)
                else {
                    return Err(io::Error::other("no document commit is pending"));
                };
                if let Some((document, _)) = &created {
                    if !Rc::ptr_eq(document, &committed.services.document) {
                        return Err(io::Error::other("commit returned another document"));
                    }
                }
                let selected = match &committed.installation {
                    Some(installed) => installed.script_executor.as_ref(),
                    None => self.script_executor.as_ref(),
                };
                committed.services.ValidateWindow(selected)?;
                if let Some(installation) = committed.installation {
                    self.script_executor = installation.script_executor;
                    self.BindModuleWake();
                }
                self.document_initialized = true;
                self.document = Some(committed.services.document.clone());
                if let Some((created, credentialless)) = created {
                    self.current_document = Some(created);
                    self.current_window_credentialless = Some(credentialless);
                }
                self.phase = AdvancePhase::Committed {
                    url,
                    services: committed.services,
                };
                Ok(LoaderEffect::DocumentInstalled)
            }
            LoaderMutation::BindDocument(document) => {
                self.current_document = Some(document);
                Ok(LoaderEffect::DocumentBound)
            }
            LoaderMutation::DocumentResourcesUpdated(report) => {
                let AdvancePhase::AwaitingResources { parser_finished } = self.phase else {
                    return Err(io::Error::other("no resource update is pending"));
                };
                self.phase = AdvancePhase::ResourcesReady {
                    parser_finished,
                    report,
                };
                Ok(LoaderEffect::AwaitingCompletion)
            }
            LoaderMutation::UpdateReadiness(readiness) => {
                if self.lifecycle.IsLoading()
                    && self.document_started
                    && self.loader.Status() == DocumentLoaderStatus::kFinished
                    && readiness.IsComplete()
                {
                    self.lifecycle.SetIsLoading(false);
                    self.stopped = false;
                    Ok(LoaderEffect::LoadFinished)
                } else {
                    Ok(LoaderEffect::AwaitingCompletion)
                }
            }
            LoaderMutation::Stop => {
                self.image_downloads = Default::default();
                self.loader.StopLoading();
                self.lifecycle.SetIsLoading(false);
                self.stopped = true;
                Ok(LoaderEffect::Stopped)
            }
            LoaderMutation::Fail { kind, message } => {
                self.image_downloads = Default::default();
                if self.loader.Status() != DocumentLoaderStatus::kIdle {
                    self.loader.StopLoading();
                }
                self.lifecycle.SetIsLoading(false);
                self.stopped = false;
                self.failure = Some(message.clone());
                self.loader.NavigationState().SetSentDidFinishLoad();
                Ok(LoaderEffect::LoadFailed(
                    io::Error::new(kind, message).to_string(),
                ))
            }
            _ => unreachable!("LoaderEngine::Apply routes this input to its step"),
        }
    }

    pub(crate) fn Open(
        &mut self,
        request: URLRequest,
        budget: DocumentLoadBudget,
    ) -> io::Result<LoaderEffect> {
        if self.document_started || self.loader.Status() != DocumentLoaderStatus::kIdle {
            self.PrepareForDocumentNavigation();
        }
        self.ApplyOne(LoaderMutation::Open { request, budget })
    }

    /// LocalFrame keeps its initial empty Document's FetchContext while the
    /// provisional loader gets a distinct context. Cancellation of the old
    /// context therefore cannot cancel the incoming response itself.
    pub(crate) fn PrepareForDocumentNavigation(&mut self) {
        let previous = self.loader.NavigationState().CurrentHistoryItem();
        self.DetachDocumentLoader();
        let resources = self.resources.ForDocument(String::new());
        self.loader.ReplaceForNavigation(resources.clone());
        if let Some(scripting) = self.diagnostic_read_ahead {
            self.loader.EnableDiagnosticReadAhead(scripting);
        }
        if let Some(policy) = self.required_document_policy.clone() {
            self.loader.BindRequiredDocumentPolicy(policy);
        }
        self.loader
            .NavigationState()
            .SetPreviousDocumentHistoryItem(previous);
        self.ResetForDocument(resources);
    }

    /// Every new loader has separate cancellation, scheduling and completion
    /// state. Keep the frame's services and rebind the original wake callback.
    fn ResetForDocument(&mut self, resources: Rc<dyn IResourceFetchEngine>) {
        self.resources = resources;
        self.lifecycle = LoaderDocumentLifecycle::default();
        self.document_started = false;
        self.document_initialized = false;
        self.phase = AdvancePhase::Running;
        self.document = None;
        self.stopped = false;
        self.failure = None;
        if let Some(wake) = self.wake_callback.clone() {
            self.resources.SetWakeCallback(wake.clone());
            self.loader.SetWakeCallback(wake);
        }
    }

    pub(crate) fn Stop(&mut self) -> LoaderEffect {
        if let Some(pipeline) = &self.pipeline {
            pipeline.StopModuleLoading();
        }
        self.ApplyOne(LoaderMutation::Stop)
            .expect("stopping a navigation cannot fail")
    }

    /// Advance one bounded navigation turn. This is the only live-loading
    /// entry point needed by the host event loop after Open().
    ///
    /// A turn may stop at `LoaderEffect::CommitNavigation` or
    /// `LoaderEffect::UpdateDocumentResources`. The host does that work in the
    /// same task, replies with the matching `LoaderMutation`, and calls
    /// `Advance` again; the turn resumes where it stopped. On error the host
    /// records it with `Fail`.
    pub(crate) fn Advance(&mut self) -> io::Result<Vec<LoaderEffect>> {
        if !self.lifecycle.IsLoading() {
            return Ok(Vec::new());
        }
        let _trace = browser_tracing::span("loader", "LoaderEngine.Advance");
        self.AdvanceInternal()
    }

    /// Record a navigation failure. The returned `LoadFailed` effect is the
    /// host's cue to notify its client (LocalFrameClient::DispatchDidFail).
    pub(crate) fn Fail(&mut self, error: &io::Error) -> LoaderEffect {
        let message = error.to_string();
        self.phase = AdvancePhase::Running;
        let effect = self
            .ApplyOne(LoaderMutation::Fail {
                kind: error.kind(),
                message,
            })
            .expect("recording a navigation failure cannot fail");
        if let Some(pipeline) = &self.pipeline {
            pipeline.StopModuleLoading();
        }
        effect
    }

    fn AdvanceInternal(&mut self) -> io::Result<Vec<LoaderEffect>> {
        let mut effects = Vec::new();
        if matches!(
            self.phase,
            AdvancePhase::AwaitingCommit { .. } | AdvancePhase::AwaitingResources { .. }
        ) {
            return Err(io::Error::other(
                "LoaderEngine advanced before the host replied to its last effect",
            ));
        }
        if matches!(self.phase, AdvancePhase::Running)
            && self.loader.Status() == DocumentLoaderStatus::kLoading
        {
            let Some(response) = self.PollResponse()? else {
                return Ok(effects);
            };
            effects.extend(self.CommitURL(response.final_url.clone())?);
            return Ok(effects);
        }
        if matches!(self.phase, AdvancePhase::Committed { .. }) {
            self.InstallCommittedParserState()?;
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            pipeline.BeginTaskTurn(!self.loader.ForcesSynchronousParsing());
            pipeline.BeginDocument(&mut *self.loader)?;
            if !matches!(
                self.loader.Status(),
                DocumentLoaderStatus::kParsing | DocumentLoaderStatus::kFinished
            ) {
                return Err(io::Error::other("document commit did not start the parser"));
            }
            self.document_started = true;
            effects.push(LoaderEffect::DocumentStarted);
        }
        if let AdvancePhase::ResourcesReady {
            parser_finished,
            report,
        } = std::mem::replace(&mut self.phase, AdvancePhase::Running)
        {
            effects.push(self.CompleteTurn(parser_finished, report)?);
            return Ok(effects);
        }
        while self.loader.Status() == DocumentLoaderStatus::kParsing {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            pipeline.PumpDocument(&mut *self.loader, self.budget)?;
            if !self.loader.ForcesSynchronousParsing()
                || self.loader.IsWaitingForParserBlockingScript()
            {
                break;
            }
        }
        let parser_finished = if self.loader.Status() == DocumentLoaderStatus::kFinished {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            pipeline.PollDocumentCompletion()?
        } else {
            false
        };
        let task_available = self
            .pipeline
            .as_ref()
            .is_none_or(|pipeline| pipeline.HasTaskBudget());
        let allowance = match self.resource_completion_budget {
            Some(remaining) if task_available => remaining,
            Some(_) => 0,
            None => usize::MAX,
        };
        // Blink may deliver several already-complete stylesheet callbacks in
        // one task before the first lifecycle update. Our ordinary resource
        // budget remains one completion per task turn, but serializing ready
        // render-blocking sheets behind that budget adds an artificial frame
        // barrier. Drain only that first-frame stylesheet class; images,
        // fonts, and later non-blocking resources keep the ordinary budget.
        let drain_render_blocking_styles = task_available
            && self
                .pipeline
                .as_ref()
                .is_some_and(|pipeline| pipeline.HasPendingRenderBlockingStyleSheets());
        self.phase = AdvancePhase::AwaitingResources { parser_finished };
        effects.push(LoaderEffect::UpdateDocumentResources {
            allowance,
            drain_render_blocking_styles,
        });
        Ok(effects)
    }

    /// Second half of a turn, after the host delivered resource completions:
    /// account the budget and check whether the load event may run
    /// (Document::CheckCompleted / ShouldComplete).
    fn CompleteTurn(
        &mut self,
        parser_finished: bool,
        report: LoaderResourceReport,
    ) -> io::Result<LoaderEffect> {
        let completed = report.completed;
        if let Some(remaining) = self.resource_completion_budget.as_mut() {
            *remaining = remaining.saturating_sub(completed);
            if completed != 0 {
                if let Some(pipeline) = self.pipeline.as_mut() {
                    pipeline.ConsumeTaskBudget();
                }
            }
        }
        let readiness = LoaderReadiness {
            parser_finished,
            resource_turn_available: self
                .resource_completion_budget
                .is_none_or(|remaining| remaining != 0),
            script_task_available: self
                .pipeline
                .as_ref()
                .is_none_or(|pipeline| pipeline.HasTaskBudget()),
            dynamic_scripts_finished: !self
                .pipeline
                .as_ref()
                .is_some_and(|pipeline| pipeline.HasPendingDynamicScripts()),
            image_events_finished: !report.pending_image_events,
            load_blocking_images_finished: !report.pending_load_blocking_images,
            load_event_delay_finished: self.LoadEventDelayCount() == 0,
        };
        let completion = self.ApplyOne(LoaderMutation::UpdateReadiness(readiness))?;
        if completion == LoaderEffect::LoadFinished {
            let finished_navigation = self.loader.NavigationState();
            if let Some(pipeline) = self.pipeline.as_mut() {
                pipeline.ConsumeTaskBudget();
            }
            self.FinishLoad();
            finished_navigation.SetSentDidFinishLoad();
        }
        Ok(completion)
    }

    /// Document::LoadEventDelayCount on the committed document.
    fn LoadEventDelayCount(&self) -> u32 {
        self.document
            .as_ref()
            .map_or(0, |document| document.borrow().GetDocument().LoadEventDelayCount())
    }

    /// Document::ImplicitClose: run the script-visible load event, then mark
    /// the document complete. The host is notified through
    /// `LoaderEffect::LoadFinished`.
    fn FinishLoad(&mut self) {
        if let Some(pipeline) = self.pipeline.as_mut() {
            if pipeline.RunsScripts() {
                pipeline.DispatchLoadEvent();
            }
        }
        if let Some(document) = &self.document {
            let owner = document.borrow();
            let document = owner.GetDocument();
            document.SetReadyState(dom::document_parser_lifecycle::DocumentReadyState::Complete);
            document.SetLoadEventProgress(
                dom::document_parser_lifecycle::DocumentLoadEventProgress::Completed,
            );
        }
    }

    /// Ask the host for the document when an embedding-supplied body has no
    /// navigation commit (it skips the URL/window-navigation publication).
    /// The host replies with `LoaderMutation::DocumentCommitted`.
    pub(crate) fn PrepareSuppliedDocument(&mut self) -> io::Result<Vec<LoaderEffect>> {
        if self.pipeline.is_some() || !matches!(self.phase, AdvancePhase::Running) {
            return Ok(Vec::new());
        }
        let url = self.current_url.clone();
        Ok(vec![self.RequestCommit(url, LoaderCommitReason::Supplied)])
    }

    fn RequestCommit(&mut self, url: String, reason: LoaderCommitReason) -> LoaderEffect {
        let initialize_document = !self.document_initialized;
        let document = initialize_document
            .then(|| self.current_document.as_ref())
            .flatten()
            .and_then(|previous| self.CreateCommitDocument(previous, &url))
            .map(Rc::new);
        self.AwaitCommit(url, reason, document)
    }

    fn AwaitCommit(
        &mut self,
        url: String,
        reason: LoaderCommitReason,
        document: Option<Rc<NavigationDocument>>,
    ) -> LoaderEffect {
        self.phase = AdvancePhase::AwaitingCommit {
            url: url.clone(),
            created: document
                .as_ref()
                .map(|created| (created.document.clone(), created.credentialless)),
        };
        LoaderEffect::CommitNavigation(LoaderCommitRequest {
            url,
            initialize_document: !self.document_initialized,
            reason,
            resources: self.resources.clone(),
            owners: self.DocumentOwners(),
            document,
        })
    }

    /// The Document a commit creates from the frame's current one
    /// (DocumentLoader::CommitNavigation → InitializeWindow). A child frame's
    /// Document is created from its parent and owner policy; a child whose
    /// parent Document is gone (a detached frame) creates none.
    fn CreateCommitDocument(
        &self,
        previous: &Rc<RefCell<DOM>>,
        url: &str,
    ) -> Option<NavigationDocument> {
        let previous = previous.borrow();
        let Some(owner) = &self.frame_owner else {
            return Some(navigation_document::CreateNavigationDocument(&previous, None, url));
        };
        let parent = owner.parent.upgrade()?;
        let parent = parent.borrow();
        Some(navigation_document::CreateNavigationDocument(
            &previous,
            Some(navigation_document::ChildNavigationDocumentInputs {
                parent: &parent,
                owner,
                previous_credentialless: self.current_window_credentialless,
            }),
            url,
        ))
    }

    fn InstallCommittedParserState(&mut self) -> io::Result<()> {
        let AdvancePhase::Committed { url, services } =
            std::mem::replace(&mut self.phase, AdvancePhase::Running)
        else {
            return Ok(());
        };
        if self.pipeline.is_some() {
            return Ok(());
        }
        self.InstallParserState(services, &url)
    }

    /// DocumentLoader::CommitData → InstallNewDocument creates the parser;
    /// the host builds the parser's script runner and resource host over the
    /// committed document (HTMLDocumentParser::Create →
    /// HTMLParserScriptRunner, Document::GetScriptRunner).
    fn InstallParserState(
        &mut self,
        services: LoaderDocumentServices,
        url: &str,
    ) -> io::Result<()> {
        assert!(self.pipeline.is_none(), "one pipeline per DocumentLoader");
        let pipeline = services.parser.CreateDocumentPipeline(
            services.document,
            self.resources.clone(),
            url,
        )?;
        self.pipeline = Some(pipeline);
        Ok(())
    }

    /// Admit navigation identity even when the embedding supplies the body.
    /// Call before CommitURL, which exposes the new Window's HistoryItem.
    pub(crate) fn AdmitSuppliedDocumentRequest(&mut self, request: &URLRequest) -> io::Result<()> {
        if self.document_started || self.pipeline.is_some() {
            return Err(io::Error::other("document navigation is already committed"));
        }
        self.loader.AdmitSuppliedDocumentRequest(request)
    }

    /// Parse caller-supplied complete source through the same resident parser
    /// and script scheduler used by network navigation.
    /// The document must already be committed: through `CommitURL` for a
    /// navigation, or `PrepareSuppliedDocument` otherwise.
    pub(crate) fn ParseSuppliedDocument(
        &mut self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<LoaderEffect> {
        if self.document_started {
            return Err(io::Error::other("document has already been built"));
        }
        if !matches!(
            self.loader.Status(),
            DocumentLoaderStatus::kIdle | DocumentLoaderStatus::kResponseReady
        ) {
            return Err(io::Error::other(
                "document is not ready for supplied source",
            ));
        }
        self.InstallCommittedParserState()?;
        if self.pipeline.is_none() {
            return Err(io::Error::other(
                "supplied document parsed before the host committed a document",
            ));
        }
        // A supplied body is parsed and completed inside this one call
        // (ScriptScheduler::ParseDocumentWithLoader polls completion in a
        // loop), so it runs as one blocking turn. A one-task budget here is
        // spent by the first readiness step, and no later turn ever begins
        // inside the loop: an about:srcdoc frame then spins forever.
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        pipeline.BeginTaskTurn(false);
        pipeline.ParseSuppliedDocument(&mut *self.loader, source, chunk_size, token_budget)?;
        self.document_started = true;
        Ok(LoaderEffect::DocumentStarted)
    }

    pub(crate) fn FinishSuppliedStyleSheets(&mut self) -> io::Result<()> {
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        pipeline.FinishSuppliedStyleSheets()
    }

    /// Run the supplied document's load event. Returns `LoadFinished` for
    /// the host to notify its client.
    pub(crate) fn FinishSuppliedLoad(&mut self) -> LoaderEffect {
        let finished_navigation = self.loader.NavigationState();
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.ConsumeTaskBudget();
        }
        assert!(self.pipeline.is_some(), "document pipeline installed");
        self.FinishLoad();
        finished_navigation.SetSentDidFinishLoad();
        LoaderEffect::LoadFinished
    }

    /// Polling commits the final response URL into this navigation context. Page
    /// receives the response once and routes the commit to its external clients.
    pub(crate) fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.loader.PollResponse()
    }

    /// Commit the navigation URL and ask the host to commit the document.
    /// Returns `[URLCommitted, CommitNavigation]`; the host replies with
    /// `LoaderMutation::DocumentCommitted`.
    pub(crate) fn CommitURL(&mut self, url: String) -> io::Result<Vec<LoaderEffect>> {
        let committed = self.ApplyOne(LoaderMutation::CommitURL(url.clone()))?;
        Ok(vec![committed, self.RequestCommit(url, LoaderCommitReason::Navigation)])
    }

    fn BindModuleWake(&self) {
        let Some(wake) = &self.wake_callback else {
            return;
        };
        if let Some(window) = self.script_executor.as_ref().and_then(|w| w.upgrade()) {
            if window.IsCurrent() {
                window.SetModuleCompilationWake(Some(wake.clone()));
            }
        }
    }

    pub(crate) fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.wake_callback = Some(callback.clone());
        self.BindModuleWake();
        self.resources.SetWakeCallback(callback.clone());
        self.loader.SetWakeCallback(callback);
    }

    /// Open owns the per-event-loop-turn admission budget used by script and
    /// resource completion scheduling.
    pub(crate) fn BeginTaskTurn(&mut self, milliseconds: f64) {
        // The associated URL loader and the decode worker both wake this
        // task runner, including after load. Never deliver from a read query.
        self.image_downloads.Advance(self.resources.as_ref());
        self.resource_completion_budget = (!(milliseconds > 0.0)).then_some(1);
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.BeginTaskTurn(!(milliseconds > 0.0));
        }
    }

    pub(crate) fn EndTaskTurn(&mut self) {
        self.resource_completion_budget = None;
    }

    pub fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope {
        LoaderResourceCompletionScope::suspend(&mut self.resource_completion_budget)
    }

    pub fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope) {
        scope.restore(&mut self.resource_completion_budget);
    }

    /// Records the first committed render for this document. Parser-discovered
    /// stylesheets after this point may restyle a retained frame without
    /// suspending input or presentation of that frame.
    pub(crate) fn DidBeginRendering(&self) {
        if let Some(pipeline) = &self.pipeline {
            pipeline.DidBeginRendering();
        }
    }

    /// Admit one module turn. The Window only flushes when work is admitted
    /// and checkpoints only when the module graph actually progressed.
    pub fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        let Some(pipeline) = self.pipeline.as_mut() else {
            return Ok(true);
        };
        if !pipeline.RunsScripts() {
            return Ok(true);
        }
        if !pipeline.HasTaskBudget() {
            return Ok(false);
        }
        if let Some(window) = client {
            window.FlushTasks();
        }
        let timed_turn = milliseconds > 0.0;
        let progressed = pipeline.PumpModuleScripts(if timed_turn { 16 } else { 1 })?;
        if progressed != 0 {
            if let Some(window) = client {
                window.PerformMicrotaskCheckpoint();
            }
            if !timed_turn {
                pipeline.ConsumeTaskBudget();
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Adopt a document constructed by an embedding path instead of the
    /// network loader. Parser and scheduler internals remain encapsulated.
    pub(crate) fn AdoptDocument(&mut self) -> io::Result<LoaderEffect> {
        if self.document_started {
            return Err(io::Error::other("document has already been built"));
        }
        if !matches!(
            self.loader.Status(),
            DocumentLoaderStatus::kIdle | DocumentLoaderStatus::kResponseReady
        ) {
            return Err(io::Error::other("document is not ready to begin parsing"));
        }
        self.document_started = true;
        Ok(LoaderEffect::DocumentStarted)
    }
}

impl FrameLoaderQueries for LoaderEngine {
    fn DocumentOwners(&self) -> LoaderDocumentOwners {
        LoaderDocumentOwners {
            navigation: self.NavigationState(),
            initial_scroll: self.InitialScrollState(),
            lifecycle: self.LifecycleState(),
        }
    }

    fn BodyProgress(&self) -> f64 {
        self.loader.BodyProgress()
    }

    fn ImageDownloadResult(&self, id: &ImageDownloadId) -> ImageDownloadResult {
        self.image_downloads.Result(id)
    }

    /// Rendering suspends admission. Outside a task turn, synchronous
    /// callers have an unbounded allowance.
    fn HasResourceCompletionAllowance(&self) -> bool {
        self.resource_completion_budget.is_none_or(|remaining| remaining != 0)
    }

    fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.pipeline
            .as_ref()
            .is_some_and(|pipeline| pipeline.HasPendingRenderBlockingStyleSheets())
    }

    fn LoaderStatus(&self) -> DocumentLoaderStatus {
        self.loader.Status()
    }

    fn Resources(&self) -> Rc<dyn IResourceFetchEngine> {
        self.resources.clone()
    }

    fn CurrentURL(&self) -> &str {
        &self.current_url
    }

    fn IsLoading(&self) -> bool {
        self.lifecycle.IsLoading()
    }

    fn HasCommittedDocument(&self) -> bool {
        self.document_started
    }

    fn LoadingFailure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    fn Status(&self) -> LoaderStatus {
        if let Some(message) = &self.failure {
            return LoaderStatus::Failed(message.clone());
        }
        if self.stopped {
            return LoaderStatus::Stopped;
        }
        if self.lifecycle.IsLoading() {
            return match self.loader.Status() {
                DocumentLoaderStatus::kLoading | DocumentLoaderStatus::kResponseReady => {
                    LoaderStatus::Loading
                }
                DocumentLoaderStatus::kParsing => LoaderStatus::Parsing,
                DocumentLoaderStatus::kFinished => LoaderStatus::WaitingForCompletion,
                DocumentLoaderStatus::kFailed | DocumentLoaderStatus::kCancelled => {
                    LoaderStatus::Failed("document loading stopped".into())
                }
                DocumentLoaderStatus::kIdle => LoaderStatus::Loading,
            };
        }
        if self.document_started {
            LoaderStatus::Finished
        } else {
            LoaderStatus::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use loader_network::{URLLoadOperation, URLLoader, URLResponse};

    struct Pending;
    impl URLLoadOperation for Pending {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            Ok(None)
        }
    }

    struct Loader;
    impl URLLoader for Loader {
        fn Load(&mut self, _: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            Ok(Box::new(Pending))
        }
    }

    #[test]
    fn document_commit_rejects_a_foreign_or_retired_script_window() {
        struct Window(std::cell::Cell<bool>);
        impl LoaderScriptExecutor for Window {
            fn IsCurrent(&self) -> bool {
                self.0.get()
            }
            fn SetModuleCompilationWake(&self, _: Option<URLWakeCallback>) {
                panic!("rejected commit must not install a wake callback");
            }
        }
        struct Services(ScriptExecutor);
        impl LoaderParserServices for Services {
            fn ScriptExecutor(&self) -> Option<ScriptExecutor> {
                Some(self.0.clone())
            }
            fn CreateDocumentPipeline(
                self: Box<Self>,
                _: Rc<RefCell<DOM>>,
                _: Rc<dyn IResourceFetchEngine>,
                _: &str,
            ) -> io::Result<Box<dyn LoaderDocumentPipeline>> {
                panic!("rejected commit must not build a parser");
            }
        }

        let installed = Rc::new(Window(true.into()));
        let other = Rc::new(Window(true.into()));
        let commit = |window: &Rc<Window>| {
            let resources = loader_fetch::resource_fetch_engine_with_transport(
                Rc::new(RefCell::new(Loader)),
                String::new(),
            );
            let mut engine = LoaderEngine::new(default_document_loader_engine(resources), None);
            engine.SetWakeCallback(std::sync::Arc::new(|| {}));
            engine.PrepareSuppliedDocument().unwrap();
            let result = engine.Apply(LoaderMutation::DocumentCommitted(LoaderCommittedDocument {
                installation: Some(LoaderDocumentWindowInstallation {
                    script_executor: Some(Rc::downgrade(&installed) as ScriptExecutor),
                }),
                services: LoaderDocumentServices {
                    document: Rc::new(RefCell::new(DOM::new())),
                    parser: Box::new(Services(Rc::downgrade(window) as ScriptExecutor)),
                },
            }));
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Other);
            assert!(engine.script_executor.is_none());
            assert!(engine.document.is_none());
        };
        commit(&other);
        installed.0.set(false);
        commit(&installed);
    }

    #[test]
    fn owns_one_document_open_lifecycle() {
        let resources = loader_fetch::resource_fetch_engine_with_transport(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        );
        let mut engine = LoaderEngine::new(default_document_loader_engine(resources), None);
        assert_eq!(
            engine
                .ApplyOne(LoaderMutation::Open {
                    request: URLRequest {
                        url: "https://example.test/".into(),
                        ..Default::default()
                    },
                    budget: DocumentLoadBudget::default(),
                })
                .unwrap(),
            LoaderEffect::LoadingStarted
        );
        assert!(engine.IsLoading());
        assert!(engine.AdoptDocument().is_err());
        engine.ApplyOne(LoaderMutation::Stop).unwrap();

        let resources = loader_fetch::resource_fetch_engine_with_transport(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        );
        let mut engine = LoaderEngine::new(default_document_loader_engine(resources), None);
        assert_eq!(engine.AdoptDocument().unwrap(), LoaderEffect::DocumentStarted);
        assert!(engine.HasCommittedDocument());
        assert!(engine
            .ApplyOne(LoaderMutation::Open {
                request: URLRequest {
                    url: "https://other.test/".into(),
                    ..Default::default()
                },
                budget: DocumentLoadBudget::default(),
            })
            .is_err());
    }
}
