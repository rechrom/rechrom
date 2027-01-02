//! Coordinate one frame's loading lifecycle across document replacements.
use crate::document;
use document_state::{DocumentLoadBudget, DocumentLoaderStatus, IDocumentLoaderEngine};
use dom::DOM;
use loader_contracts::{
    ChildFrameOwner, FrameLoaderQueries, ILoaderEngine, ImageDownloadId, ImageDownloadResult,
    LoaderCommitReason, LoaderCommitRequest, LoaderDocumentLifecycle, LoaderDocumentLifecycleState,
    LoaderDocumentOwners, LoaderDocumentPipeline, LoaderDocumentServices, LoaderEffect,
    LoaderMutation, LoaderResourceCompletionScope, LoaderResourceReport, LoaderStatus,
    LoaderUpdate, ModuleTaskClient, NavigationDocument, ScriptExecutor,
};
use resources::IResourceFetchEngine;
use std::{cell::RefCell, io, rc::Rc};
use url_loader::{URLRequest, URLResponseHead, URLWakeCallback};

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
    Committed {
        url: String,
        services: LoaderDocumentServices,
    },
    AwaitingResources {
        parser_finished: bool,
    },
    ResourcesReady {
        parser_finished: bool,
        report: LoaderResourceReport,
    },
}

