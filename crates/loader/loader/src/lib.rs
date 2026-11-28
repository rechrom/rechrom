#![allow(non_snake_case)]

//! Main-document navigation and loading orchestration.
//!
//! `LoaderEngine` owns one navigation's loader, URL, script scheduling state and
//! completion policy. The application supplies narrow document and script
//! adapters; rendering remains downstream and independent.

mod connected_resources;
#[cfg(test)]
mod dom_mutation;
pub mod dynamic_scripts;
mod preload;
pub mod script_execution;
pub mod script_scheduler;
mod static_document_commit;
pub use static_document_commit::{
    LoaderDocumentOwners, PreparedStaticDocumentCommit, StaticDocumentCommitResult,
    StaticDocumentInstallation, StaticDocumentReplacementNotification,
};

pub use connected_resources::{
    ConnectedResourceDiscovery, ConnectedResourceEffects, ConnectedScriptPreparer,
};

use document_loader::{
    DocumentLoadBudget, DocumentLoadProgress, DocumentLoader, DocumentLoaderStatus, ResourceFetcher,
};
use dom::DOM;
use javascript::javascript_runtime::JavaScriptException;
use javascript::script_engine::{ScriptExecutor, ScriptExecutorHandle};
use resource::ResourceEngine;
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
    pub resources: Rc<ResourceFetcher>,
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

/// The document-specific side of opening a page. `LoaderEngine` owns ordering and
/// completion policy; the application composition root supplies concrete
/// document, resource and Web API adapters.
pub trait LoaderDocumentAdapter {
    fn InitializeDocument(
        &mut self,
        _document_url: &str,
        _resources: Rc<ResourceEngine>,
        _owners: LoaderDocumentOwners,
    ) -> io::Result<Option<LoaderDocumentWindowInstallation>> {
        Ok(None)
    }
    fn CommitURL(&mut self, url: &str);
    fn InitializeWindowNavigation(
        &mut self,
        _loader: Rc<document_loader::DocumentLoaderNavigationState>,
    ) {
    }
    fn PrepareDocumentServices(&mut self, document_url: &str) -> LoaderDocumentServices;
    fn InstallDynamicScriptHooks(&mut self, dynamic: &Rc<dynamic_scripts::DynamicScriptTasks>);
    fn WithScriptLoadClient(
        &mut self,
        callback: &mut dyn FnMut(&mut dyn script_scheduler::ScriptLoadClient),
    );
    fn UpdateDocumentResources(
        &mut self,
        allowance: usize,
        drain_render_blocking_styles: bool,
    ) -> io::Result<usize>;
    fn HasPendingImageEvents(&self) -> bool;
    fn HasPendingLoadBlockingImages(&self) -> bool;
    fn LoadEventDelayCount(&self) -> u32;
    fn FinishLoad(&mut self, pipeline: &mut LoaderDocumentPipeline);
    fn FailLoad(&mut self, message: &str);
}

pub enum LoaderMutation {
    Open {
        request: URLRequest,
        budget: DocumentLoadBudget,
    },
    CommitURL(String),
    UpdateReadiness(LoaderReadiness),
    Stop,
    Fail {
        kind: io::ErrorKind,
        message: String,
    },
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
    DocumentStarted,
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
/// and ResourceEngine.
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
    resources: Rc<ResourceEngine>,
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
        resources: Rc<ResourceEngine>,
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
    pub fn Advance(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
    ) -> io::Result<Vec<LoaderEffect>> {
        if !self.lifecycle.loading.get() {
            return Ok(Vec::new());
        }
        let result = self.AdvanceInternal(adapter);
        if let Err(error) = &result {
            self.Fail(adapter, error);
        }
        result
    }

    pub fn Fail(&mut self, adapter: &mut dyn LoaderDocumentAdapter, error: &io::Error) -> LoaderEffect {
        let message = error.to_string();
        let effect = self
            .ApplyMutation(LoaderMutation::Fail {
                kind: error.kind(),
                message: message.clone(),
            })
            .expect("recording a navigation failure cannot fail");
        if let Some(scheduler) = self
            .pipeline
            .as_ref()
            .and_then(LoaderDocumentPipeline::Scheduler)
        {
            scheduler.StopModuleLoading();
        }
        adapter.FailLoad(&message);
        effect
    }

