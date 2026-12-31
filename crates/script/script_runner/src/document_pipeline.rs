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
//! script through the pipeline's own `ScriptHost`. A parser-blocking script
//! still runs mid-parse, inside `PumpDocument`.
use crate::{
    dynamic_scripts,
    script_scheduler::{self, ScriptLoadClient, ScriptScheduler},
};
use document_resources::DocumentResourceFetcher;
use dom::DOM;
use javascript::javascript_runtime::{JavaScriptException, JavaScriptRealm, JavaScriptRuntime};
use javascript::script_engine::ScriptExecutor;
use loader::document_loader::{DocumentLoadBudget, DocumentLoadProgress, DocumentParserDriver};
use loader::fetch::IResourceFetchEngine;
use std::{
    cell::RefCell,
    io,
    rc::{Rc, Weak},
};
use webapi::dom_bindings::DOMJavaScriptBindings;

type Client = Rc<RefCell<dyn ScriptLoadClient>>;

/// The Window chosen by DocumentLoader::InitializeWindow. Its services
/// stay together across parser calls, including a reused initial Window.
pub trait ScriptLoadingHost: loader::LoaderScriptExecutor {
    fn ScriptLoadClient(&self) -> Client;
    fn Executor(&self) -> &dyn ScriptExecutor;
    fn Bindings(&self) -> Rc<RefCell<DOMJavaScriptBindings>>;
    fn InstallDynamicScriptHooks(&self, dynamic: &Rc<dynamic_scripts::DynamicScriptTasks>);
    fn DispatchLoadEvent(&self, scheduler: &mut ScriptScheduler);
}

pub enum ParserClient {
    Frame(Client),
    Window {
        window: Weak<dyn ScriptLoadingHost>,
        pending_host_errors: Option<Rc<dyn Fn() -> Vec<JavaScriptException>>>,
    },
}

/// A live navigation without script or subresource discovery. The loader
/// still owns the streaming parser and the frame receives parser progress.
pub struct HTMLParserServices(pub Client);

struct HTMLHost;
impl html_parser::HTMLParserHost for HTMLHost {
    fn HandleParserElement(&mut self, _: html_parser::ParserElementEvent<'_>) {}
}

impl loader::LoaderParserServices for HTMLParserServices {
    fn ScriptExecutor(&self) -> Option<loader::ScriptExecutor> {
        None
    }

    fn CreateDocumentPipeline(
        self: Box<Self>,
        document: Rc<RefCell<DOM>>,
        resources: Rc<dyn IResourceFetchEngine>,
        url: &str,
    ) -> io::Result<Box<dyn loader::LoaderDocumentPipeline>> {
        resources.Context().SetDocumentURL(url.to_owned());
        Ok(Box::new(DocumentPipeline::HTML(document, self.0)))
    }
}

pub struct ParserServices {
    pub resources: Rc<DocumentResourceFetcher>,
    pub client: ParserClient,
    pub render_blocking_media_matches: Rc<dyn Fn(&str) -> bool>,
}

impl loader::LoaderParserServices for ParserServices {
    fn ScriptExecutor(&self) -> Option<loader::ScriptExecutor> {
        match &self.client {
            ParserClient::Window { window, .. } => Some(window.clone()),
            ParserClient::Frame(_) => None,
        }
    }

