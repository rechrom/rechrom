#![allow(non_snake_case)]

//! Main-document navigation and loading orchestration.
//!
//! `LoaderEngine` owns one navigation's loader, URL, script scheduling state and
//! completion policy. Input is `LoaderMutation`, output is `LoaderEffect`; the
//! only injected service is `ScriptHost`. See crates/loader/README.md.

mod navigation_document;
mod static_document_commit;
pub use navigation_document::{CreateChildFrameDocument, NavigationDocument};
pub use script_loading::{dynamic_scripts, script_execution, script_scheduler};
pub use static_document_commit::{
    LoaderDocumentOwners, PreparedStaticDocumentCommit, StaticDocumentCommitResult,
    StaticDocumentInstallation, StaticDocumentReplacementNotification,
};

pub use script_loading::{
    ConnectedResourceDiscovery, ConnectedResourceEffects, ConnectedScriptPreparer,
};

use document_loader::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoader, DocumentLoaderStatus,
};
use document_resources::DocumentResourceFetcher;
use document::DocumentEngine;
use dom::DOM;
use javascript::javascript_runtime::JavaScriptException;
use javascript::script_engine::{ScriptExecutor, ScriptExecutorHandle};
use resource::ResourceFetcher;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};
use url_loader::{URLRequest, URLResponseHead, URLWakeCallback};
use webapi::dom_bindings::DOMJavaScriptBindings;

/// Stable services supplied by the embedding document. LoaderEngine consumes
/// these capabilities to construct its own parser and scheduling objects.
pub struct LoaderDocumentServices {
    pub document: Rc<RefCell<DOM>>,
    pub resources: Rc<DocumentResourceFetcher>,
    pub scripts: Option<LoaderScriptServices>,
    /// The embedding document owns the current media environment.  The HTML
    /// loader uses the same evaluator as style resolution when deciding
    /// whether a parser-created sheet blocks first paint.
    pub render_blocking_media_matches: Rc<dyn Fn(&str) -> bool>,
}

pub struct LoaderScriptServices {
    pub bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    pub pending_host_errors: Option<Rc<dyn Fn() -> Vec<JavaScriptException>>>,
}
/// The embedding installed a replacement Document/Window. Its scheduler must
/// retain the executor selected by that same Window transition.
pub struct LoaderDocumentWindowInstallation {
    pub script_executor: Option<ScriptExecutorHandle>,
}

/// The mutually-exclusive parsing pipeline for one opened document. Its
/// concrete scheduler/parser is created and retained by LoaderEngine.
pub enum LoaderDocumentPipeline {
    Script {
        scheduler: script_scheduler::ScriptScheduler,
        executor: ScriptExecutorHandle,
    },
    Resource(script_scheduler::ParserResourceDiscovery),
}

impl LoaderDocumentPipeline {
    fn Scheduler(&self) -> Option<&script_scheduler::ScriptScheduler> {
        match self {
            Self::Script { scheduler, .. } => Some(scheduler),
            Self::Resource(_) => None,
        }
    }

