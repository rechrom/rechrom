#![allow(non_snake_case)]
//! Page's connected-subtree script tasks over the existing persistent DOM.
use crate::classic_pending_script::{ClassicPendingScript, ClassicSource};
use crate::script_scheduler::ScriptLoadClient;
use loader::document_loader::ResolveUrl;
use dom::{Document, DOM};
use html_parser::html_parser::ParserScript;
use javascript::javascript_runtime::{JavaScriptRealm, JavaScriptRuntime};
use loader::fetch::IResourceFetchEngine;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    io,
    rc::Rc,
};
use loader::network::{RequestDestination, URLLoader, URLRequest};
use webapi::dom_bindings::{DOMJavaScriptBindings, EventListenerInvocation, EventPhase};
use webapi::realm_global::WindowJavaScriptBindings;

// Preparation reserves a script while its resource is still loading. Execution
// is claimed separately, shared by parser and dynamic queues, before entering
// JS: a pending registration must not execute a parser script a second time.
#[derive(Default)]
pub struct StartedScriptRegistry {
    prepared: HashSet<u64>,
    executed: HashSet<u64>,
    // Both parser and dynamically inserted classic scripts consume the
    // Document's preload by the fetcher's full request identity and encoding.
    pub(crate) preloads: HashMap<(u64, &'static str), ClassicSource>,
}
impl StartedScriptRegistry {
    pub fn contains(&self, id: &u64) -> bool {
        self.prepared.contains(id)
    }
    pub fn insert(&mut self, id: u64) -> bool {
        self.prepared.insert(id)
    }
    pub fn ClaimExecution(&mut self, id: u64) -> bool {
        self.prepared.insert(id);
        self.executed.insert(id)
    }
}
pub type StartedScripts = Rc<RefCell<StartedScriptRegistry>>;
pub struct DynamicScriptTasks {
    document: Rc<RefCell<DOM>>,
    bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    resource_engine: Rc<dyn IResourceFetchEngine>,
    current_url: String,
    base_url: RefCell<String>,
    started: StartedScripts,
    supports_modules: bool,
    modules: RefCell<Rc<document_resources::ModuleResources>>,
    resources: RefCell<HashMap<u64, ClassicPendingScript>>,
    render_blocking_scripts: RefCell<
        HashMap<u64, Rc<dom::render_blocking_resource_manager::ScriptRenderBlockingRegistration>>,
    >,
    prepared_classic_sources: RefCell<HashMap<u64, io::Result<ClassicSource>>>,
    registrations: RefCell<VecDeque<u64>>,
    // ScriptLoader::PrepareScript's "immediately" scripts (inline classic,
    // not parser-inserted), with the source text captured at preparation
    // (script_loader.cc PrepareScript: source text is the child text
    // content). The insertion's scoped emitter executes them right after
    // the mutation (ExecuteImmediateScripts); an insertion without one
    // posts them with the other prepared tasks.
    immediate_scripts: RefCell<VecDeque<(u64, String)>>,
    pending_modules: RefCell<HashSet<u64>>,
    pending_host_errors:
        RefCell<Option<Rc<dyn Fn() -> Vec<javascript::javascript_runtime::JavaScriptException>>>>,
}
#[derive(PartialEq, Eq)]
enum Kind {
    Skip,
    Classic,
    Module,
}
fn KindFor(tree: &Document, node: usize, modules: bool) -> Kind {
    let element = tree.Node(node);
    if !element.IsHTMLElement("script") {
        return Kind::Skip;
    }
    let kind = element
        .FindAttribute("type")
        .map_or("", |a| a.value.as_str())
        .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
        .to_ascii_lowercase();
    if kind == "module" {
        return if modules { Kind::Module } else { Kind::Skip };
    }
    if !matches!(
        kind.as_str(),
        "" | "text/javascript"
            | "application/javascript"
            | "text/ecmascript"
            | "application/ecmascript"
    ) || (modules && element.FindAttribute("nomodule").is_some())
    {
        Kind::Skip
    } else {
        Kind::Classic
    }
}
fn AppendText(tree: &Document, node: usize, text: &mut String) {
    let element = tree.Node(node);
    if element.Type() == dom::persistent_document::DOMNodeType::kText {
        text.push_str(element.Data());
    }
    for &child in element.Children() {
        AppendText(tree, child, text);
    }
}
impl DynamicScriptTasks {
    pub fn new(
        document: Rc<RefCell<DOM>>,
        bindings: Rc<RefCell<DOMJavaScriptBindings>>,
        loader: Rc<RefCell<dyn URLLoader>>,
        current_url: String,
        started: StartedScripts,
        supports_modules: bool,
    ) -> Self {
        let resource_engine = loader::fetch::resource_fetch_engine_with_transport(loader, current_url.clone());
        Self::WithResourceEngine(
            document,
            bindings,
            resource_engine,
            started,
            supports_modules,
        )
    }