    fn CreateDocumentPipeline(
        self: Box<Self>,
        document: Rc<RefCell<DOM>>,
        resources: Rc<dyn IResourceFetchEngine>,
        url: &str,
    ) -> io::Result<Box<dyn loader::LoaderDocumentPipeline>> {
        let pipeline = match self.client {
            ParserClient::Frame(client) => {
                let parser = script_scheduler::ParserResourceDiscovery::WithResourceEngine(
                    document,
                    resources,
                    self.resources,
                );
                parser.SetRenderBlockingMediaEvaluator(self.render_blocking_media_matches);
                parser.SetDocumentURL(url.to_owned());
                DocumentPipeline::Resource(parser, client)
            }
            ParserClient::Window {
                window,
                pending_host_errors,
            } => {
                let host = active_window(&window)?;
                let bindings = host.Bindings();
                resources.Context().SetDocumentURL(url.to_owned());
                let mut scheduler = ScriptScheduler::WithResourceEngine(
                    document.clone(),
                    bindings.clone(),
                    resources.clone(),
                    pending_host_errors,
                );
                scheduler.SetRenderBlockingMediaEvaluator(self.render_blocking_media_matches);
                scheduler.InstallResourceFetcher(self.resources)?;
                let dynamic = Rc::new(dynamic_scripts::DynamicScriptTasks::WithResourceEngine(
                    document,
                    bindings,
                    resources,
                    scheduler.StartedScripts(),
                    host.Executor().SupportsModules(),
                ));
                scheduler.InstallDynamicScripts(&dynamic)?;
                host.InstallDynamicScriptHooks(&dynamic);
                DocumentPipeline::Script { scheduler, window }
            }
        };
        Ok(Box::new(pipeline))
    }
}

fn active_window(window: &Weak<dyn ScriptLoadingHost>) -> io::Result<Rc<dyn ScriptLoadingHost>> {
    window
        .upgrade()
        .filter(|host| host.IsCurrent())
        .ok_or_else(|| io::Error::other("parser Window has detached"))
}

enum DocumentPipeline {
    Script {
        scheduler: ScriptScheduler,
        window: Weak<dyn ScriptLoadingHost>,
    },
    Resource(script_scheduler::ParserResourceDiscovery, Client),
    HTML(Rc<RefCell<DOM>>, Client),
}

impl DocumentPipeline {
    fn Scheduler(&self) -> Option<&ScriptScheduler> {
        match self {
            Self::Script { scheduler, .. } => Some(scheduler),
            Self::Resource(..) | Self::HTML(..) => None,
        }
    }
}

/// Borrow the selected Window and its current client only for this parser
/// step. A new Document cannot supply a client to the old scheduler.
fn run_script_step<T>(
    window: &Weak<dyn ScriptLoadingHost>,
    mut task: impl FnMut(
        &mut dyn JavaScriptRuntime,
        &JavaScriptRealm,
        &mut dyn ScriptLoadClient,
    ) -> io::Result<T>,
) -> io::Result<T> {
    let window = active_window(window)?;
    let client = window.ScriptLoadClient();
    let mut client = client.borrow_mut();
    let mut result = None;
    window
        .Executor()
        .WithRuntimeAndRealm(&mut |runtime, realm| {
            result = Some(task(runtime, realm, &mut *client));
        });
    result.expect("ScriptExecutor must invoke the task")
}

impl loader::LoaderDocumentPipeline for DocumentPipeline {
    fn RunsScripts(&self) -> bool {
        matches!(self, Self::Script { .. })
    }

    fn PumpModuleScripts(&mut self, limit: usize) -> io::Result<usize> {
        let Self::Script { scheduler, window } = self else {
            return Err(io::Error::other("module turn requires a script pipeline"));
        };
        let mut progressed = 0;
        active_window(window)?
            .Executor()
            .WithRuntimeAndRealm(&mut |runtime, realm| {
                progressed = scheduler.PumpModules(runtime, realm, limit);
            });
        Ok(progressed)
    }

    fn BeginDocument(&mut self, loader: &mut dyn DocumentParserDriver) -> io::Result<()> {
        match self {
            Self::Script { scheduler, window } => {
                let mut result = None;
                active_window(window)?
                    .Executor()
                    .WithRuntimeAndRealm(&mut |runtime, _| {
                        result = Some(scheduler.BeginDocumentLoader(loader, runtime));
                    });
                result.expect("ScriptExecutor must invoke the task")
            }
            Self::Resource(parser, _) => parser.BeginDocumentLoader(loader),
            Self::HTML(document, _) => BeginHTML(document, loader),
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
            Self::Resource(parser, _) => parser.HasPendingRenderBlockingStyleSheets(),
            Self::HTML(..) => false,
        }
    }

