//! The assembly-side `loader::ScriptHost`: the committed document's parser
//! pipeline and the script execution it needs.
//!
//! Chromium keeps the HTMLDocumentParser's script runner
//! (core/script/html_parser_script_runner.cc), the Document's ScriptRunner
//! (core/script/script_runner.cc) and the parser's resource host next to the
//! script and style engines they call (ClassicScript::RunScript,
//! StyleSheetContents::ParseString). `loader::LoaderEngine` names none of
//! them: it owns this `DocumentPipeline` opaquely through
//! `loader::LoaderDocumentPipeline` and runs each parser step that may run
//! script through `LoaderScriptHost`, which lends the embedding's script
//! client for that one call (a parser-blocking script still runs mid-parse,
//! inside `PumpDocument`).
use crate::{dynamic_scripts, script_scheduler};
use loader::document_loader::{DocumentLoadBudget, DocumentLoadProgress, DocumentParserDriver};
use document_resources::DocumentResourceFetcher;
use dom::DOM;
use javascript::javascript_runtime::JavaScriptException;
use javascript::script_engine::{ScriptExecutor, ScriptExecutorHandle};
use loader::fetch::IResourceFetchEngine;
use std::{cell::RefCell, io, rc::Rc};
use loader::network::URLWakeCallback;
use webapi::dom_bindings::DOMJavaScriptBindings;

/// The Window's script executor as the Loader holds it (`loader::ScriptExecutor`).
pub struct LoaderExecutor(pub ScriptExecutorHandle);

impl loader::LoaderScriptExecutor for LoaderExecutor {
    fn SetModuleCompilationWake(&self, wake: Option<URLWakeCallback>) {
        self.0.SetModuleCompilationWake(wake);
    }
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
}

/// Hand the committed Window's executor to the Loader.
pub fn LoaderScriptExecutor(executor: ScriptExecutorHandle) -> loader::ScriptExecutor {
    Rc::new(LoaderExecutor(executor))
}

fn ExecutorHandle(executor: &loader::ScriptExecutor) -> ScriptExecutorHandle {
    executor
        .AsAny()
        .downcast_ref::<LoaderExecutor>()
        .expect("the Loader holds this crate's executor")
        .0
        .clone()
}

/// A live navigation without script or subresource discovery. The loader
/// still owns the streaming parser and the frame receives parser progress.
pub struct HTMLParserServices;

impl loader::LoaderParserServices for HTMLParserServices {
    fn HasScripts(&self) -> bool { false }
    fn IntoAny(self: Box<Self>) -> Box<dyn std::any::Any> { self }
}