    pub fn WithResourceEngine(
        document: Rc<RefCell<DOM>>,
        bindings: Rc<RefCell<DOMJavaScriptBindings>>,
        resource_engine: Rc<dyn IResourceFetchEngine>,
        started: StartedScripts,
        supports_modules: bool,
    ) -> Self {
        let current_url = resource_engine.Context().DocumentURL();
        let modules = Rc::new(document_resources::ModuleResources::WithResourceEngine(
            resource_engine.clone(),
            document_resources::ScriptFetchOptions::ForDocument(
                document.borrow().GetDocument().ContentSecurityPolicy(),
            ),
        ));
        Self {
            document,
            bindings,
            resource_engine,
            base_url: RefCell::new(current_url.clone()),
            current_url,
            started,
            supports_modules,
            modules: RefCell::new(modules),
            resources: RefCell::new(HashMap::new()),
            render_blocking_scripts: RefCell::new(HashMap::new()),
            prepared_classic_sources: RefCell::new(HashMap::new()),
            registrations: RefCell::new(VecDeque::new()),
            immediate_scripts: RefCell::new(VecDeque::new()),
            pending_modules: RefCell::new(HashSet::new()),
            pending_host_errors: RefCell::new(None),
        }
    }
    pub fn OwnsDocument(&self, document: &Rc<RefCell<DOM>>) -> bool {
        Rc::ptr_eq(&self.document, document)
    }
    pub fn SharesStartedScripts(&self, started: &StartedScripts) -> bool {
        Rc::ptr_eq(&self.started, started)
    }
    pub fn SetBaseURL(&self, base: String) {
        *self.base_url.borrow_mut() = base;
    }
    pub fn SetModuleResources(&self, modules: Rc<document_resources::ModuleResources>) {
        *self.modules.borrow_mut() = modules;
    }
    pub fn PendingLoads(&self) -> usize {
        self.resources.borrow().len()
            + self.immediate_scripts.borrow().len()
            + self.pending_modules.borrow().len()
            + self.prepared_classic_sources.borrow().len()
    }
    pub fn SetPendingHostErrors(
        &self,
        source: Rc<dyn Fn() -> Vec<javascript::javascript_runtime::JavaScriptException>>,
    ) {
        *self.pending_host_errors.borrow_mut() = Some(source);
    }
    fn ReportHostErrors(&self, client: &Rc<RefCell<dyn ScriptLoadClient>>) {
        let source = self.pending_host_errors.borrow().clone();
        if let Some(source) = source {
            for error in source() {
                client.borrow_mut().DidReportScriptError(&error);
            }
        }
    }
    // cpp: browser/browser.cc:1575-1580,1591-1613
    // Called after Page applies a mutation and its notification. The caller
    // supplies the live arena it already borrows; no second Document borrow.
    // Scripts installed through innerHTML have prepare_scripts=false.
    pub fn PrepareConnectedScript(
        &self,
        tree: &Document,
        node: usize,
        prepare_scripts: bool,
    ) -> io::Result<()> {
        let mut root = node;
        while let Some(parent) = tree.Node(root).Parent() {
            root = parent;
        }
        if tree.Node(root).Type() != dom::persistent_document::DOMNodeType::kDocument {
            return Ok(());
        }
        let id = tree.Node(node).Id();
        let kind = KindFor(tree, node, self.supports_modules);
        if prepare_scripts
            && root == tree.Root()
            && kind != Kind::Skip
            && !self.started.borrow().contains(&id)
        {
            let mut text = String::new();
            AppendText(tree, node, &mut text);
            let src = tree
                .Node(node)
                .FindAttribute("src")
                .map_or("", |a| a.value.as_str());
            if !src.is_empty() || !text.is_empty() {
                self.started.borrow_mut().insert(id);
                // script_loader.cc ScriptLoader::PrepareScript, step 31:
                // a classic script without src that is not parser-inserted
                // runs "immediately" (ScriptSchedulingType::kImmediate ->
                // PendingScript::ExecuteScriptBlock), inside the insertion's
                // post-insertion steps (HTMLScriptElement::
                // DidNotifySubtreeInsertionsToDocument ->
                // ScriptLoader::DidNotifySubtreeInsertionsToDocument).
                if kind == Kind::Classic && src.is_empty() {
                    self.immediate_scripts.borrow_mut().push_back((id, text));
                    return Ok(());
                }
                if kind == Kind::Module {
                    let options = document_resources::ScriptFetchOptions::ForElement(
                        tree, node, document_resources::ParserDisposition::NotParserInserted,
                    );
                    if src.is_empty() {
                        self.modules.borrow().StartInlineScript(
                            &options,
                            id,
                            &text,
                            &self.current_url,
                            &self.base_url.borrow(),
                        );
                    } else {
                        self.modules.borrow().StartExternalScript(
                            &options,
                            id,
                            &ResolveUrl(&self.base_url.borrow(), src)?,
                            &self.current_url,
                        );
                    }
                    self.pending_modules.borrow_mut().insert(id);
                } else {
                    self.StartScriptLoad(tree, node, src)?;
                }
                // Dynamic scripts have no implicit parser-inserted blocker.
                if (kind == Kind::Module || !src.is_empty())
                    && tree.Node(node).FindAttribute("blocking").is_some_and(|a| {
                        dom::render_blocking_resource_manager::HasRenderBlockingToken(&a.value)
                    })
                {
                    if let Some(manager) = tree.GetRenderBlockingResourceManager() {
                        if let Some(registration) = dom::render_blocking_resource_manager::ScriptRenderBlockingRegistration::Register(&manager, dom::render_blocking_resource_manager::ScriptOwner(id), dom::render_blocking_resource_manager::ScriptRenderBlockingKind::Other) {
                            self.render_blocking_scripts.borrow_mut().insert(id, registration);
                        }
                    }
                }
                self.registrations.borrow_mut().push_back(id);
            }
        }
        Ok(())
    }
    pub fn PrepareConnectedScripts(
        &self,
        tree: &Document,
        node: usize,
        prepare_scripts: bool,
    ) -> io::Result<()> {
        self.PrepareConnectedScript(tree, node, prepare_scripts)?;
        for &child in tree.Node(node).Children() {
            self.PrepareConnectedScripts(tree, child, prepare_scripts)?;
        }
        Ok(())
    }
    // cpp: browser/browser.cc:1427-1439
    fn StartScriptLoad(&self, tree: &Document, node: usize, src: &str) -> io::Result<()> {
        let id = tree.Node(node).Id();
        if src.is_empty() || self.resources.borrow().contains_key(&id) {
            return Ok(());
        }
        let request = URLRequest {
            url: ResolveUrl(&self.base_url.borrow(), src)?,
            referrer: self.current_url.clone(),
            destination: RequestDestination::kScript,
            defer: loader::network::RequestDefer::Lazy,
            ..Default::default()
        };
        let pending = ClassicPendingScript {
            encoding: ClassicPendingScript::EncodingFor(tree, node),
            resource: document_resources::ScriptFetchOptions::ForElement(
                tree, node, document_resources::ParserDisposition::NotParserInserted,
            ).Fetch(self.resource_engine.as_ref(), request),
        };
        self.resources.borrow_mut().insert(id, pending);
        Ok(())
    }
    // cpp: browser/browser.cc:1441-1451
    fn ScriptReady(&self, id: u64) -> bool {
        let owner = self.document.borrow();
        let tree = owner.GetDocument();
        if let Some(index) = tree.FindNodeById(id) {
            if KindFor(tree, index, self.supports_modules) == Kind::Module {
                return self.modules.borrow().ScriptReady(id);
            }
        }
        if let Some(index) = tree.FindNodeById(id) {
            let src = tree
                .Node(index)
                .FindAttribute("src")
                .map_or("", |a| a.value.as_str());
            if !src.is_empty() && self.StartScriptLoad(tree, index, src).is_err() {
                return true;
            }
        }
        self.resources
            .borrow_mut()
            .get_mut(&id)
            .is_none_or(|p| p.resource.Poll())
    }
    // Blink's ScriptLoader uses ClassicPendingScript for both parser and
    // dynamic external scripts. Loading/compilation gates readiness, while
    // execution and its checkpoint remain in the original task queue.
    fn PreparedScriptReady(
        &self,
        id: u64,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> bool {
        if self.started.borrow().executed.contains(&id) {
            return true;
        }
        if !self.prepared_classic_sources.borrow().contains_key(&id) {
            if !self.ScriptReady(id) {
                return false;
            }
            let external_classic = {
                let owner = self.document.borrow();
                let tree = owner.GetDocument();
                tree.FindNodeById(id).is_some_and(|index| {
                    KindFor(tree, index, self.supports_modules) == Kind::Classic
                        && tree
                            .Node(index)
                            .FindAttribute("src")
                            .is_some_and(|a| !a.value.is_empty())
                })
            };
            if !external_classic {
                return true;
            }
            let source = self.ScriptSource(id);
            self.prepared_classic_sources
                .borrow_mut()
                .insert(id, source);
        }
        match self.prepared_classic_sources.borrow().get(&id).unwrap() {
            Ok((source, name)) => runtime.PrepareSharedClassicScript(realm, source, name),
            Err(_) => true,
        }
    }
    // cpp: browser/browser.cc:1469-1499
    fn ScriptSource(&self, id: u64) -> io::Result<ClassicSource> {
        if let Some(source) = self.prepared_classic_sources.borrow_mut().remove(&id) {
            return source;
        }
        let (src, inline) = {
            let owner = self.document.borrow();
            let tree = owner.GetDocument();
            let index = tree
                .FindNodeById(id)
                .ok_or_else(|| io::Error::other("parser script node disappeared"))?;
            let src = tree
                .Node(index)
                .FindAttribute("src")
                .map_or_else(String::new, |a| a.value.clone());
            let mut text = String::new();
            if src.is_empty() {
                AppendText(tree, index, &mut text);
            } else {
                self.StartScriptLoad(tree, index, &src)?;
            }
            (src, text)
        };
        if src.is_empty() {
            return Ok((inline.into(), self.current_url.clone()));
        }
        // Readiness started and polled this request before scheduling execution.
        let mut pending = self
            .resources
            .borrow_mut()
            .remove(&id)
            .expect("started external script has a pending load");
        if !pending.resource.Poll() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "script is not ready",
            ));
        }
        pending.ConsumeSource(&self.started, || ResolveUrl(&self.base_url.borrow(), &src))
    }
    // cpp: browser/browser.cc:1615-1643
    /// Returns the event PendingScript::ExecuteScriptBlockInternal
    /// (pending_script.cc:233-238, 336-338) fires at the element afterwards:
    /// error for a null script (failed fetch), load for an external script
    /// that ran, none for an inline one.
    fn RunScript(
        &self,
        id: u64,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &Rc<RefCell<dyn ScriptLoadClient>>,
    ) -> Option<&'static str> {
        self.started.borrow_mut().insert(id);
        self.pending_modules.borrow_mut().remove(&id);
        self.render_blocking_scripts.borrow_mut().remove(&id);
        let (kind, external) = {
            let owner = self.document.borrow();
            let tree = owner.GetDocument();
            let index = tree.FindNodeById(id);
            (
                index.map_or(Kind::Skip, |i| KindFor(tree, i, runtime.SupportsModules())),
                index.is_some_and(|i| tree.Node(i).FindAttribute("src").is_some()),
            )
        };
        let module_source = if kind == Kind::Module {
            match self.modules.borrow().ScriptModule(id) {
                Ok(module) => Some(module),
                Err(document_resources::ModuleLoadError::Compilation(error)) => {
                    client.borrow_mut().DidReportScriptError(&error);
                    return external.then_some("load");
                }
                Err(document_resources::ModuleLoadError::Resource { url, message }) => {
                    client.borrow_mut().DidFailResource(&url, &message);
                    return Some("error");
                }
            }
        } else {
            None
        };
        let (source, name) = if let Some(module) = &module_source {
            (module.source.clone().into(), module.url.clone())
        } else {
            match self.ScriptSource(id) {
                Ok(source) => source,
                Err(error) => {
                    self.resources.borrow_mut().remove(&id);
                    client
                        .borrow_mut()
                        .DidFailResource(&self.current_url, &error.to_string());
                    return Some("error");
                }
            }
        };
        let mut trace = browser_tracing::span("javascript", "DynamicScriptExecute");
        trace.set("script_node", id as f64);
        trace.set("source_bytes", source.len() as f64);
        trace.set("module", (kind == Kind::Module) as u8 as f64);
        browser_tracing::instant_with_text(
            "javascript",
            "DynamicScriptSource",
            &name,
            &[
                ("script_node", id as f64),
                ("source_bytes", source.len() as f64),
            ],
        );
        // No Document, service state, Window or client borrow survives Evaluate.
        self.bindings
            .borrow_mut()
            .SetCurrentScript(if kind == Kind::Classic { id } else { 0 });
        let started = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        // PendingScript::ExecuteScriptBlockInternal, spec step 4: an
        // external script neutralizes its Document's destructive
        // document.write while it runs (IgnoreDestructiveWriteCount-
        // Incrementer).
        let ignore_destructive_writes = external
            .then(|| self.document.borrow().GetDocument().EnterIgnoreDestructiveWrite());
        // The realm's Modulator serves import() from classic scripts too.
        let modulator: Rc<dyn javascript::javascript_runtime::JavaScriptModuleResolver> =
            self.modules.borrow().clone();
        runtime.EnsureModuleResolver(realm, modulator);
        let result = match kind {
            Kind::Classic => runtime.Evaluate(realm, &source, &name),
            Kind::Skip => Default::default(),
            Kind::Module => {
                let modules = self.modules.borrow().clone();
                runtime.EvaluateCompiledModule(
                    realm,
                    module_source.as_ref().unwrap().module.as_ref().unwrap(),
                    &name,
                    Some(modules.ResolverForScript(id)),
                )
            }
        };
        drop(ignore_destructive_writes);
        if let Some(started) = started {
            eprintln!(
                "dynamic-script-profile id={id} source={name:?} bytes={} ms={:.3} exception={:?}",
                source.len(),
                started.elapsed().as_secs_f64() * 1000.0,
                result
                    .exception
                    .as_ref()
                    .map(|exception| &exception.message)
            );
        }
        self.ReportHostErrors(client);
        crate::script_execution::ReportScriptException(&result, runtime, realm, &mut |error| {
            client.borrow_mut().DidReportScriptError(error);
        });
        // The microtask checkpoint runs inside RunScript's
        // V8RunMicrotasksScope (v8_script_runner.cc:497), before
        // PendingScript::ExecuteScriptBlockInternal pops currentScript
        // (pending_script.cc:312-316).
        runtime.PerformMicrotaskCheckpoint();
        self.bindings.borrow_mut().SetCurrentScript(0);
        self.ReportHostErrors(client);
        for error in runtime.TakePendingExceptions(realm) {
            client.borrow_mut().DidReportScriptError(&error);
        }
        client.borrow_mut().DidExecuteScript(
            ParserScript {
                node_id: id,
                ..Default::default()
            },
            &name,
            result.Succeeded(),
        );
        (external && kind != Kind::Skip).then_some("load")
    }
    pub fn HasImmediateScripts(&self) -> bool {
        !self.immediate_scripts.borrow().is_empty()
    }

    /// PendingScript::ExecuteScriptBlock (pending_script.cc) for the
    /// "immediately" scripts the insertion just prepared, run by the
    /// insertion's scoped emitter with the caller's host runtime once the
    /// DOM mutation completed (ScriptLoader::PrepareScript step 31's
    /// kImmediate: ScriptLoader::DidNotifySubtreeInsertionsToDocument runs
    /// inside the insertion, before the inserting call returns). The script
    /// is evaluated in its Window's `realm` with document.currentScript set
    /// to the element and restored afterwards (PendingScript::
    /// ExecuteScriptBlockInternal: Document::PushCurrentScript /
    /// PopCurrentScript around ClassicScript::RunScript). The
    /// microtask checkpoint is not performed: the inserting script is still
    /// on the stack (HTML "clean up after running script"). An uncaught
    /// exception is reported, never rethrown to the inserting caller; an
    /// inline script fires no load event.
    pub fn ExecuteImmediateScripts(
        &self,
        runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&javascript::javascript_runtime::JavaScriptException),
    ) {
        loop {
            let Some((id, source)) = self.immediate_scripts.borrow_mut().pop_front() else {
                break;
            };
            // A script already executed (or claimed by another route) is
            // not run twice (ScriptLoader's already-started flag).
            if !self.started.borrow_mut().ClaimExecution(id) {
                continue;
            }
            // ExecuteScriptBlock step 1: a script moved out of its
            // preparation-time Document, or removed, does not run.
            let connected = {
                let owner = self.document.borrow();
                let tree = owner.GetDocument();
                tree.FindNodeById(id).is_some_and(|index| {
                    let mut root = index;
                    while let Some(parent) = tree.Node(root).Parent() {
                        root = parent;
                    }
                    root == tree.Root()
                })
            };
            if !connected {
                continue;
            }
            let mut trace = browser_tracing::span("javascript", "DynamicScriptExecute");
            trace.set("script_node", id as f64);
            trace.set("source_bytes", source.len() as f64);
            trace.set("immediate", 1.0);
            let previous_script = self.bindings.borrow().CurrentScriptId();
            self.bindings.borrow_mut().SetCurrentScript(id);
            let units: Vec<u16> = source.encode_utf16().collect();
            let name = self.current_url.clone();
            let mut exception = None;
            let entered = runtime.WithRealm(realm, &mut |host| {
                let result = host.EvaluateClassicScript(&units, &name);
                exception = if let Some(thrown) = &result.thrown {
                    let diagnostic = host.ExceptionMessage(thrown);
                    let location = diagnostic.location;
                    Some(javascript::javascript_runtime::JavaScriptException {
                        message: String::from_utf16_lossy(&diagnostic.message),
                        source_name: location
                            .as_ref()
                            .map_or_else(|| name.clone(), |location| location.source_name.clone()),
                        line: location.as_ref().map_or(0, |location| location.line),
                        column: location.as_ref().map_or(0, |location| location.column),
                        ..Default::default()
                    })
                } else {
                    result.exception
                };
            });
            self.bindings.borrow_mut().SetCurrentScript(previous_script);
            drop(trace);
            if let Err(error) = entered {
                report_error(&error);
            }
            if let Some(error) = &exception {
                report_error(error);
            }
        }
    }

    // cpp: browser/browser.cc:1599-1608
    // Flush after the outer host invocation releases its Window borrow. Loads
    // already began at the mutation point, before execution returns to JS.
    pub fn EnqueuePreparedTasks(
        self: &Rc<Self>,
        window: &Rc<RefCell<WindowJavaScriptBindings>>,
        client: Rc<RefCell<dyn ScriptLoadClient>>,
    ) {
        // Immediate scripts whose insertion ran without a scoped emitter
        // (no script runtime at the insertion point) keep the posted-task
        // fallback, ahead of the scripts prepared after them.
        {
            let leftovers: Vec<u64> = self
                .immediate_scripts
                .borrow_mut()
                .drain(..)
                .map(|(id, _)| id)
                .collect();
            let mut registrations = self.registrations.borrow_mut();
            for id in leftovers.into_iter().rev() {
                registrations.push_front(id);
            }
        }
        loop {
            let Some(id) = self.registrations.borrow_mut().pop_front() else {
                break;
            };
            let ready = Rc::downgrade(self);
            let run = Rc::downgrade(self);
            let report = Rc::downgrade(&client);
            window.borrow_mut().EnqueueTaskWithRuntimeReadiness(
                Box::new(move |runtime, realm| {
                    let (Some(service), Some(client)) = (run.upgrade(), report.upgrade()) else {
                        return;
                    };
                    if !service.started.borrow_mut().ClaimExecution(id) {
                        service.resources.borrow_mut().remove(&id);
                        service.prepared_classic_sources.borrow_mut().remove(&id);
                        service.pending_modules.borrow_mut().remove(&id);
                        return;
                    }
                    let Some(event_name) = service.RunScript(id, runtime, realm, &client) else {
                        return;
                    };
                    // HTMLScriptElement::DispatchLoadEvent / DispatchErrorEvent
                    // (html_script_element.cc:422-430): DispatchEvent of one
                    // Blink Event (Event::Create(kLoad|kError)) along the
                    // element's EventPath through the frame's EventDispatcher.
                    let event = service.bindings.borrow().CreateLifecycleEvent(event_name);
                    let Some(event) = DOMJavaScriptBindings::DispatchNativeDOMEvent(
                        &service.bindings,
                        event,
                        id,
                        runtime,
                        realm,
                    ) else {
                        service.ReportHostErrors(&client);
                        return;
                    };
                    // Without a frame Interaction: the listeners at the
                    // element only.
                    service.bindings.borrow().PrepareLifecycleEventInvocation(
                        &event,
                        EventPhase::kAtTarget,
                        false,
                    );
                    DOMJavaScriptBindings::DispatchEventListeners(
                        &service.bindings,
                        &EventListenerInvocation {
                            event: &event,
                            target_node_id: id,
                            current_target_node_id: id,
                            phase: EventPhase::kAtTarget,
                            capture_listeners: false,
                            focused_node_id: None,
                        },
                        runtime,
                        realm,
                        &mut |error| {
                            service.ReportHostErrors(&client);
                            client.borrow_mut().DidReportScriptError(error);
                        },
                    );
                    service.bindings.borrow().FinishLifecycleEvent(&event);
                    service.ReportHostErrors(&client);
                }),
                Rc::new(move |runtime, realm| {
                    ready
                        .upgrade()
                        .is_none_or(|s| s.PreparedScriptReady(id, runtime, realm))
                }),
            );
        }
    }
}