    fn DidBeginRendering(&self) {
        match self {
            Self::Script { scheduler, .. } => scheduler.DidBeginRendering(),
            Self::Resource(parser, _) => parser.DidBeginRendering(),
            Self::HTML(..) => {}
        }
    }
}

fn BeginHTML(document: &RefCell<DOM>, loader: &mut dyn DocumentParserDriver) -> io::Result<()> {
    loader.EnablePreloadScanning(false);
    loader.BeginParsing(document.borrow_mut().GetDocumentMut(), &mut HTMLHost)
}

fn PumpHTML(
    document: &RefCell<DOM>,
    loader: &mut dyn DocumentParserDriver,
    budget: DocumentLoadBudget,
    client: &mut dyn script_scheduler::ScriptLoadClient,
) -> io::Result<DocumentLoadProgress> {
    let mut host = HTMLHost;
    let progress = loader.Pump(document.borrow_mut().GetDocumentMut(), &mut host, budget)?;
    if progress.parser_made_progress {
        client.DidPumpParser();
    }
    if progress.parser.status == html_parser::html_parser::HTMLParserStatus::kWaitingForScript {
        loader.RunParserTask(
            document.borrow_mut().GetDocumentMut(),
            &mut host,
            &mut |parser| {
                parser.ResumeAfterScript();
                Ok(())
            },
        )?;
    }
    Ok(progress)
}

impl loader::ScriptHost for DocumentPipeline {
    fn PumpDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        budget: DocumentLoadBudget,
    ) -> io::Result<DocumentLoadProgress> {
        match self {
            Self::Script { scheduler, window } => {
                run_script_step(window, |runtime, realm, client| {
                    scheduler.PumpDocumentLoader(loader, budget, runtime, realm, client)
                })
            }
            Self::Resource(parser, client) => {
                parser.PumpDocumentLoader(loader, budget, &mut *client.borrow_mut())
            }
            Self::HTML(document, client) => {
                PumpHTML(document, loader, budget, &mut *client.borrow_mut())
            }
        }
    }

    fn PollDocumentCompletion(&mut self) -> io::Result<bool> {
        match self {
            Self::Script { scheduler, window } => {
                run_script_step(window, |runtime, realm, client| {
                    scheduler.PollParsingCompletion(runtime, realm, client)
                })
            }
            Self::Resource(parser, client) => parser.PollStyleSheets(&mut *client.borrow_mut()),
            Self::HTML(..) => Ok(true),
        }
    }

    fn ParseSuppliedDocument(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        match self {
            Self::Script { scheduler, window } => {
                run_script_step(window, |runtime, realm, client| {
                    scheduler.ParseDocumentWithLoader(
                        loader,
                        source,
                        chunk_size,
                        token_budget,
                        runtime,
                        realm,
                        client,
                    )
                })
            }
            Self::HTML(document, client) => {
                let budget = script_scheduler::SuppliedBudget(chunk_size, token_budget)?;
                BeginHTML(document, loader)?;
                let mut client = client.borrow_mut();
                script_scheduler::PumpSuppliedHTML(loader, source, budget, &mut |loader, budget| {
                    PumpHTML(document, loader, budget, &mut *client)
                })
            }
            Self::Resource(parser, client) => parser.ParseDocument(
                loader,
                source,
                chunk_size,
                token_budget,
                &mut *client.borrow_mut(),
            ),
        }
    }

    fn FinishSuppliedStyleSheets(&mut self) -> io::Result<()> {
        match self {
            Self::Script { scheduler, window } => {
                run_script_step(window, |runtime, realm, client| {
                    scheduler.FinishStyleSheets(None, runtime, realm, client)
                })
            }
            Self::Resource(parser, client) => parser.FinishStyleSheets(&mut *client.borrow_mut()),
            Self::HTML(..) => Ok(()),
        }
    }

    fn DispatchLoadEvent(&mut self) {
        if let Self::Script { scheduler, window } = self {
            if let Some(window) = window.upgrade().filter(|host| host.IsCurrent()) {
                window.DispatchLoadEvent(scheduler);
            }
        }
    }
}