impl html_parser::HTMLParserHost for HTMLParserServices {
    fn HandleParserElement(&mut self, _: html_parser::ParserElementEvent<'_>) {}
}

/// The embedding document's parser services: its resource clients
/// (LinkStyle, ImageLoader, FontFace), its script bindings when scripting is
/// enabled, and the media evaluator style resolution uses.
pub struct ParserServices {
    pub resources: Rc<DocumentResourceFetcher>,
    pub scripts: Option<LoaderScriptServices>,
    /// The embedding document owns the current media environment. The HTML
    /// loader uses the same evaluator as style resolution when deciding
    /// whether a parser-created sheet blocks first paint.
    pub render_blocking_media_matches: Rc<dyn Fn(&str) -> bool>,
}

impl loader::LoaderParserServices for ParserServices {
    fn HasScripts(&self) -> bool {
        self.scripts.is_some()
    }
    fn IntoAny(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

pub struct LoaderScriptServices {
    pub bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    pub pending_host_errors: Option<Rc<dyn Fn() -> Vec<JavaScriptException>>>,
}

/// The mutually-exclusive parsing pipeline for one opened document. Its
/// concrete scheduler/parser is created by `LoaderScriptHost` and retained by
/// LoaderEngine.
pub enum DocumentPipeline {
    Script {
        scheduler: script_scheduler::ScriptScheduler,
        executor: ScriptExecutorHandle,
    },
    Resource(script_scheduler::ParserResourceDiscovery),
    HTML(Rc<RefCell<DOM>>),
}

impl DocumentPipeline {
    /// This crate's pipeline behind the Loader's `LoaderDocumentPipeline`.
    pub fn Of(pipeline: &mut dyn loader::LoaderDocumentPipeline) -> &mut DocumentPipeline {
        pipeline
            .AsAnyMut()
            .downcast_mut::<DocumentPipeline>()
            .expect("the Loader holds this crate's pipeline")
    }

    pub fn Scheduler(&self) -> Option<&script_scheduler::ScriptScheduler> {
        match self {
            Self::Script { scheduler, .. } => Some(scheduler),
            Self::Resource(_) | Self::HTML(_) => None,
        }
    }

    /// The script schedule and the executor it runs against, for a
    /// script-enabled document (`LoaderEngine::RunScriptTaskTurn`).
    pub fn SchedulerMut(
        &mut self,
    ) -> Option<(&mut script_scheduler::ScriptScheduler, &dyn ScriptExecutor)> {
        match self {
            Self::Script {
                scheduler,
                executor,
            } => Some((scheduler, &**executor)),
            Self::Resource(_) | Self::HTML(_) => None,
        }
    }

    /// One module-script task step of `LoaderEngine::RunScriptTaskTurn` for a
    /// Window without host-owned task flushing (a child frame's Window):
    /// ScriptRunner's module fetch/compile progress in the executor's realm.
    /// Returns how many module steps progressed.
    pub fn PumpModuleScripts(
        pipeline: &mut dyn loader::LoaderDocumentPipeline,
        limit: usize,
    ) -> std::io::Result<usize> {
        let (scheduler, executor) = Self::Of(pipeline)
            .SchedulerMut()
            .expect("RunScriptTaskTurn runs a script pipeline");
        let mut progressed = 0;
        executor.WithRuntimeAndRealm(&mut |runtime, realm| {
            progressed = scheduler.PumpModules(runtime, realm, limit);
        });
        Ok(progressed)
    }
}

impl loader::LoaderDocumentPipeline for DocumentPipeline {
    fn AsAnyMut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn RunsScripts(&self) -> bool {
        matches!(self, Self::Script { .. })
    }

    fn BeginDocument(&mut self, loader: &mut dyn DocumentParserDriver) -> io::Result<()> {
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
            Self::HTML(document) => BeginHTML(document, loader),
        }
    }

    fn BeginTaskTurn(&mut self, nonblocking: bool) {
        if let Self::Script { scheduler, .. } = self {
            scheduler.BeginTaskTurn(nonblocking);
        }
    }

    fn HasTaskBudget(&self) -> bool {
        self.Scheduler()
            .is_none_or(script_scheduler::ScriptScheduler::HasTaskBudget)
    }

    fn ConsumeTaskBudget(&mut self) {
        if let Self::Script { scheduler, .. } = self {
            scheduler.ConsumeTaskBudget();
        }
    }

    fn HasPendingDynamicScripts(&self) -> bool {
        self.Scheduler()
            .is_some_and(script_scheduler::ScriptScheduler::HasPendingDynamicScripts)
    }

    fn StopModuleLoading(&self) {
        if let Some(scheduler) = self.Scheduler() {
            scheduler.StopModuleLoading();
        }
    }

    fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        match self {
            Self::Script { scheduler, .. } => scheduler.HasPendingRenderBlockingStyleSheets(),
            Self::Resource(parser) => parser.HasPendingRenderBlockingStyleSheets(),
            Self::HTML(_) => false,
        }
    }

    fn DidBeginRendering(&self) {
        match self {
            Self::Script { scheduler, .. } => scheduler.DidBeginRendering(),
            Self::Resource(parser) => parser.DidBeginRendering(),
            Self::HTML(_) => {}
        }
    }
}

/// What the Page or Frame supplies to the script pipeline: its script client
/// for each parser step, the Window hook for script-inserted scripts, and the
/// script-visible load event.
pub trait ScriptLoadingHost {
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

/// `loader::ScriptHost` over a Page or Frame `ScriptLoadingHost`.
pub struct LoaderScriptHost<'h>(pub &'h mut dyn ScriptLoadingHost);

impl LoaderScriptHost<'_> {
    fn WithClient<R>(
        &mut self,
        mut task: impl FnMut(&mut dyn script_scheduler::ScriptLoadClient) -> R,
    ) -> R {
        let mut result = None;
        self.0.WithScriptLoadClient(&mut |client| {
            result = Some(task(client));
        });
        result.expect("host must provide the script load client")
    }
}

fn BeginHTML(document: &RefCell<DOM>, loader: &mut dyn DocumentParserDriver) -> io::Result<()> {
    loader.EnablePreloadScanning(false);
    loader.BeginParsing(document.borrow_mut().GetDocumentMut(), &mut HTMLParserServices)
}

fn PumpHTML(
    document: &RefCell<DOM>,
    loader: &mut dyn DocumentParserDriver,
    budget: DocumentLoadBudget,
    client: &mut dyn script_scheduler::ScriptLoadClient,
) -> io::Result<DocumentLoadProgress> {
    let mut host = HTMLParserServices;
    let progress = loader.Pump(document.borrow_mut().GetDocumentMut(), &mut host, budget)?;
    if progress.parser_made_progress {
        client.DidPumpParser();
    }
    if progress.parser.status == html_parser::html_parser::HTMLParserStatus::kWaitingForScript {
        loader.RunParserTask(document.borrow_mut().GetDocumentMut(), &mut host, &mut |parser| {
            parser.ResumeAfterScript();
            Ok(())
        })?;
    }
    Ok(progress)
}