/// One frame's selected engine. A navigation replaces the document loader,
/// resource context, lifecycle and parser pipeline together.
pub struct LoaderEngine {
    image_downloads: resources::ImageDownloads,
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

impl LoaderEngine {
    fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.lifecycle.State()
    }
    fn NavigationState(&self) -> Rc<document_state::DocumentLoaderNavigationState> {
        self.loader.NavigationState()
    }
    fn InitialScrollState(&self) -> Rc<document_state::InitialScrollState> {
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
    fn BindRequiredDocumentPolicy(
        &mut self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) {
        self.required_document_policy = Some(policy.clone());
        self.loader.BindRequiredDocumentPolicy(policy);
    }

    fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.diagnostic_read_ahead = Some(scripting);
        self.loader.EnableDiagnosticReadAhead(scripting);
    }
    /// Every outside input to the load lifecycle (the Page's and Frame's
    /// navigation calls); each `LoaderMutation` names the Blink call it
    /// stands for.
    pub fn Apply(&mut self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        match mutation {
            LoaderMutation::Open { request, budget } => Ok(vec![self.Open(request, budget)?]),
            LoaderMutation::OpenAbout { request, source } => {
                if self.document_started || self.pipeline.is_some() {
                    return Err(io::Error::other("document navigation is already committed"));
                }
                self.loader.StartLoadingAbout(&request, source)?;
                self.budget = DocumentLoadBudget::default();
                self.lifecycle.SetIsLoading(true);
                Ok(vec![self.CommitURL(request.url)])
            }
            LoaderMutation::CommitJavaScriptURL {
                source,
                result,
                credentialless,
            } => Ok(vec![self.CommitJavaScriptURL(
                source,
                &result,
                credentialless,
            )?]),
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
                let initial = self
                    .current_document
                    .as_ref()
                    .ok_or_else(|| io::Error::other("missing initial frame document"))?;
                self.loader
                    .InitializeLocalFrameDocument(initial.borrow_mut().GetDocumentMut(), policy)?;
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
    pub fn Update(&mut self, update: LoaderUpdate<'_>) -> io::Result<Vec<LoaderEffect>> {
        match update {
            LoaderUpdate::Advance => self.Advance(),
            LoaderUpdate::ParseSuppliedDocument {
                source,
                chunk_size,
                token_budget,
            } => Ok(vec![self.ParseSuppliedDocument(
                source,
                chunk_size,
                token_budget,
            )?]),
        }
    }

    fn ApplyOne(&mut self, mutation: LoaderMutation) -> io::Result<LoaderEffect> {
        match mutation {
            LoaderMutation::RegisterEmbeddedImage => {
                let id = resources::RegisterEmbeddedImage(self.resources.as_ref())?;
                Ok(LoaderEffect::EmbeddedImageRegistered(id))
            }
            LoaderMutation::DownloadImage {
                request,
                preferred_size,
            } => {
                if !self.document_started || self.stopped || self.failure.is_some() {
                    return Err(io::Error::other("image download requires a live document"));
                }
                let id =
                    self.image_downloads
                        .Start(self.resources.as_ref(), request, preferred_size)?;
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

    fn Open(
        &mut self,
        request: URLRequest,
        budget: DocumentLoadBudget,
    ) -> io::Result<LoaderEffect> {
        if self.document_started || self.loader.Status() != DocumentLoaderStatus::kIdle {
            self.PrepareForDocumentNavigation();
        }
        self.ApplyOne(LoaderMutation::Open { request, budget })
    }

    /// Retire the active load before replacing its navigation aliases.
    fn DetachDocumentLoader(&mut self) {
        // ImageDownloaderImpl::ContextDestroyed cancels this document's clients.
        self.image_downloads = Default::default();
        if let Some(pipeline) = &self.pipeline {
            pipeline.StopModuleLoading();
        }
        self.loader.StopLoading();
        self.lifecycle.SetIsLoading(false);
        self.pipeline.take();
    }

    /// LocalFrame keeps its initial empty Document's FetchContext while the
    /// provisional loader gets a distinct context. Cancellation of the old
    /// context therefore cannot cancel the incoming response itself.
    fn PrepareForDocumentNavigation(&mut self) {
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

    fn Stop(&mut self) -> LoaderEffect {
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
    fn Advance(&mut self) -> io::Result<Vec<LoaderEffect>> {
        if !self.lifecycle.IsLoading() {
            return Ok(Vec::new());
        }
        let _trace = browser_tracing::span("loader", "LoaderEngine.Advance");
        self.AdvanceInternal()
    }

    /// Record a navigation failure. The returned `LoadFailed` effect is the
    /// host's cue to notify its client (LocalFrameClient::DispatchDidFail).
    fn Fail(&mut self, error: &io::Error) -> LoaderEffect {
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
            effects.push(self.CommitURL(response.final_url));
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
            effects.push(self.CompleteTurn(parser_finished, report));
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
            // ScriptScheduler dispatches DOMContentLoaded before it finishes
            // waiting for async scripts. Observe the Document transition, not
            // the later load-completion result (document.cc:2997-3036).
            let document = self.document.as_ref().expect("committed document");
            let was_finished = document.borrow().GetDocument().HasFinishedParsing();
            let ready = pipeline.PollDocumentCompletion()?;
            if !was_finished {
                let owner = document.borrow();
                let doc = owner.GetDocument();
                if !pipeline.RunsScripts() && ready {
                    doc.SetParsingState(dom::document_parser_lifecycle::DocumentParsingState::Finished);
                }
                if doc.HasFinishedParsing() {
                    effects.push(LoaderEffect::FinishedParsing);
                }
            }
            ready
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
    ) -> LoaderEffect {
        let completed = report.completed;
        if let Some(remaining) = self.resource_completion_budget.as_mut() {
            *remaining = remaining.saturating_sub(completed);
            if completed != 0 {
                if let Some(pipeline) = self.pipeline.as_mut() {
                    pipeline.ConsumeTaskBudget();
                }
            }
        }
        if !self.ShouldComplete(parser_finished, &report) {
            return LoaderEffect::AwaitingCompletion;
        }
        self.lifecycle.SetIsLoading(false);
        let finished_navigation = self.loader.NavigationState();
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.ConsumeTaskBudget();
        }
        self.FinishLoad();
        finished_navigation.SetSentDidFinishLoad();
        LoaderEffect::LoadFinished
    }

    // Document::ShouldComplete (document.cc:4392-4398) consults the
    // document's fetcher even after the parser has finished. It owns the
    // blocking set, including links inserted by script and promoted preloads.
    fn FetcherAllowsCompletion(&self) -> bool {
        self.resources.BlockingRequestCount() == 0 && !self.resources.IsInRequestResource()
    }

    /// Document::ShouldComplete (document.cc:4392–4398). The host reports
    /// image completions. Only this engine can combine them with the live
    /// parser, script queues, document delays and the current task budget.
    fn ShouldComplete(&self, parser_finished: bool, report: &LoaderResourceReport) -> bool {
        self.lifecycle.IsLoading()
            && self.document_started
            && self.loader.Status() == DocumentLoaderStatus::kFinished
            && parser_finished
            && self.resource_completion_budget != Some(0)
            && !report.pending_image_events
            && !report.pending_load_blocking_images
            && self.FetcherAllowsCompletion()
            && self.pipeline.as_ref().is_some_and(|pipeline| {
                pipeline.HasTaskBudget() && !pipeline.HasPendingDynamicScripts()
            })
            && self.document.as_ref().is_some_and(|document| {
                let owner = document.borrow();
                let document = owner.GetDocument();
                document.LoadEventDelayCount() == 0 && !document.HasPendingJavaScriptUrls()
            })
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
    fn PrepareSuppliedDocument(&mut self) -> io::Result<Vec<LoaderEffect>> {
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
            return Some(document::CreateNavigationDocument(&previous, None, url));
        };
        let parent = owner.parent.upgrade()?;
        let parent = parent.borrow();
        Some(document::CreateNavigationDocument(
            &previous,
            Some(document::ChildNavigationDocumentInputs {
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

    /// Parse an embedding-supplied body after PrepareSuppliedDocument.
    /// Frame navigations feed their local or network response through Pump.
    fn ParseSuppliedDocument(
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
        // spent by the first readiness step and no later turn ever begins
        // inside the loop. Frame navigations use the bounded stream instead.
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        pipeline.BeginTaskTurn(false);
        pipeline.ParseSuppliedDocument(&mut *self.loader, source, chunk_size, token_budget)?;
        self.document_started = true;
        Ok(LoaderEffect::DocumentStarted)
    }

    /// Polling commits the final response URL into this navigation context. Page
    /// receives the response once and routes the commit to its external clients.
    fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.loader.PollResponse()
    }

    /// The response selects the URL. Publish it to the two owners before
    /// asking the host to install the Document and Window.
    fn CommitJavaScriptURL(
        &mut self,
        source: dom::Node,
        result: &[u16],
        credentialless: bool,
    ) -> io::Result<LoaderEffect> {
        let previous = self
            .current_document
            .as_ref()
            .ok_or_else(|| io::Error::other("missing JavaScript URL source document"))?;
        let (commit, created) = document::CreateJavaScriptURLDocument(
            &previous.borrow(),
            &self.NavigationState(),
            source,
            result,
            self.current_window_credentialless,
            credentialless,
        )?;
        let url = commit.NavigationState().URL();
        let resources = self.resources.ForDocument(url.clone());
        resources
            .Context()
            .SetReferrerPolicy(self.resources.Context().ReferrerPolicy());
        self.DetachDocumentLoader();
        self.loader
            .ReplaceForStaticCommit(resources.clone(), &commit);
        if let Some(scripting) = self.diagnostic_read_ahead {
            self.loader.EnableDiagnosticReadAhead(scripting);
        }
        self.ResetForDocument(resources);
        self.current_url = url.clone();
        self.lifecycle.SetIsLoading(true);
        commit.SetHistoryItemStateForCommit();

        self.loader.NavigationState().SetCommitted();
        Ok(self.AwaitCommit(
            url,
            LoaderCommitReason::JavaScriptURL(commit),
            Some(created),
        ))
    }

    fn CommitURL(&mut self, url: String) -> LoaderEffect {
        let navigation = self.loader.NavigationState();
        navigation.CommitNewDocumentInitiatorState();
        navigation.SetDocumentNavigationURL(url.clone());
        self.current_url = url.clone();
        self.resources.Context().SetDocumentURL(url.clone());
        self.RequestCommit(url, LoaderCommitReason::Navigation)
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

    fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.wake_callback = Some(callback.clone());
        self.BindModuleWake();
        self.resources.SetWakeCallback(callback.clone());
        self.loader.SetWakeCallback(callback);
    }

    /// Open owns the per-event-loop-turn admission budget used by script and
    /// resource completion scheduling.
    fn BeginTaskTurn(&mut self, milliseconds: f64) {
        // The associated URL loader and the decode worker both wake this
        // task runner, including after load. Never deliver from a read query.
        self.image_downloads.Advance(self.resources.as_ref());
        self.resource_completion_budget = (!(milliseconds > 0.0)).then_some(1);
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.BeginTaskTurn(!(milliseconds > 0.0));
        }
    }

    fn EndTaskTurn(&mut self) {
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
    fn DidBeginRendering(&self) {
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
    fn AdoptDocument(&mut self) -> io::Result<LoaderEffect> {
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
        self.resource_completion_budget
            .is_none_or(|remaining| remaining != 0)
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

    fn InitialDocumentNeedsLoadEvent(&self) -> bool {
        use dom::document_parser_lifecycle::{DocumentLoadEventProgress, DocumentParsingState};
        // document.cc:4392–4398,4437–4467,9758–9788. Init suppressed
        // DidFinishLoad. Only the Window and its owner need a new event.
        !self.document_started
            && !self.lifecycle.IsLoading()
            && !self.stopped
            && self.current_document.as_ref().is_some_and(|owner| {
                let owner = owner.borrow();
                let document = owner.GetDocument();
                document.IsInitialEmptyDocument()
                    && document.LoadEventProgress() == DocumentLoadEventProgress::NotRun
                    && document.ParsingState() == DocumentParsingState::Finished
                    && document.LoadEventDelayCount() == 0
                    && !document.HasPendingJavaScriptUrls()
            })
            && self.FetcherAllowsCompletion()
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
