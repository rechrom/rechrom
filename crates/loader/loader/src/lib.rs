#![allow(non_snake_case)]

//! Main-document navigation and loading orchestration.
//!
//! `LoaderEngine` owns one navigation's loader, URL, script scheduling state and
//! completion policy. Input is `LoaderMutation`, output is `LoaderEffect`; the
//! only injected service is `ScriptHost`. See crates/loader/README.md.
//!
//! The Loader names no script, binding or style package. The document's
//! parser pipeline (HTMLParserScriptRunner / ScriptRunner and the parser's
//! resource host) is created and run by the `ScriptHost` the embedding
//! injects; the Loader owns it as an opaque `LoaderDocumentPipeline` and
//! decides when it is pumped, polled and completed.

pub mod document_loader;
mod fetch_context;
/// FrameLoader: one per LocalFrame, owning the frame's DocumentLoader
/// (`LoaderEngine`) and talking up through its `LocalFrameClient`.
pub mod frame_loader;

/// platform/loader/fetch as the embedding and its resource clients name it:
/// ResourceFetcher, its resources, decode jobs and the XHR transport.
pub mod fetch {
    pub use crate::fetch_context::{
        DocumentRequestOrigin, FetchContext, FetchClientSettings, FrameFetchSecurity,
        FrameFetchSecurityForChildFrame, RawResourceFetchOptions,
    };
    pub use loader_fetch::{
        decode, xhr_transport, AwaitResource, DecodedImageResource, DecodedVideoFrame,
        FetcherTaskRunner, RawResource, RawResourceObserver, RequireResponse, ResourceFetcher,
        ResourceLoadEventPolicy, ResourceMemoryDiagnostics, ResourceTimingContext,
        ResourceTimingInfo, TextTrackResource, TextTrackResourceClient,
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
    ChildFrameOwner, CreateChildFrameDocument, FrameCredentialless, NavigationDocument,
};
pub use frame_loader::{
    DecodeJavaScriptURL, FrameLoader, FrameLoaderQuery, FrameLoaderQueries, IFrameLoaderEngine, LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use static_document_commit::{
    LoaderDocumentOwners, PreparedStaticDocumentCommit, StaticDocumentCommitResult,
    StaticDocumentInstallation, StaticDocumentReplacementNotification,
};

use crate::document_loader::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoader, DocumentLoaderStatus,
};
use dom::DOM;
use loader_fetch::ResourceFetcher;
pub use loader_fetch::{ImageDownloadId, ImageDownloadResult};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};
use loader_network::{URLRequest, URLResponseHead, URLWakeCallback};

/// Stable services supplied by the embedding document. The Loader keeps the
/// document owner (the parser builds into it, load completion reads it) and
/// hands `parser` back to its `ScriptHost` when it creates the parser
/// pipeline.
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

/// The parsing pipeline for one opened document: HTMLDocumentParser's host
/// side (html_parser_script_runner.cc, core/script/script_runner.cc and the
/// parser's resource discovery). The embedding's `ScriptHost` creates it per
/// committed document; LoaderEngine retains it and drives it.
///
/// A script-disabled document has a pipeline without a script schedule: its
/// task budget is always available, it has no dynamic scripts and dispatches
/// no script-visible load event.
/// The script executor the committed Window selected (opaque to the Loader).
pub trait LoaderScriptExecutor {
    /// Route module compilation completions to the navigation's wake
    /// callback (the executor outlives any one pipeline).
    fn SetModuleCompilationWake(&self, wake: Option<URLWakeCallback>);
    fn AsAny(&self) -> &dyn std::any::Any;
}
pub type ScriptExecutor = Rc<dyn LoaderScriptExecutor>;

/// The host's per-document parser services (resource clients, script
/// bindings, the render-blocking media evaluator). Opaque to the Loader,
/// which hands them back to `ScriptHost::CreateDocumentPipeline`.
pub trait LoaderParserServices {
    /// Whether the services carry the script bindings an executor needs.
    fn HasScripts(&self) -> bool;
    fn IntoAny(self: Box<Self>) -> Box<dyn std::any::Any>;
}
pub type ParserServices = Box<dyn LoaderParserServices>;