    fn SchedulerMut(
        &mut self,
    ) -> Option<(&mut script_scheduler::ScriptScheduler, &dyn ScriptExecutor)> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => Some((scheduler, &**executor)),
            Self::Resource(_) => None,
        }
    }

    fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        match self {
            Self::Script { scheduler, .. } => scheduler.HasPendingRenderBlockingStyleSheets(),
            Self::Resource(parser) => parser.HasPendingRenderBlockingStyleSheets(),
        }
    }

    fn DidBeginRendering(&self) {
        match self {
            Self::Script { scheduler, .. } => scheduler.DidBeginRendering(),
            Self::Resource(parser) => parser.DidBeginRendering(),
        }
    }

    fn BeginDocument(&mut self, loader: &mut DocumentLoader) -> io::Result<()> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, _| {
                    result = Some(scheduler.BeginDocumentLoader(loader, runtime));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            Self::Resource(parser) => parser.BeginDocumentLoader(loader),
        }
    }

    fn PumpDocument(
        &mut self,
        loader: &mut DocumentLoader,
        budget: DocumentLoadBudget,
        client: &mut dyn script_scheduler::ScriptLoadClient,
    ) -> io::Result<DocumentLoadProgress> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    result =
                        Some(scheduler.PumpDocumentLoader(loader, budget, runtime, realm, client));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            Self::Resource(parser) => parser.PumpDocumentLoader(loader, budget, client),
        }
    }

    fn PollDocumentCompletion(
        &mut self,
        client: &mut dyn script_scheduler::ScriptLoadClient,
    ) -> io::Result<bool> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    result = Some(scheduler.PollParsingCompletion(runtime, realm, client));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            Self::Resource(parser) => parser.PollStyleSheets(client),
        }
    }

    fn ParseSuppliedDocument(
        &mut self,
        loader: &mut DocumentLoader,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
        client: &mut dyn script_scheduler::ScriptLoadClient,
    ) -> io::Result<()> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    result = Some(scheduler.ParseDocumentWithLoader(
                        loader,
                        source,
                        chunk_size,
                        token_budget,
                        runtime,
                        realm,
                        client,
                    ));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            Self::Resource(parser) => {
                parser.ParseDocument(loader, source, chunk_size, token_budget, client)
            }
        }
    }

    fn FinishSuppliedStyleSheets(
        &mut self,
        client: &mut dyn script_scheduler::ScriptLoadClient,
    ) -> io::Result<()> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    result = Some(scheduler.FinishStyleSheets(None, runtime, realm, client));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            Self::Resource(parser) => parser.FinishStyleSheets(client),
        }
    }
}

/// The one synchronous service the Loader needs from its embedding: script
/// execution. A parser-blocking `<script>` runs in the middle of parsing
/// (html_parser_script_runner.cc), so it cannot be deferred into an effect.
/// Everything else the Loader needs from or tells its host crosses as
/// `LoaderMutation` / `LoaderEffect` values.
pub trait ScriptHost {
    /// The script client used while the parser pumps or polls completion.
    fn WithScriptLoadClient(
        &mut self,
        callback: &mut dyn FnMut(&mut dyn script_scheduler::ScriptLoadClient),
    );
    /// Connect script-inserted `<script>` preparation to the new document's
    /// Window. Runs while the parser state is installed, before parsing.
    fn InstallDynamicScriptHooks(&mut self, dynamic: &Rc<dynamic_scripts::DynamicScriptTasks>);
    /// Script-visible part of Document::ImplicitClose / LocalDOMWindow load:
    /// readystatechange and load dispatch for a script-enabled document.
    fn DispatchLoadEvent(
        &mut self,
        scheduler: &mut script_scheduler::ScriptScheduler,
        executor: &dyn ScriptExecutor,
    );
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
    Open {
        request: URLRequest,
        budget: DocumentLoadBudget,
    },
    CommitURL(String),
    /// Reply to `LoaderEffect::CommitNavigation`.
    DocumentCommitted(LoaderCommittedDocument),
    /// Reply to `LoaderEffect::UpdateDocumentResources`.
    DocumentResourcesUpdated(LoaderResourceReport),
    /// The frame's current Document. The Loader creates the next Document
    /// from it at commit (blob registry, Window reuse).
    BindDocument(Rc<DocumentEngine>),
    UpdateReadiness(LoaderReadiness),
    Stop,
    Fail {
        kind: io::ErrorKind,
        message: String,
    },
}

/// Where a bounded navigation turn stopped. The Loader suspends at the two
/// points where the host owns the work (document commit and resource
/// delivery) and resumes on the next `Advance` after the host replies.
enum AdvancePhase {
    Running,
    AwaitingCommit {
        url: String,
        created: Option<Rc<DocumentEngine>>,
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
    resources: Rc<ResourceFetcher>,
    loader: DocumentLoader,
    current_url: String,
    document_started: bool,
    document_initialized: bool,
    lifecycle: Rc<LoaderDocumentLifecycleState>,
    stopped: bool,
    failure: Option<String>,
    budget: DocumentLoadBudget,
    pipeline: Option<LoaderDocumentPipeline>,
    script_executor: Option<ScriptExecutorHandle>,
    resource_completion_budget: Option<usize>,
    wake_callback: Option<URLWakeCallback>,
    diagnostic_read_ahead: Option<bool>,
    required_document_policy: Option<Rc<dom::document_policy::DocumentPolicyFeatureState>>,
    phase: AdvancePhase,
    /// The committed document's owner. The parser builds into it; load
    /// completion reads and writes its load state (Document::CheckCompleted).
    document: Option<Rc<RefCell<DOM>>>,
    /// The frame's current Document, bound by the host and replaced by the
    /// Document this Loader creates at each commit.
    current_document: Option<Rc<DocumentEngine>>,
}

/// Opaque saved admission state while a rendering opportunity runs. Rendering
/// may resolve styles, but it must not admit unrelated network completions.
pub struct LoaderResourceCompletionScope(Option<usize>);

impl LoaderEngine {
    pub fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.lifecycle.clone()
    }
    pub fn NavigationState(&self) -> Rc<document_loader::DocumentLoaderNavigationState> {
        self.loader.NavigationState()
    }
    pub fn InitialScrollState(&self) -> Rc<document_loader::InitialScrollState> {
        self.loader.InitialScrollState()
    }
    pub fn new(
        resources: Rc<ResourceFetcher>,
        script_executor: Option<ScriptExecutorHandle>,
    ) -> Self {
        Self {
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
        }
    }