    fn AdvanceInternal(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
    ) -> io::Result<Vec<LoaderEffect>> {
        let profile = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        let mut effects = Vec::new();
        if self.loader.Status() == DocumentLoaderStatus::kLoading {
            let Some(response) = self.PollResponse()? else {
                return Ok(effects);
            };
            effects.push(self.CommitURL(adapter, response.final_url.clone())?);
            self.EnsureParserState(adapter, &response.final_url)?;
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
                return Err(io::Error::other(
                    "document adapter did not start the parser",
                ));
            }
            self.document_started = true;
            effects.push(LoaderEffect::DocumentStarted);
        }
        let response_done = profile.map(|start| start.elapsed());
        while self.loader.Status() == DocumentLoaderStatus::kParsing {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            let loader = &mut self.loader;
            let budget = self.budget;
            let mut result = None;
            adapter.WithScriptLoadClient(&mut |client| {
                result = Some(pipeline.PumpDocument(loader, budget, client));
            });
            result.expect("adapter must provide the script load client")?;
            if !self.loader.ForcesSynchronousParsing()
                || self.loader.IsWaitingForParserBlockingScript()
            {
                break;
            }
        }
        let parser_done = profile.map(|start| start.elapsed());
        let parser_finished = if self.loader.Status() == DocumentLoaderStatus::kFinished {
            let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
            let mut result = None;
            adapter.WithScriptLoadClient(&mut |client| {
                result = Some(pipeline.PollDocumentCompletion(client));
            });
            result.expect("adapter must provide the script load client")?
        } else {
            false
        };
        let completion_done = profile.map(|start| start.elapsed());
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
        let completed = adapter.UpdateDocumentResources(allowance, drain_render_blocking_styles)?;
        let resources_done = profile.map(|start| start.elapsed());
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
            image_events_finished: !adapter.HasPendingImageEvents(),
            load_blocking_images_finished: !adapter.HasPendingLoadBlockingImages(),
            load_event_delay_finished: adapter.LoadEventDelayCount() == 0,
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
            adapter.FinishLoad(self.pipeline.as_mut().expect("document pipeline installed"));
            finished_navigation.SetSentDidFinishLoad();
        }
        effects.push(completion);
        if let Some(start) = profile {
            if start.elapsed() >= std::time::Duration::from_millis(16) {
                eprintln!(
                    "open-advance-profile response_ms={:.3} parser_ms={:.3} completion_ms={:.3} resources_ms={:.3} readiness_ms={:.3} total_ms={:.3}",
                    response_done.unwrap().as_secs_f64() * 1000.0,
                    (parser_done.unwrap() - response_done.unwrap()).as_secs_f64() * 1000.0,
                    (completion_done.unwrap() - parser_done.unwrap()).as_secs_f64() * 1000.0,
                    (resources_done.unwrap() - completion_done.unwrap()).as_secs_f64() * 1000.0,
                    (start.elapsed() - resources_done.unwrap()).as_secs_f64() * 1000.0,
                    start.elapsed().as_secs_f64() * 1000.0,
                );
            }
        }
        Ok(effects)
    }

    fn EnsureParserState(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
        url: &str,
    ) -> io::Result<()> {
        if self.pipeline.is_some() {
            return Ok(());
        }
        self.EnsureDocumentInitialized(adapter, url)?;
        let services = adapter.PrepareDocumentServices(url);
        self.InstallParserState(adapter, services, url)
    }

    fn InstallParserState(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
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
            adapter.InstallDynamicScriptHooks(&dynamic);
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
    pub fn ParseSuppliedDocument(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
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
        let url = self.current_url.clone();
        self.EnsureParserState(adapter, &url)?;
        if let Some((scheduler, _)) = self
            .pipeline
            .as_mut()
            .and_then(LoaderDocumentPipeline::SchedulerMut)
        {
            scheduler.BeginTaskTurn(true);
        }
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        let loader = &mut self.loader;
        let mut result = None;
        adapter.WithScriptLoadClient(&mut |client| {
            result = Some(pipeline.ParseSuppliedDocument(
                loader,
                source,
                chunk_size,
                token_budget,
                client,
            ));
        });
        result.expect("adapter must provide the script load client")?;
        self.document_started = true;
        Ok(LoaderEffect::DocumentStarted)
    }

    pub fn FinishSuppliedStyleSheets(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
    ) -> io::Result<()> {
        let pipeline = self.pipeline.as_mut().expect("document pipeline installed");
        let mut result = None;
        adapter.WithScriptLoadClient(&mut |client| {
            result = Some(pipeline.FinishSuppliedStyleSheets(client));
        });
        result.expect("adapter must provide the script load client")
    }

    pub fn FinishSuppliedLoad(&mut self, adapter: &mut dyn LoaderDocumentAdapter) {
        let finished_navigation = self.loader.NavigationState();
        if let Some((scheduler, _)) = self
            .pipeline
            .as_mut()
            .and_then(LoaderDocumentPipeline::SchedulerMut)
        {
            scheduler.ConsumeTaskBudget();
        }
        adapter.FinishLoad(self.pipeline.as_mut().expect("document pipeline installed"));
        finished_navigation.SetSentDidFinishLoad();
    }

    /// Polling commits the final response URL into this navigation context. Page
    /// receives the response once and routes the commit to its external clients.
    pub fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.loader.PollResponse()
    }

    pub fn CommitURL(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
        url: String,
    ) -> io::Result<LoaderEffect> {
        let effect = self.ApplyMutation(LoaderMutation::CommitURL(url.clone()))?;
        self.EnsureDocumentInitialized(adapter, &url)?;
        adapter.CommitURL(&url);
        let navigation = self.loader.NavigationState();
        adapter.InitializeWindowNavigation(navigation);
        Ok(effect)
    }

    fn EnsureDocumentInitialized(
        &mut self,
        adapter: &mut dyn LoaderDocumentAdapter,
        url: &str,
    ) -> io::Result<()> {
        if !self.document_initialized {
            if let Some(installation) =
                adapter.InitializeDocument(url, self.resources.clone(), self.DocumentOwners())?
            {
                self.script_executor = installation.script_executor;
                if let (Some(executor), Some(wake)) = (&self.script_executor, &self.wake_callback) {
                    executor.SetModuleCompilationWake(Some(wake.clone()));
                }
            }
            self.document_initialized = true;
        }
        Ok(())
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

    pub fn Resources(&self) -> Rc<ResourceEngine> {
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
        let resources = Rc::new(ResourceEngine::new(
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

        let resources = Rc::new(ResourceEngine::new(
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