impl loader::ScriptHost for LoaderScriptHost<'_> {
    fn CreateDocumentPipeline(
        &mut self,
        document: Rc<RefCell<DOM>>,
        services: loader::ParserServices,
        resources: Rc<dyn IResourceFetchEngine>,
        executor: Option<loader::ScriptExecutor>,
        url: &str,
    ) -> io::Result<Box<dyn loader::LoaderDocumentPipeline>> {
        let services = services.IntoAny();
        if services.is::<HTMLParserServices>() {
            if executor.is_some() {
                return Err(io::Error::other("HTML-only parser cannot run a Window"));
            }
            resources.Context().SetDocumentURL(url.to_owned());
            return Ok(Box::new(DocumentPipeline::HTML(document)));
        }
        let services = *services.downcast::<ParserServices>()
            .expect("the Loader holds this crate's parser services");
        let executor = executor.as_ref().map(ExecutorHandle);
        let render_blocking_media_matches = services.render_blocking_media_matches.clone();
        if let Some(executor) = executor {
            let script_services = services.scripts.ok_or_else(|| {
                io::Error::other("script-enabled LoaderEngine requires script services")
            })?;
            resources.Context().SetDocumentURL(url.to_owned());
            let mut scheduler = script_scheduler::ScriptScheduler::WithResourceEngine(
                document.clone(),
                script_services.bindings.clone(),
                resources.clone(),
                script_services.pending_host_errors,
            );
            scheduler.SetRenderBlockingMediaEvaluator(render_blocking_media_matches);
            scheduler.InstallResourceFetcher(services.resources)?;
            let dynamic = Rc::new(dynamic_scripts::DynamicScriptTasks::WithResourceEngine(
                document,
                script_services.bindings,
                resources,
                scheduler.StartedScripts(),
                executor.SupportsModules(),
            ));
            scheduler.InstallDynamicScripts(&dynamic)?;
            self.0.InstallDynamicScriptHooks(&dynamic);
            Ok(Box::new(DocumentPipeline::Script {
                scheduler,
                executor,
            }))
        } else {
            let parser = script_scheduler::ParserResourceDiscovery::WithResourceEngine(
                document,
                resources,
                services.resources,
            );
            parser.SetRenderBlockingMediaEvaluator(render_blocking_media_matches);
            parser.SetDocumentURL(url.to_owned());
            Ok(Box::new(DocumentPipeline::Resource(parser)))
        }
    }

    fn PumpDocument(
        &mut self,
        pipeline: &mut dyn loader::LoaderDocumentPipeline,
        loader: &mut dyn DocumentParserDriver,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress> {
        let pipeline = DocumentPipeline::Of(pipeline);
        self.WithClient(|client| match &mut *pipeline {
            DocumentPipeline::Script {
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
            DocumentPipeline::Resource(parser) => parser.PumpDocumentLoader(loader, budget, client),
            DocumentPipeline::HTML(document) => PumpHTML(document, loader, budget, client),
        })
    }

    fn PollDocumentCompletion(&mut self, pipeline: &mut dyn loader::LoaderDocumentPipeline) -> io::Result<bool> {
        let pipeline = DocumentPipeline::Of(pipeline);
        self.WithClient(|client| match &mut *pipeline {
            DocumentPipeline::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    result = Some(scheduler.PollParsingCompletion(runtime, realm, client));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            DocumentPipeline::Resource(parser) => parser.PollStyleSheets(client),
            DocumentPipeline::HTML(_) => Ok(true),
        })
    }

    fn ParseSuppliedDocument(
        &mut self,
        pipeline: &mut dyn loader::LoaderDocumentPipeline,
        loader: &mut dyn DocumentParserDriver,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        let pipeline = DocumentPipeline::Of(pipeline);
        self.WithClient(|client| match &mut *pipeline {
            DocumentPipeline::Script {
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
            DocumentPipeline::HTML(document) => {
                let budget = script_scheduler::SuppliedBudget(chunk_size, token_budget)?;
                BeginHTML(document, loader)?;
                script_scheduler::PumpSuppliedHTML(loader, source, budget, &mut |loader, budget| {
                    PumpHTML(document, loader, budget, client)
                })
            }
            DocumentPipeline::Resource(parser) => {
                parser.ParseDocument(loader, source, chunk_size, token_budget, client)
            }
        })
    }

    fn FinishSuppliedStyleSheets(&mut self, pipeline: &mut dyn loader::LoaderDocumentPipeline) -> io::Result<()> {
        let pipeline = DocumentPipeline::Of(pipeline);
        self.WithClient(|client| match &mut *pipeline {
            DocumentPipeline::Script {
                scheduler,
                executor,
            } => {
                let mut result = None;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    result = Some(scheduler.FinishStyleSheets(None, runtime, realm, client));
                });
                result.expect("ScriptExecutor must invoke the task")
            }
            DocumentPipeline::Resource(parser) => parser.FinishStyleSheets(client),
            DocumentPipeline::HTML(_) => Ok(()),
        })
    }

    fn DispatchLoadEvent(&mut self, pipeline: &mut dyn loader::LoaderDocumentPipeline) {
        if let DocumentPipeline::Script {
            scheduler,
            executor,
        } = DocumentPipeline::Of(pipeline)
        {
            self.0.DispatchLoadEvent(scheduler, &**executor);
        }
    }
}