pub trait LoaderDocumentPipeline {
    /// The host downcasts its own pipeline in `ScriptHost` calls.
    fn AsAnyMut(&mut self) -> &mut dyn std::any::Any;

    /// True when this pipeline runs the document's script schedule.
    fn RunsScripts(&self) -> bool;
    /// DocumentLoader::CommitData → HTMLDocumentParser creation.
    fn BeginDocument(&mut self, loader: &mut DocumentLoader) -> io::Result<()>;
    fn BeginTaskTurn(&mut self, nonblocking: bool);
    fn HasTaskBudget(&self) -> bool;
    fn ConsumeTaskBudget(&mut self);
    fn HasPendingDynamicScripts(&self) -> bool;
    fn StopModuleLoading(&self);
    fn HasPendingRenderBlockingStyleSheets(&self) -> bool;
    fn DidBeginRendering(&self);
}

/// The one synchronous service the Loader needs from its embedding: script
/// execution. A parser-blocking `<script>` runs in the middle of parsing
/// (html_parser_script_runner.cc), so it cannot be deferred into an effect.
/// Every parser step that may run script therefore goes through the host,
/// which lends the document's script client for that call. Everything else
/// the Loader needs from or tells its host crosses as `LoaderMutation` /
/// `LoaderEffect` values.
pub trait ScriptHost {
    /// Create the committed document's parser pipeline and connect
    /// script-inserted `<script>` preparation to its Window. Runs while the
    /// parser state is installed, before parsing.
    fn CreateDocumentPipeline(
        &mut self,
        document: Rc<RefCell<DOM>>,
        services: ParserServices,
        resources: Rc<ResourceFetcher>,
        executor: Option<ScriptExecutor>,
        url: &str,
    ) -> io::Result<Box<dyn LoaderDocumentPipeline>>;
    /// HTMLDocumentParser::PumpTokenizer, running parser-blocking scripts.
    fn PumpDocument(
        &mut self,
        pipeline: &mut dyn LoaderDocumentPipeline,
        loader: &mut DocumentLoader,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress>;
    /// After the parser finished: deferred scripts, DOMContentLoaded and the
    /// remaining parser-inserted sheets. True once parsing is complete.
    fn PollDocumentCompletion(&mut self, pipeline: &mut dyn LoaderDocumentPipeline) -> io::Result<bool>;
    /// Parse an embedding-supplied body to completion in one blocking turn.
    fn ParseSuppliedDocument(
        &mut self,
        pipeline: &mut dyn LoaderDocumentPipeline,
        loader: &mut DocumentLoader,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()>;
    fn FinishSuppliedStyleSheets(&mut self, pipeline: &mut dyn LoaderDocumentPipeline) -> io::Result<()>;
    /// Script-visible part of Document::ImplicitClose / LocalDOMWindow load:
    /// readystatechange and load dispatch for a script-enabled document.
    fn DispatchLoadEvent(&mut self, pipeline: &mut dyn LoaderDocumentPipeline);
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
    /// Publish the committed URL and window navigation state
    /// (DispatchDidCommitLoad / InitializeWindowNavigation). False when an
    /// embedding supplies a document body without a navigation commit.
    pub commit_url: bool,
    pub resources: Rc<ResourceFetcher>,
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
            .field("commit_url", &self.commit_url)
            .finish_non_exhaustive()
    }
}

impl PartialEq for LoaderCommitRequest {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
            && self.initialize_document == other.initialize_document
            && self.commit_url == other.commit_url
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
    /// Reply to `LoaderEffect::CommitNavigation`.
    DocumentCommitted(LoaderCommittedDocument),
    /// Reply to `LoaderEffect::UpdateDocumentResources`.
    DocumentResourcesUpdated(LoaderResourceReport),
    /// The frame's current Document owner. The Loader creates the next
    /// Document from it at commit (blob registry, Window reuse).
    BindDocument(Rc<RefCell<DOM>>),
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
/// `<script>` runs mid-parse), so the host lends its `ScriptHost`.
pub enum LoaderUpdate<'a> {
    /// One bounded navigation turn: body, parser, resources, completion.
    Advance,
    /// Parse an embedding-supplied body to completion in one blocking turn.
    ParseSuppliedDocument { source: &'a str, chunk_size: usize, token_budget: usize },
    FinishSuppliedStyleSheets,
    FinishSuppliedLoad,
    /// A committed static document starts its response.
    StartStaticDocumentResponse,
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

/// One main-document navigation. Subsystems may share the contained resource
/// engine within this document, but a different document gets a new LoaderEngine
/// and ResourceFetcher.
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
pub struct LoaderEngine {
    image_downloads: loader_fetch::ImageDownloads,
    resources: Rc<ResourceFetcher>,
    loader: DocumentLoader,
    current_url: String,
    document_started: bool,
    document_initialized: bool,
    lifecycle: Rc<LoaderDocumentLifecycleState>,
    stopped: bool,
    failure: Option<String>,
    budget: DocumentLoadBudget,
    /// The committed document's parser pipeline, created by the host's
    /// `ScriptHost::CreateDocumentPipeline`.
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

/// The borrowed read view of one LoaderEngine (`LoaderEngine::Query`).
pub struct LoaderQuery<'a>(&'a LoaderEngine);

impl<'a> LoaderQuery<'a> {
    pub fn IsLoading(&self) -> bool {
        self.0.IsLoading()
    }
    pub fn Status(&self) -> LoaderStatus {
        self.0.Status()
    }
    pub fn BodyProgress(&self) -> f64 {
        self.0.loader.BodyProgress()
    }
    pub fn LoaderStatus(&self) -> DocumentLoaderStatus {
        self.0.LoaderStatus()
    }
    pub fn HasCommittedDocument(&self) -> bool {
        self.0.HasCommittedDocument()
    }
    pub fn LoadingFailure(&self) -> Option<&'a str> {
        self.0.LoadingFailure()
    }
    pub fn CurrentURL(&self) -> &'a str {
        self.0.CurrentURL()
    }
    pub fn ImageDownloadResult(&self, id: &ImageDownloadId) -> ImageDownloadResult {
        self.0.image_downloads.Result(id)
    }
    pub fn Resources(&self) -> Rc<ResourceFetcher> {
        self.0.Resources()
    }
    pub fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.0.LifecycleState()
    }
    pub fn NavigationState(&self) -> Rc<crate::document_loader::DocumentLoaderNavigationState> {
        self.0.NavigationState()
    }
    pub fn InitialScrollState(&self) -> Rc<crate::document_loader::InitialScrollState> {
        self.0.InitialScrollState()
    }
    pub fn DocumentOwners(&self) -> LoaderDocumentOwners {
        self.0.DocumentOwners()
    }
    pub fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.0.HasPendingRenderBlockingStyleSheets()
    }
    /// Whether this host task turn may still deliver a resource completion:
    /// a resource response completes in its own network task, so a turn
    /// that already delivered its one completion, or a rendering
    /// opportunity (`BeginRenderingOpportunity`), admits none. Outside a
    /// task turn the synchronous callers keep an unbounded allowance.
    pub fn HasResourceCompletionAllowance(&self) -> bool {
        self.0
            .resource_completion_budget
            .is_none_or(|remaining| remaining != 0)
    }
}