    /// Container policy belongs to the Frame's actual DocumentLoader and is
    /// applied before the response/parser commit, including child navigations.
    pub fn BindRequiredDocumentPolicy(
        &mut self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) {
        self.required_document_policy = Some(policy.clone());
        self.loader.BindRequiredDocumentPolicy(policy);
    }

    pub fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.diagnostic_read_ahead = Some(scripting);
        self.loader.EnableDiagnosticReadAhead(scripting);
    }
    pub fn ApplyMutation(&mut self, mutation: LoaderMutation) -> io::Result<LoaderEffect> {
        match mutation {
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
                if let Some(created) = created {
                    self.current_document = Some(created);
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
                self.loader.StopLoading();
                self.lifecycle.loading.set(false);
                self.stopped = true;
                Ok(LoaderEffect::Stopped)
            }
            LoaderMutation::Fail { kind, message } => {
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
        }
    }

    pub fn Open(
        &mut self,
        request: URLRequest,
        budget: DocumentLoadBudget,
    ) -> io::Result<LoaderEffect> {
        if self.document_started || self.loader.Status() != DocumentLoaderStatus::kIdle {
            self.PrepareForDocumentNavigation();
        }
        self.ApplyMutation(LoaderMutation::Open { request, budget })
    }

    /// LocalFrame keeps its initial empty Document's FetchContext while the
    /// provisional loader gets a distinct context. Cancellation of the old
    /// context therefore cannot cancel the incoming response itself.
    pub fn PrepareForDocumentNavigation(&mut self) {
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

    pub fn Stop(&mut self) -> LoaderEffect {
        if let Some(scheduler) = self
            .pipeline
            .as_ref()
            .and_then(LoaderDocumentPipeline::Scheduler)
        {
            scheduler.StopModuleLoading();
        }
        self.ApplyMutation(LoaderMutation::Stop)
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
    pub fn Advance(&mut self, host: &mut dyn ScriptHost) -> io::Result<Vec<LoaderEffect>> {
        if !self.lifecycle.loading.get() {
            return Ok(Vec::new());
        }
        let _trace = browser_tracing::span("loader", "LoaderEngine.Advance");
        self.AdvanceInternal(host)
    }

    /// Record a navigation failure. The returned `LoadFailed` effect is the
    /// host's cue to notify its client (LocalFrameClient::DispatchDidFail).
    pub fn Fail(&mut self, error: &io::Error) -> LoaderEffect {
        let message = error.to_string();
        self.phase = AdvancePhase::Running;
        let effect = self
            .ApplyMutation(LoaderMutation::Fail {
                kind: error.kind(),
                message,
            })
            .expect("recording a navigation failure cannot fail");
        if let Some(scheduler) = self
            .pipeline
            .as_ref()
            .and_then(LoaderDocumentPipeline::Scheduler)
        {
            scheduler.StopModuleLoading();
        }
        effect
    }

    fn AdvanceInternal(&mut self, host: &mut dyn ScriptHost) -> io::Result<Vec<LoaderEffect>> {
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
            if let Some((scheduler, _)) = self
                .pipeline
                .as_mut()
                .and_then(LoaderDocumentPipeline::SchedulerMut)
            {
                scheduler.BeginTaskTurn(true);
            }
            self.pipeline
                .as_mut()
                .expect("document pipeline installed")
                .BeginDocument(&mut self.loader)?;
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
            let loader = &mut self.loader;
            let budget = self.budget;
            let mut result = None;
            host.WithScriptLoadClient(&mut |client| {
                result = Some(pipeline.PumpDocument(loader, budget, client));
            });
            result.expect("host must provide the script load client")?;
            if !self.loader.ForcesSynchronousParsing()
                || self.loader.IsWaitingForParserBlockingScript()
            {
                break;
            }
        }
        let parser_finished = if self.loader.Status() == DocumentLoaderStatus::kFinished {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            let mut result = None;
            host.WithScriptLoadClient(&mut |client| {
                result = Some(pipeline.PollDocumentCompletion(client));
            });
            result.expect("host must provide the script load client")?
        } else {
            false
        };
        let task_available = self
            .pipeline
            .as_ref()
            .and_then(LoaderDocumentPipeline::Scheduler)
            .is_none_or(script_scheduler::ScriptScheduler::HasTaskBudget);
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
                .is_some_and(LoaderDocumentPipeline::HasPendingRenderBlockingStyleSheets);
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
                if let Some((scheduler, _)) = self
                    .pipeline
                    .as_mut()
                    .and_then(LoaderDocumentPipeline::SchedulerMut)
                {
                    scheduler.ConsumeTaskBudget();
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
                .and_then(LoaderDocumentPipeline::Scheduler)
                .is_none_or(script_scheduler::ScriptScheduler::HasTaskBudget),
            dynamic_scripts_finished: !self
                .pipeline
                .as_ref()
                .and_then(LoaderDocumentPipeline::Scheduler)
                .is_some_and(script_scheduler::ScriptScheduler::HasPendingDynamicScripts),
            image_events_finished: !report.pending_image_events,
            load_blocking_images_finished: !report.pending_load_blocking_images,
            load_event_delay_finished: self.LoadEventDelayCount() == 0,
        };
        let completion = self.ApplyMutation(LoaderMutation::UpdateReadiness(readiness))?;
        if completion == LoaderEffect::LoadFinished {
            let finished_navigation = self.loader.NavigationState();
            if let Some((scheduler, _)) = self
                .pipeline
                .as_mut()
                .and_then(LoaderDocumentPipeline::SchedulerMut)
            {
                scheduler.ConsumeTaskBudget();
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
        if let Some(LoaderDocumentPipeline::Script {
            scheduler,
            executor,
        }) = self.pipeline.as_mut()
        {
            host.DispatchLoadEvent(scheduler, &**executor);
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
    pub fn PrepareSuppliedDocument(&mut self) -> io::Result<Vec<LoaderEffect>> {
        if self.pipeline.is_some() || !matches!(self.phase, AdvancePhase::Running) {
            return Ok(Vec::new());
        }
        let url = self.current_url.clone();
        Ok(vec![self.RequestCommit(url, false)])
    }

    fn RequestCommit(&mut self, url: String, commit_url: bool) -> LoaderEffect {
        let initialize_document = !self.document_initialized;
        let document = initialize_document
            .then(|| self.current_document.as_deref())
            .flatten()
            .map(|previous| Rc::new(navigation_document::CreateNavigationDocument(previous, &url)));
        self.phase = AdvancePhase::AwaitingCommit {
            url: url.clone(),
            created: document.as_ref().map(|created| created.document.clone()),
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

    fn InstallCommittedParserState(&mut self, host: &mut dyn ScriptHost) -> io::Result<()> {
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

    fn InstallParserState(
        &mut self,
        host: &mut dyn ScriptHost,
        services: LoaderDocumentServices,
        url: &str,
    ) -> io::Result<()> {
        assert!(self.pipeline.is_none(), "one pipeline per DocumentLoader");
        let render_blocking_media_matches = services.render_blocking_media_matches.clone();
        if self.script_executor.is_some() {
            let script_services = services.scripts.ok_or_else(|| {
                io::Error::other("script-enabled LoaderEngine requires script services")
            })?;
            self.resources.SetDocumentURL(url.to_owned());
            let mut scheduler = script_scheduler::ScriptScheduler::WithResourceEngine(
                services.document.clone(),
                script_services.bindings.clone(),
                self.resources.clone(),
                script_services.pending_host_errors,
            );
            scheduler.SetRenderBlockingMediaEvaluator(render_blocking_media_matches);
            scheduler.InstallResourceFetcher(services.resources)?;
            let executor = self
                .script_executor
                .as_ref()
                .expect("script-enabled LoaderEngine has an executor");
            let dynamic = Rc::new(dynamic_scripts::DynamicScriptTasks::WithResourceEngine(
                services.document,
                script_services.bindings,
                self.resources.clone(),
                scheduler.StartedScripts(),
                executor.SupportsModules(),
            ));
            scheduler.InstallDynamicScripts(&dynamic)?;
            host.InstallDynamicScriptHooks(&dynamic);
            self.pipeline = Some(LoaderDocumentPipeline::Script {
                scheduler,
                executor: executor.clone(),
            });
        } else {
            let parser = script_scheduler::ParserResourceDiscovery::WithResourceEngine(
                services.document,
                self.resources.clone(),
                services.resources,
            );
            parser.SetRenderBlockingMediaEvaluator(render_blocking_media_matches);
            parser.SetDocumentURL(url.to_owned());
            self.pipeline = Some(LoaderDocumentPipeline::Resource(parser));
        }
        Ok(())
    }

    /// Admit navigation identity even when the embedding supplies the body.
    /// Call before CommitURL, which exposes the new Window's HistoryItem.
    pub fn AdmitSuppliedDocumentRequest(&mut self, request: &URLRequest) -> io::Result<()> {
        if self.document_started || self.pipeline.is_some() {
            return Err(io::Error::other("document navigation is already committed"));
        }
        self.loader.AdmitSuppliedDocumentRequest(request)
    }

    /// Parse caller-supplied complete source through the same resident parser
    /// and script scheduler used by network navigation.
    /// The document must already be committed: through `CommitURL` for a
    /// navigation, or `PrepareSuppliedDocument` otherwise.
    pub fn ParseSuppliedDocument(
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
        if let Some((scheduler, _)) = self
            .pipeline
            .as_mut()
            .and_then(LoaderDocumentPipeline::SchedulerMut)
        {
            scheduler.BeginTaskTurn(false);
        }
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        let loader = &mut self.loader;
        let mut result = None;
        host.WithScriptLoadClient(&mut |client| {
            result = Some(pipeline.ParseSuppliedDocument(
                loader,
                source,
                chunk_size,
                token_budget,
                client,
            ));
        });
        result.expect("host must provide the script load client")?;
        self.document_started = true;
        Ok(LoaderEffect::DocumentStarted)
    }

    pub fn FinishSuppliedStyleSheets(&mut self, host: &mut dyn ScriptHost) -> io::Result<()> {
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        let mut result = None;
        host.WithScriptLoadClient(&mut |client| {
            result = Some(pipeline.FinishSuppliedStyleSheets(client));
        });
        result.expect("host must provide the script load client")
    }

    /// Run the supplied document's load event. Returns `LoadFinished` for
    /// the host to notify its client.
    pub fn FinishSuppliedLoad(&mut self, host: &mut dyn ScriptHost) -> LoaderEffect {
        let finished_navigation = self.loader.NavigationState();
        if let Some((scheduler, _)) = self
            .pipeline
            .as_mut()
            .and_then(LoaderDocumentPipeline::SchedulerMut)
        {
            scheduler.ConsumeTaskBudget();
        }
        assert!(self.pipeline.is_some(), "document pipeline installed");
        self.FinishLoad(host);
        finished_navigation.SetSentDidFinishLoad();
        LoaderEffect::LoadFinished
    }

    /// Polling commits the final response URL into this navigation context. Page
    /// receives the response once and routes the commit to its external clients.
    pub fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.loader.PollResponse()
    }

    /// Commit the navigation URL and ask the host to commit the document.
    /// Returns `[URLCommitted, CommitNavigation]`; the host replies with
    /// `LoaderMutation::DocumentCommitted`.
    pub fn CommitURL(&mut self, url: String) -> io::Result<Vec<LoaderEffect>> {
        let committed = self.ApplyMutation(LoaderMutation::CommitURL(url.clone()))?;
        Ok(vec![committed, self.RequestCommit(url, true)])
    }

    pub fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.wake_callback = Some(callback.clone());
        if let Some(executor) = &self.script_executor {
            executor.SetModuleCompilationWake(Some(callback.clone()));
        }
        self.resources.SetWakeCallback(callback.clone());
        self.loader.SetWakeCallback(callback);
    }

    /// Open owns the per-event-loop-turn admission budget used by script and
    /// resource completion scheduling.
    pub fn BeginTaskTurn(&mut self, milliseconds: f64) {
        self.resource_completion_budget = (!(milliseconds > 0.0)).then_some(1);
        if let Some((scheduler, _)) = self
            .pipeline
            .as_mut()
            .and_then(LoaderDocumentPipeline::SchedulerMut)
        {
            scheduler.BeginTaskTurn(!(milliseconds > 0.0));
        }
    }

    pub fn EndTaskTurn(&mut self) {
        self.resource_completion_budget = None;
    }

    pub fn BeginRenderingOpportunity(&mut self) -> LoaderResourceCompletionScope {
        LoaderResourceCompletionScope(self.resource_completion_budget.replace(0))
    }

    pub fn EndRenderingOpportunity(&mut self, scope: LoaderResourceCompletionScope) {
        self.resource_completion_budget = scope.0;
    }

    pub fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.pipeline
            .as_ref()
            .is_some_and(LoaderDocumentPipeline::HasPendingRenderBlockingStyleSheets)
    }

    /// Records the first committed render for this document. Parser-discovered
    /// stylesheets after this point may restyle a retained frame without
    /// suspending input or presentation of that frame.
    pub fn DidBeginRendering(&self) {
        if let Some(pipeline) = &self.pipeline {
            pipeline.DidBeginRendering();
        }
    }

    /// Admit loading-related script work for this host task. The caller only
    /// supplies the concrete runtime bridge; LoaderEngine owns ordering, limits
    /// and whether ordinary host tasks may run afterward.
    pub fn RunScriptTaskTurn(
        &mut self,
        milliseconds: f64,
        pump: impl FnOnce(
            &mut script_scheduler::ScriptScheduler,
            &dyn ScriptExecutor,
            usize,
        ) -> io::Result<usize>,
    ) -> io::Result<bool> {
        let Some((scheduler, executor)) = self
            .pipeline
            .as_mut()
            .and_then(LoaderDocumentPipeline::SchedulerMut)
        else {
            return Ok(true);
        };
        if !scheduler.HasTaskBudget() {
            return Ok(false);
        }
        let progressed = pump(scheduler, executor, if milliseconds > 0.0 { 16 } else { 1 })?;
        if progressed != 0 && !(milliseconds > 0.0) {
            scheduler.ConsumeTaskBudget();
            return Ok(false);
        }
        Ok(true)
    }

    /// Adopt a document constructed by an embedding path instead of the
    /// network loader. Parser and scheduler internals remain encapsulated.
    pub fn AdoptDocument(&mut self) -> io::Result<LoaderEffect> {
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

    pub fn LoaderStatus(&self) -> DocumentLoaderStatus {
        self.loader.Status()
    }

    pub fn Resources(&self) -> Rc<ResourceFetcher> {
        self.resources.clone()
    }

    pub fn CurrentURL(&self) -> &str {
        &self.current_url
    }

    pub fn IsLoading(&self) -> bool {
        self.lifecycle.loading.get()
    }

    pub fn HasCommittedDocument(&self) -> bool {
        self.document_started
    }

    pub fn LoadingFailure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn Status(&self) -> LoaderStatus {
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
    use url_loader::{URLLoadOperation, URLLoader, URLResponse};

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
    fn owns_one_document_open_lifecycle() {
        let resources = Rc::new(ResourceFetcher::new(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        ));
        let mut engine = LoaderEngine::new(resources, None);
        assert_eq!(
            engine
                .ApplyMutation(LoaderMutation::Open {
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
        engine.ApplyMutation(LoaderMutation::Stop).unwrap();

        let resources = Rc::new(ResourceFetcher::new(
            Rc::new(RefCell::new(Loader)),
            String::new(),
        ));
        let mut engine = LoaderEngine::new(resources, None);
        assert_eq!(engine.AdoptDocument().unwrap(), LoaderEffect::DocumentStarted);
        assert!(engine.HasCommittedDocument());
        assert!(engine
            .ApplyMutation(LoaderMutation::Open {
                request: URLRequest {
                    url: "https://other.test/".into(),
                    ..Default::default()
                },
                budget: DocumentLoadBudget::default(),
            })
            .is_err());
    }
}