/// Page host composition that releases Window before registering mutation tasks.
/// The DOM mutation emitter invokes PrepareConnectedScripts; this adapter owns
/// its queue flush, including mutations from focus/event host continuations.
pub struct DynamicScriptHost {
    window: Rc<RefCell<WindowJavaScriptBindings>>,
    scripts: Rc<DynamicScriptTasks>,
    client: Rc<RefCell<dyn ScriptLoadClient>>,
}
impl DynamicScriptHost {
    pub fn new(
        window: Rc<RefCell<WindowJavaScriptBindings>>,
        scripts: Rc<DynamicScriptTasks>,
        client: Rc<RefCell<dyn ScriptLoadClient>>,
    ) -> Self {
        Self {
            window,
            scripts,
            client,
        }
    }
    fn Flush(&self) {
        self.scripts
            .EnqueuePreparedTasks(&self.window, self.client.clone());
    }
}
impl javascript::javascript_runtime::JavaScriptHostBindings for DynamicScriptHost {
    fn GlobalNames(&self) -> Vec<String> {
        self.window.borrow().GlobalNames()
    }
    fn PrepareInvocation(
        &mut self,
        call: &javascript::javascript_runtime::HostCall<'_>,
    ) -> Option<javascript::javascript_runtime::HostContinuation> {
        let continuation = self.window.borrow_mut().PrepareInvocation(call)?;
        let window = self.window.clone();
        let scripts = self.scripts.clone();
        let client = self.client.clone();
        Some(Box::new(move |runtime| {
            let result = continuation(runtime);
            scripts.EnqueuePreparedTasks(&window, client);
            result
        }))
    }
    fn Invoke(
        &mut self,
        call: &javascript::javascript_runtime::HostCall<'_>,
    ) -> javascript::javascript_runtime::HostResult {
        let result = self.window.borrow_mut().Invoke(call);
        self.Flush();
        result
    }
    fn InvokeWithRuntime(
        &mut self,
        call: &javascript::javascript_runtime::HostCall<'_>,
        runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    ) -> javascript::javascript_runtime::HostResult {
        let result = self.window.borrow_mut().InvokeWithRuntime(call, runtime);
        self.Flush();
        result
    }
    fn PrototypeFor(
        &mut self,
        id: javascript::javascript_runtime::HostObjectId,
    ) -> javascript::javascript_runtime::HostResult {
        self.window.borrow_mut().PrototypeFor(id)
    }
    fn InstallInterfacePrototype(
        &mut self,
        name: &str,
        prototype: javascript::javascript_runtime::JavaScriptValue,
    ) {
        javascript::javascript_runtime::JavaScriptHostBindings::InstallInterfacePrototype(
            &mut *self.window.borrow_mut(),
            name,
            prototype,
        );
    }
    fn RegisterBindingFunction(
        &mut self,
        name: &str,
        function: javascript::javascript_runtime::JavaScriptFunction,
    ) {
        javascript::javascript_runtime::JavaScriptHostBindings::RegisterBindingFunction(
            &mut *self.window.borrow_mut(),
            name,
            function,
        );
    }
    fn BindingMember(
        &self,
        interface: &str,
        member: u32,
        kind: javascript::javascript_runtime::HostBindingKind,
    ) -> Option<javascript::javascript_runtime::HostBindingMember> {
        javascript::javascript_runtime::JavaScriptHostBindings::BindingMember(
            &*self.window.borrow(),
            interface,
            member,
            kind,
        )
    }
}
#[cfg(test)]
mod tests;