impl LoaderEngine {
    pub(crate) fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.lifecycle.clone()
    }
    pub(crate) fn NavigationState(&self) -> Rc<crate::document_loader::DocumentLoaderNavigationState> {
        self.loader.NavigationState()
    }
    pub(crate) fn InitialScrollState(&self) -> Rc<crate::document_loader::InitialScrollState> {
        self.loader.InitialScrollState()
    }
    pub fn new(
        resources: Rc<ResourceFetcher>,
        script_executor: Option<ScriptExecutor>,
    ) -> Self {
        Self {
            image_downloads: Default::default(),
            loader: DocumentLoader::WithResourceEngine(resources.clone()),
            resources,
            current_url: String::new(),
            document_started: false,
            document_initialized: false,
            lifecycle: Rc::new(LoaderDocumentLifecycleState::default()),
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
            LoaderMutation::BindFrameOwner(owner) => {
                self.frame_owner = Some(owner);
                Ok(Vec::new())
            }
            other => Ok(vec![self.ApplyOne(other)?]),
        }
    }

    /// The load lifecycle steps that may run script, with the host's
    /// `ScriptHost` lent for the call.
    pub fn Update(
        &mut self,
        host: &mut dyn ScriptHost,
        update: LoaderUpdate<'_>,
    ) -> io::Result<Vec<LoaderEffect>> {
        match update {
            LoaderUpdate::Advance => self.Advance(host),
            LoaderUpdate::ParseSuppliedDocument { source, chunk_size, token_budget } => {
                Ok(vec![self.ParseSuppliedDocument(host, source, chunk_size, token_budget)?])
            }
            LoaderUpdate::FinishSuppliedStyleSheets => {
                self.FinishSuppliedStyleSheets(host)?;
                Ok(Vec::new())
            }
            LoaderUpdate::FinishSuppliedLoad => Ok(vec![self.FinishSuppliedLoad(host)]),
            LoaderUpdate::StartStaticDocumentResponse => self.StartStaticDocumentResponse(host),
        }
    }

    /// The borrowed read view of the load lifecycle.
    pub fn Query(&self) -> LoaderQuery<'_> {
        LoaderQuery(self)
    }

    fn ApplyOne(&mut self, mutation: LoaderMutation) -> io::Result<LoaderEffect> {
        match mutation {
            LoaderMutation::RegisterEmbeddedImage => {
                let id = loader_fetch::RegisterEmbeddedImage(&self.resources)?;
                Ok(LoaderEffect::EmbeddedImageRegistered(id))
            }
            LoaderMutation::DownloadImage { request, preferred_size } => {
                if !self.document_started || self.stopped || self.failure.is_some() {
                    return Err(io::Error::other("image download requires a live document"));
                }
                let id = self.image_downloads.Start(&self.resources, request, preferred_size)?;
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
                self.lifecycle.loading.set(true);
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
                self.resources.SetDocumentURL(self.current_url.clone());
                Ok(LoaderEffect::URLCommitted(self.current_url.clone()))
            }
            LoaderMutation::DocumentCommitted(committed) => {
                let AdvancePhase::AwaitingCommit { url, created } =
                    std::mem::replace(&mut self.phase, AdvancePhase::Running)
                else {
                    return Err(io::Error::other("no document commit is pending"));
                };
                if let Some(installation) = committed.installation {
                    self.script_executor = installation.script_executor;
                    if let (Some(executor), Some(wake)) =
                        (&self.script_executor, &self.wake_callback)
                    {
                        executor.SetModuleCompilationWake(Some(wake.clone()));
                    }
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
                if self.lifecycle.loading.get()
                    && self.document_started
                    && self.loader.Status() == DocumentLoaderStatus::kFinished
                    && readiness.IsComplete()
                {
                    self.lifecycle.loading.set(false);
                    self.stopped = false;
                    Ok(LoaderEffect::LoadFinished)
                } else {
                    Ok(LoaderEffect::AwaitingCompletion)
                }
            }
            LoaderMutation::Stop => {
                self.image_downloads = Default::default();
                self.loader.StopLoading();
                self.lifecycle.loading.set(false);
                self.stopped = true;
                Ok(LoaderEffect::Stopped)
            }
            LoaderMutation::Fail { kind, message } => {
                self.image_downloads = Default::default();
                if self.loader.Status() != DocumentLoaderStatus::kIdle {
                    self.loader.StopLoading();
                }
                self.lifecycle.loading.set(false);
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
        self.resources = self.resources.ForDocument(String::new());
        self.loader = DocumentLoader::WithResourceEngine(self.resources.clone());
        if let Some(scripting) = self.diagnostic_read_ahead {
            self.loader.EnableDiagnosticReadAhead(scripting);
        }
        if let Some(policy) = self.required_document_policy.clone() {
            self.loader.BindRequiredDocumentPolicy(policy);
        }
        self.loader
            .NavigationState()
            .SetPreviousDocumentHistoryItem(previous);
        self.lifecycle = Rc::new(LoaderDocumentLifecycleState::default());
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
    pub(crate) fn Advance(
        &mut self,
        host: &mut dyn ScriptHost,
    ) -> io::Result<Vec<LoaderEffect>> {
        if !self.lifecycle.loading.get() {
            return Ok(Vec::new());
        }
        let _trace = browser_tracing::span("loader", "LoaderEngine.Advance");
        self.AdvanceInternal(host)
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

    fn AdvanceInternal(
        &mut self,
        host: &mut dyn ScriptHost,
    ) -> io::Result<Vec<LoaderEffect>> {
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
            self.InstallCommittedParserState(host)?;
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            pipeline.BeginTaskTurn(true);
            pipeline.BeginDocument(&mut self.loader)?;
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
            effects.push(self.CompleteTurn(host, parser_finished, report)?);
            return Ok(effects);
        }
        while self.loader.Status() == DocumentLoaderStatus::kParsing {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            host.PumpDocument(&mut **pipeline, &mut self.loader, self.budget)?;
            if !self.loader.ForcesSynchronousParsing()
                || self.loader.IsWaitingForParserBlockingScript()
            {
                break;
            }
        }
        let parser_finished = if self.loader.Status() == DocumentLoaderStatus::kFinished {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            host.PollDocumentCompletion(&mut **pipeline)?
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
        host: &mut dyn ScriptHost,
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
            self.FinishLoad(host);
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
    fn FinishLoad(&mut self, host: &mut dyn ScriptHost) {
        if let Some(pipeline) = self.pipeline.as_mut() {
            if pipeline.RunsScripts() {
                host.DispatchLoadEvent(&mut **pipeline);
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
        Ok(vec![self.RequestCommit(url, false)])
    }

    fn RequestCommit(&mut self, url: String, commit_url: bool) -> LoaderEffect {
        let initialize_document = !self.document_initialized;
        let document = initialize_document
            .then(|| self.current_document.as_ref())
            .flatten()
            .and_then(|previous| self.CreateCommitDocument(previous, &url))
            .map(Rc::new);
        self.phase = AdvancePhase::AwaitingCommit {
            url: url.clone(),
            created: document
                .as_ref()
                .map(|created| (created.document.clone(), created.credentialless)),
        };
        LoaderEffect::CommitNavigation(LoaderCommitRequest {
            url,
            initialize_document,
            commit_url,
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

    fn InstallCommittedParserState(
        &mut self,
        host: &mut dyn ScriptHost,
    ) -> io::Result<()> {
        let AdvancePhase::Committed { url, services } =
            std::mem::replace(&mut self.phase, AdvancePhase::Running)
        else {
            return Ok(());
        };
        if self.pipeline.is_some() {
            return Ok(());
        }
        self.InstallParserState(host, services, &url)
    }

    /// DocumentLoader::CommitData → InstallNewDocument creates the parser;
    /// the host builds the parser's script runner and resource host over the
    /// committed document (HTMLDocumentParser::Create →
    /// HTMLParserScriptRunner, Document::GetScriptRunner).
    fn InstallParserState(
        &mut self,
        host: &mut dyn ScriptHost,
        services: LoaderDocumentServices,
        url: &str,
    ) -> io::Result<()> {
        assert!(self.pipeline.is_none(), "one pipeline per DocumentLoader");
        let pipeline = host.CreateDocumentPipeline(
            services.document,
            services.parser,
            self.resources.clone(),
            self.script_executor.clone(),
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
        host: &mut dyn ScriptHost,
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
        self.InstallCommittedParserState(host)?;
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
        host.ParseSuppliedDocument(&mut **pipeline, &mut self.loader, source, chunk_size, token_budget)?;
        self.document_started = true;
        Ok(LoaderEffect::DocumentStarted)
    }

    pub(crate) fn FinishSuppliedStyleSheets(
        &mut self,
        host: &mut dyn ScriptHost,
    ) -> io::Result<()> {
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        host.FinishSuppliedStyleSheets(&mut **pipeline)
    }

    /// Run the supplied document's load event. Returns `LoadFinished` for
    /// the host to notify its client.
    pub(crate) fn FinishSuppliedLoad(&mut self, host: &mut dyn ScriptHost) -> LoaderEffect {
        let finished_navigation = self.loader.NavigationState();
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.ConsumeTaskBudget();
        }
        assert!(self.pipeline.is_some(), "document pipeline installed");
        self.FinishLoad(host);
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
        Ok(vec![committed, self.RequestCommit(url, true)])
    }

    pub(crate) fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.wake_callback = Some(callback.clone());
        if let Some(executor) = &self.script_executor {
            executor.SetModuleCompilationWake(Some(callback.clone()));
        }
        self.resources.SetWakeCallback(callback.clone());
        self.loader.SetWakeCallback(callback);
    }

    /// Open owns the per-event-loop-turn admission budget used by script and
    /// resource completion scheduling.
    pub(crate) fn BeginTaskTurn(&mut self, milliseconds: f64) {
        // The associated URL loader and the decode worker both wake this
        // task runner, including after load. Never deliver from a read query.
        self.image_downloads.Advance(&self.resources);
        self.resource_completion_budget = (!(milliseconds > 0.0)).then_some(1);
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.BeginTaskTurn(!(milliseconds > 0.0));
        }
    }

    pub(crate) fn EndTaskTurn(&mut self) {
        self.resource_completion_budget = None;
    }

    pub fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope {
        LoaderResourceCompletionScope(self.resource_completion_budget.replace(0))
    }

    pub fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope) {
        self.resource_completion_budget = scope.0;
    }

    pub(crate) fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.pipeline
            .as_ref()
            .is_some_and(|pipeline| pipeline.HasPendingRenderBlockingStyleSheets())
    }

    /// Records the first committed render for this document. Parser-discovered
    /// stylesheets after this point may restyle a retained frame without
    /// suspending input or presentation of that frame.
    pub(crate) fn DidBeginRendering(&self) {
        if let Some(pipeline) = &self.pipeline {
            pipeline.DidBeginRendering();
        }
    }

    /// Admit loading-related script work for this host task. The caller only
    /// supplies the concrete runtime bridge over the script-running pipeline;
    /// LoaderEngine owns ordering, limits and whether ordinary host tasks may
    /// run afterward.
    pub fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        pump: impl FnOnce(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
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
        let progressed = pump(pipeline.as_mut(), if milliseconds > 0.0 { 16 } else { 1 })?;
        if progressed != 0 && !(milliseconds > 0.0) {
            pipeline.ConsumeTaskBudget();
            return Ok(false);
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

    pub(crate) fn LoaderStatus(&self) -> DocumentLoaderStatus {
        self.loader.Status()
    }

    pub(crate) fn Resources(&self) -> Rc<ResourceFetcher> {
        self.resources.clone()
    }

    pub(crate) fn CurrentURL(&self) -> &str {
        &self.current_url
    }

    pub(crate) fn IsLoading(&self) -> bool {
        self.lifecycle.loading.get()
    }

    pub(crate) fn HasCommittedDocument(&self) -> bool {
        self.document_started
    }

    pub(crate) fn LoadingFailure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub(crate) fn Status(&self) -> LoaderStatus {
        if let Some(message) = &self.failure {
            return LoaderStatus::Failed(message.clone());
        }
        if self.stopped {
            return LoaderStatus::Stopped;
        }
        if self.lifecycle.loading.get() {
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

    /// A script-disabled pipeline: this test never commits a document.
    struct NoPipeline;
    impl LoaderDocumentPipeline for NoPipeline {
        fn AsAnyMut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn RunsScripts(&self) -> bool {
            false
        }
        fn BeginDocument(&mut self, _: &mut DocumentLoader) -> io::Result<()> {
            Ok(())
        }
        fn BeginTaskTurn(&mut self, _: bool) {}
        fn HasTaskBudget(&self) -> bool {
            true
        }
        fn ConsumeTaskBudget(&mut self) {}
        fn HasPendingDynamicScripts(&self) -> bool {
            false
        }
        fn StopModuleLoading(&self) {}
        fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
            false
        }
        fn DidBeginRendering(&self) {}
    }

    #[test]
    fn owns_one_document_open_lifecycle() {
        let resources = Rc::new(ResourceFetcher::new(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        ));
        let mut engine = LoaderEngine::new(resources, None);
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

        let resources = Rc::new(ResourceFetcher::new(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        ));
        let mut engine = LoaderEngine::new(resources, None);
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
