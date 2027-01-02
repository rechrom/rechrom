//! WindowAgent (core/execution_context/window_agent.cc) together with the
//! Agent's ScriptController (bindings/core/v8/script_controller.cc, the V8
//! isolate scope): the one ScriptEngine every Window of the Agent runs in,
//! the factory that creates each Window's WebAPI engine, the registry of the
//! Agent's Windows (the frames' DomWindow()s, through which a listener of
//! another Document resolves its Window) and garbage collection.
//!
//! `InitializeWindow` is DocumentLoader::InitializeWindow
//! (document_loader.cc:2784-2868) for every frame: it creates a new Window
//! or reuses the frame's initial empty Window, sets up the Window's realm
//! (the Agent's main realm for the outermost frame, a child realm for any
//! other frame: Rechrom's realm model, decided only here), bootstraps the
//! WebIDL infrastructure and publishes the Window, all before the parser or
//! any author script runs.
#![allow(non_snake_case)]

use crate::local_dom_window::{
    ApplyDocumentURL, ApplyWindowEnvironment, CreateChildWindowRealm,
    CreateChildWindowRealmInHost, CreateMainScriptController, DOMWindowFrame, LocalDOMWindow,
    PopupMutationError, WindowEnvironment, WindowRealm, WindowScriptFactory,
};
use crate::navigation_window::NavigationWindowEnvironment;
use crate::script_scheduler::ScriptLoadClient;
use crate::window_interaction::{HostRuntimeFocusTurn, WindowInteraction};
use crate::window_proxy::WindowProxyManager;
use document_contracts::IDocumentEngine;
use javascript::javascript_runtime::{
    HostObjectRef, HostValue, JavaScriptException, JavaScriptHostRuntime, JavaScriptRealm,
    JavaScriptRuntime,
};
use javascript::script_engine::{DocumentScriptExecutor, ScriptEngine, ScriptExecutorHandle};
use loader::document_loader::StaticDocumentWindowDisposition;
use loader::network::URLRequest;
use navigation_history::FrameLoadType;
use std::{
    cell::{Cell, OnceCell, RefCell},
    io,
    rc::{Rc, Weak},
};
use webapi::dom_bindings::DOMBindingsHost;
use webapi::realm_global::WindowPerformanceTiming;
use webapi::web_api_engine::{WebApiEffect, WebApiEngine, WebApiMutation};

/// What a frame hands DocumentLoader::InitializeWindow for its new Window:
/// the frame's environment and owners (LocalFrame, its FrameLoader and the
/// Document's per-document services), and the frame client's hooks for the
/// Page-side bindings it adds (LocalFrameClient / ChromeClient services).
pub struct WindowInit {
    /// The frame's viewport, device scale and media preferences.
    pub environment: WindowEnvironment,
    /// The Page's BeginFrame source (ScriptedAnimationController's clock).
    pub begin_frame_source: Option<std::sync::Arc<dyn foundation::begin_frame::BeginFrameSource>>,
    /// A new Window's performance timeline; `None` starts one now. A
    /// reused Window keeps its own.
    pub performance_timing: Option<Rc<WindowPerformanceTiming>>,
    /// The frame's event clock.
    pub clock: Rc<dyn interaction::events::EventClock>,
    /// The Document's interaction state (focused, hovered, active element).
    pub interaction_state: Rc<RefCell<dom::UserInteractionState>>,
    /// The frame's Interaction and FormController for the Document
    /// (LocalFrame::DidAttachDocument created them; the frame's
    /// InteractionEngine owns their emitter and Document bind).
    pub engine: interaction::Interaction<'static>,
    pub form_controller: Option<Rc<dyn interaction::embedder::forms::IFormHistoryController>>,
    /// The Document's connected-resource discovery and, when it already has
    /// one, its resource fetcher.
    pub connected: Rc<document_resources::ConnectedResourceDiscovery>,
    pub resources: Option<Rc<document_resources::DocumentResourceFetcher>>,
    /// The frame owner's `credentialless` policy.
    pub credentialless: bool,
    /// The frame's WindowProxyManager.
    pub proxy: Rc<WindowProxyManager>,
    /// The frame's script client for the Window's parser and dynamic scripts.
    pub script_client: Rc<RefCell<dyn ScriptLoadClient>>,
    /// The frame client's Page-side Interaction bindings (the platform kill
    /// ring and file reader, the Window's performance owner), run once the
    /// Window's interaction services exist and before its realm.
    pub bind_interaction: Option<Box<dyn FnOnce(&Rc<WindowInteraction>)>>,
    /// The frame's publication of its new Window (LocalDOMWindow::
    /// InstallNewDocument: DOM binding doors, element event tasks, canvas
    /// invalidation), run once the Window is complete, before it is
    /// returned.
    pub did_create_window: Option<Box<dyn FnOnce(&Rc<LocalDOMWindow>)>>,
}

/// The pieces of a Window prepared before its realm exists.
struct PreparedWindow {
    web_api: WebApiEngine,
    timing: Rc<WindowPerformanceTiming>,
    interaction: Rc<WindowInteraction>,
    clock: Rc<dyn interaction::events::EventClock>,
    connected: Rc<document_resources::ConnectedResourceDiscovery>,
    resources: Option<Rc<document_resources::DocumentResourceFetcher>>,
    credentialless: bool,
    proxy: Rc<WindowProxyManager>,
    script_client: Rc<RefCell<dyn ScriptLoadClient>>,
    frame_loader: Rc<dyn loader::IFrameLoaderEngine>,
    did_create_window: Option<Box<dyn FnOnce(&Rc<LocalDOMWindow>)>>,
    /// The Window's navigation owner, set once FinishWindow creates (or
    /// rebinds) it; the Window's effect route navigates through it.
    navigation_slot: NavigationSlot,
}

/// The Window's navigation owner as its effect route reaches it.
type NavigationSlot = Rc<OnceCell<Weak<NavigationWindowEnvironment>>>;

/// The lifetime lease the original DOM binding retains on its Window's
/// owners (the Document, its interaction services and its executor), so a
/// binding of a retired Document still reaches them; it owns no realm.
struct WindowDocumentOwners {
    document: Rc<dyn IDocumentEngine>,
    _interaction: Rc<WindowInteraction>,
    _executor: ScriptExecutorHandle,
}

impl webapi::dom_bindings::NativeDOMDocumentOwner for WindowDocumentOwners {
    fn DocumentIdentity(&self) -> dom::Node {
        self.document.borrow().GetDocument().RootHandle()
    }
}

/// The Agent of one Page's Windows (WindowAgent + the Agent's
/// ScriptController).
pub struct WindowAgent {
    self_: Weak<Self>,
    /// The runtime the main frame's first Window creates the ScriptEngine
    /// over (ScriptController's isolate setup waits for the first Window's
    /// global).
    runtime: RefCell<Option<Box<dyn JavaScriptRuntime>>>,
    script: OnceCell<Rc<RefCell<ScriptEngine>>>,
    factory: WindowScriptFactory,
    windows: RefCell<Vec<Weak<LocalDOMWindow>>>,
    /// The outermost frame (the first frame that initialized a Window): its
    /// Windows run in the Agent's main realm.
    main_frame: RefCell<Option<Weak<dyn DOMWindowFrame>>>,
    main_window: RefCell<Weak<LocalDOMWindow>>,
}

impl WindowAgent {
    /// The Agent over `runtime`, with the Agent-scoped Window services
    /// (`factory`). The ScriptEngine is created with the main frame's first
    /// Window (`InitializeWindow`).
    pub fn new(runtime: Box<dyn JavaScriptRuntime>, factory: WindowScriptFactory) -> Rc<Self> {
        Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            runtime: RefCell::new(Some(runtime)),
            script: OnceCell::new(),
            factory,
            windows: RefCell::new(Vec::new()),
            main_frame: RefCell::new(None),
            main_window: RefCell::new(Weak::new()),
        })
    }

    /// The Agent's ScriptEngine, once the main frame's first Window exists.
    pub fn ScriptEngine(&self) -> Option<Rc<RefCell<ScriptEngine>>> {
        self.script.get().cloned()
    }

    pub fn Factory(&self) -> &WindowScriptFactory {
        &self.factory
    }

    /// The outermost frame's current Window.
    pub fn MainWindow(&self) -> Option<Rc<LocalDOMWindow>> {
        self.main_window
            .borrow()
            .upgrade()
            .filter(|window| window.IsCurrent())
    }

    /// Every current Window of the Agent, in creation order.
    pub fn Windows(&self) -> Vec<Rc<LocalDOMWindow>> {
        self.windows
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|window| window.IsCurrent())
            .collect()
    }

    /// Records `frame` as the Agent's main frame when it has no parent
    /// (LocalFrame::IsMainFrame); is `frame` the main frame?
    fn ClaimMainFrame(&self, frame: &Weak<dyn DOMWindowFrame>) -> bool {
        let is_main = frame.upgrade().is_some_and(|frame| frame.IsMainFrame());
        if is_main {
            *self.main_frame.borrow_mut() = Some(frame.clone());
        }
        is_main
    }

    fn IsMainFrame(&self, frame: &Weak<dyn DOMWindowFrame>) -> bool {
        self.main_frame
            .borrow()
            .as_ref()
            .is_some_and(|existing| std::ptr::addr_eq(existing.as_ptr(), frame.as_ptr()))
    }

    /// DocumentLoader::InitializeWindow (document_loader.cc:2784-2868) for
    /// `frame`'s committed `document`, `loader` being the frame's
    /// FrameLoader: reuse `previous` (the frame's initial empty Window) when
    /// the Loader chose `ReuseInitialWindow` (ShouldReuseDOMWindow), else
    /// retire it (LocalDOMWindow::Reset -> FrameDestroyed) and create a new
    /// Window (LocalDOMWindow::Create, LocalWindowProxy::Initialize). The
    /// Window is bootstrapped and published before this returns; the parser
    /// has not started.
    #[allow(clippy::too_many_arguments)]
    pub fn InitializeWindow(
        &self,
        frame: Weak<dyn DOMWindowFrame>,
        loader: Rc<dyn loader::IFrameLoaderEngine>,
        document: &Rc<dyn IDocumentEngine>,
        host: DOMBindingsHost,
        previous: Option<Rc<LocalDOMWindow>>,
        disposition: StaticDocumentWindowDisposition,
        init: WindowInit,
    ) -> io::Result<Rc<LocalDOMWindow>> {
        let main = self.ClaimMainFrame(&frame);
        let reuse = match (&previous, disposition) {
            (Some(previous), StaticDocumentWindowDisposition::ReuseInitialWindow) => {
                Some(previous.clone())
            }
            _ => None,
        };
        match (&reuse, &previous) {
            // document_loader.cc:2836-2848: the reused Window's ongoing
            // navigation is aborted before the new Document takes it over.
            (Some(previous), _) => {
                let navigation = previous.navigation.clone();
                let _ = previous
                    .WithHostRuntime(&mut |runtime| navigation.AbortForWindowReuse(runtime));
            }
            // document_loader.cc:2849-2867: LocalDOMWindow::Reset ->
            // FrameDestroyed of the Window that is not reused. Document
            // Shutdown already ran in FrameLoader.
            (None, Some(previous)) => previous.Retire(),
            (None, None) => {}
        }
        let prepared = self.PrepareWindow(&frame, loader, document, host, reuse.as_ref(), init);

        // LocalWindowProxy::Initialize / the reuse branch's
        // ClearForReuse: the Window's realm.
        let script: Rc<RefCell<ScriptEngine>>;
        let realm: JavaScriptRealm;
        let mut replaced_realm = None;
        let mut bootstrap_errors = Vec::new();
        if main {
            match self.script.get() {
                Some(existing) => {
                    script = existing.clone();
                    let mut engine = script.borrow_mut();
                    if reuse.is_some() {
                        // Same Context, global and Window identity; the new
                        // Document's bindings get a fresh host-object
                        // namespace. No WebIDL bootstrap runs.
                        realm = engine.Realm().clone();
                        prepared
                            .web_api
                            .PrepareHostObjectNamespaceForReuse(engine.RuntimeMut(), &realm)
                            .map_err(|error| io::Error::other(error.message))?;
                    } else {
                        // ScriptEngine::InstallNewWindow: the new Window's
                        // global becomes the Agent's main realm; the
                        // replaced realm lives until the new Window is
                        // published.
                        replaced_realm =
                            Some(engine.InstallNewWindow(prepared.web_api.RealmGlobalHost()));
                        realm = engine.Realm().clone();
                        bootstrap_errors = prepared
                            .web_api
                            .InstallWindowRealm(engine.RuntimeMut(), &realm)
                            .map_err(|error| io::Error::other(error.message))?;
                    }
                }
                None => {
                    // The Agent's first Window: the ScriptController is
                    // created over its global.
                    let runtime = self
                        .runtime
                        .borrow_mut()
                        .take()
                        .ok_or_else(|| io::Error::other("Agent ScriptController already created"))?;
                    let (engine, errors) = CreateMainScriptController(runtime, &prepared.web_api);
                    bootstrap_errors = errors;
                    realm = engine.Realm().clone();
                    script = Rc::new(RefCell::new(engine));
                    let _ = self.script.set(script.clone());
                }
            }
        } else {
            script = self
                .script
                .get()
                .cloned()
                .ok_or_else(|| io::Error::other("child Window before the Agent's main Window"))?;
            match &reuse {
                Some(previous) => {
                    realm = previous
                        .Realm()
                        .ok_or_else(|| io::Error::other("reused Window realm destroyed"))?;
                    prepared
                        .web_api
                        .PrepareHostObjectNamespaceForReuse(script.borrow_mut().RuntimeMut(), &realm)
                        .map_err(|error| io::Error::other(error.message))?;
                }
                None => {
                    realm = CreateChildWindowRealm(&mut script.borrow_mut(), &prepared.web_api)?;
                }
            }
        }
        if reuse.is_some() {
            prepared.web_api.BindRuntime(&realm);
        }
        let window = self.FinishWindow(
            prepared,
            frame,
            document,
            &script,
            realm,
            main,
            previous.as_ref(),
            reuse.as_ref(),
        );
        for error in &bootstrap_errors {
            window.ReportScriptError(error);
        }
        drop(replaced_realm);
        Ok(window)
    }

    /// LocalWindowProxy::Initialize for a child frame's Window created
    /// lazily from inside a running host callback (a WindowProxy or
    /// contentDocument access before the frame's Window exists): the realm
    /// is created and bootstrapped with the host runtime the caller holds,
    /// never by reacquiring the ScriptEngine.
    pub fn EnsureWindowInHost(
        &self,
        frame: Weak<dyn DOMWindowFrame>,
        loader: Rc<dyn loader::IFrameLoaderEngine>,
        document: &Rc<dyn IDocumentEngine>,
        host: DOMBindingsHost,
        init: WindowInit,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Rc<LocalDOMWindow>, JavaScriptException> {
        let missing = |message: &str| JavaScriptException {
            message: message.into(),
            ..Default::default()
        };
        if self.IsMainFrame(&frame) {
            return Err(missing("the main frame's Window is created by its commit"));
        }
        let script = self
            .script
            .get()
            .cloned()
            .ok_or_else(|| missing("LocalFrame ScriptController unavailable"))?;
        let prepared = self.PrepareWindow(&frame, loader, document, host, None, init);
        let realm = CreateChildWindowRealmInHost(runtime, &prepared.web_api)?;
        Ok(self.FinishWindow(prepared, frame, document, &script, realm, false, None, None))
    }

    /// LocalDOMWindow::Create's Window services and its interaction
    /// services, before the realm.
    fn PrepareWindow(
        &self,
        frame: &Weak<dyn DOMWindowFrame>,
        frame_loader: Rc<dyn loader::IFrameLoaderEngine>,
        document: &Rc<dyn IDocumentEngine>,
        mut host: DOMBindingsHost,
        reuse: Option<&Rc<LocalDOMWindow>>,
        init: WindowInit,
    ) -> PreparedWindow {
        let WindowInit {
            environment,
            begin_frame_source,
            performance_timing,
            clock,
            interaction_state,
            engine,
            form_controller,
            connected,
            resources,
            credentialless,
            proxy,
            script_client,
            bind_interaction,
            did_create_window,
        } = init;
        let navigation_slot: NavigationSlot = Rc::new(OnceCell::new());
        let effects = WindowEffects(frame, document, navigation_slot.clone());
        // The Document already installed its input sanitizer at frame
        // attachment. A new or reused Window must share that same state.
        host.form_validation = Some(engine.Query().FormValidation());
        let (web_api, timing) = match reuse {
            Some(previous) => (
                self.factory
                    .CreateWindowForReuse(document, host, &previous.web_api, effects),
                previous.performance_timing.clone(),
            ),
            None => {
                let timing =
                    performance_timing.unwrap_or_else(|| Rc::new(WindowPerformanceTiming::new()));
                (
                    self.factory
                        .CreateWindow(document, host, effects, timing.clone()),
                    timing,
                )
            }
        };
        ApplyDocumentURL(&web_api, document);
        ApplyWindowEnvironment(&web_api, environment);
        if begin_frame_source.is_some() {
            web_api.ApplyMutation(WebApiMutation::SetBeginFrameSource(begin_frame_source));
        }
        let interaction = Rc::new(WindowInteraction::InstallWithFrameOwner(
            document.Handle(),
            web_api.DOMBindings(),
            interaction_state,
            engine,
            form_controller,
        ));
        interaction.BindAgent(self.self_.clone());
        if let Some(bind) = bind_interaction {
            bind(&interaction);
        }
        PreparedWindow {
            web_api,
            timing,
            interaction,
            clock,
            connected,
            resources,
            credentialless,
            proxy,
            script_client,
            frame_loader,
            did_create_window,
            navigation_slot,
        }
    }

    /// The rest of InitializeWindow once the Window's realm exists: the
    /// Document executor, the navigation environment (a reused Window keeps
    /// its own, rebound), the binding's owner lease, the Window record, its
    /// DOM mutation route, the reuse branch's Document publication
    /// (LocalDOMWindow::InstallNewDocument) and the registry entry.
    #[allow(clippy::too_many_arguments)]
    fn FinishWindow(
        &self,
        prepared: PreparedWindow,
        frame: Weak<dyn DOMWindowFrame>,
        document: &Rc<dyn IDocumentEngine>,
        script: &Rc<RefCell<ScriptEngine>>,
        realm: JavaScriptRealm,
        main: bool,
        previous: Option<&Rc<LocalDOMWindow>>,
        reuse: Option<&Rc<LocalDOMWindow>>,
    ) -> Rc<LocalDOMWindow> {
        let PreparedWindow {
            web_api,
            timing,
            interaction,
            clock,
            connected,
            resources,
            credentialless,
            proxy,
            script_client,
            frame_loader,
            did_create_window,
            navigation_slot,
        } = prepared;
        // LocalWindowProxy::DisposeContext (local_window_proxy.cc:190-237):
        // the child Window holds its realm, but the executor retained by
        // WindowDocumentOwners must not. Its strong reference would close
        // a cycle from the realm through DOMBindings back to the same realm,
        // keeping every Context on the shared Agent heap alive after detach.
        let document_executor = DocumentScriptExecutor::new(Rc::downgrade(script));
        document_executor.BindWeak(&realm);
        let window_realm = if main {
            WindowRealm::Weak(realm.Downgrade())
        } else {
            WindowRealm::Held(realm.clone())
        };
        let executor: ScriptExecutorHandle = document_executor;

        // LocalDOMWindow's navigation owners (Location, History, Navigation
        // API) over the frame's FrameLoader.
        let performance = timing.ExistingEventTimingSource();
        let navigation = match reuse {
            Some(previous) => {
                previous.navigation.Rebind(
                    frame.clone(),
                    frame_loader,
                    document,
                    &web_api,
                    &interaction,
                    performance,
                );
                previous.navigation.clone()
            }
            None => {
                let navigation = NavigationWindowEnvironment::new(
                    frame.clone(),
                    frame_loader,
                    clock,
                    document,
                    &web_api,
                    &interaction,
                    timing.clone(),
                    performance,
                );
                if let Some(previous) = previous {
                    navigation.SetPreviousWindow(&previous.navigation);
                }
                navigation
            }
        };
        let _ = navigation_slot.set(Rc::downgrade(&navigation));
        web_api
            .DOMBindings()
            .borrow_mut()
            .BindNativeDocumentOwner(Rc::new(WindowDocumentOwners {
                document: document.clone(),
                _interaction: interaction.clone(),
                _executor: executor.clone(),
            }));
        if let Some(resources) = resources {
            web_api
                .WindowBindings()
                .borrow()
                .XMLHttpRequestLoader()
                .borrow_mut()
                .BindFetchContext(
                    resources.ScriptFetchContext(),
                    resources.ReferrerPolicyReadHandle(),
                );
            connected.SetResources(resources);
        }
        let window = Rc::new_cyclic(|self_| LocalDOMWindow {
            self_: self_.clone(),
            web_api,
            executor,
            realm: window_realm,
            document: document.clone(),
            credentialless,
            interaction,
            navigation,
            performance_timing: timing,
            connected,
            proxy,
            dynamic: RefCell::new(None),
            script_client: RefCell::new(script_client),
            script: Rc::downgrade(script),
            agent: self.self_.clone(),
            frame,
            retired: Cell::new(false),
            resize_pending: Cell::new(false),
        });
        InstallScopedMutationEmitter(&window);
        if let Some(previous) = reuse {
            // The reused Window's global now belongs to the new Document;
            // the previous record lets go of its Document.
            previous.retired.set(true);
            previous
                .web_api
                .DOMBindings()
                .borrow_mut()
                .DisassociateWindowDocument();
            window
                .web_api
                .PublishDocumentForReuse(script.borrow_mut().RuntimeMut(), &realm);
        }
        {
            let mut windows = self.windows.borrow_mut();
            windows.retain(|window| window.strong_count() != 0);
            windows.push(Rc::downgrade(&window));
        }
        if main {
            *self.main_window.borrow_mut() = Rc::downgrade(&window);
        }
        if let Some(did_create_window) = did_create_window {
            did_create_window(&window);
        }
        window
    }

    /// The current Window whose Document is `document` (the frame registry
    /// lookup Blink does through Document::domWindow()).
    pub fn WindowForDocument(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<LocalDOMWindow>> {
        self.Windows()
            .into_iter()
            .find(|window| window.interaction.OwnsDocument(document))
    }

    /// WebIDL Window conversion (V8Window::ToWrappable): the Window whose
    /// global or WindowProxy `value` is, by native identity, without
    /// reading author properties.
    pub fn WindowForValue(
        &self,
        value: &HostValue,
        host: &mut dyn JavaScriptHostRuntime,
    ) -> Option<Rc<LocalDOMWindow>> {
        for window in self.Windows() {
            if window
                .proxy
                .Proxies()
                .iter()
                .any(|proxy| host.IsSameObject(value, proxy))
            {
                return Some(window);
            }
            let Some(realm) = window.Realm() else {
                continue;
            };
            let mut same = false;
            host.WithRealm(&realm, &mut |host| {
                let global = host.GlobalObject();
                same = host.IsSameObject(value, &global);
            })
            .ok()?;
            if same {
                return Some(window);
            }
        }
        None
    }

    /// DOMWindow::Wrap (dom_window.cc:248-260): the script value of the
    /// Window whose view is `view`, its frame's WindowProxy when it has one;
    /// null when the Window no longer has a frame.
    pub fn ProjectWindowView(&self, view: &interaction::events::AbstractViewRef) -> Option<HostValue> {
        for window in self.Windows() {
            if !window
                .interaction
                .WindowView()
                .is_some_and(|current| Rc::ptr_eq(view, &current))
            {
                continue;
            }
            if let Some(proxy) = window.proxy.Proxy() {
                return Some(proxy);
            }
            return Some(
                window
                    .web_api
                    .DOMBindings()
                    .borrow()
                    .HostObjectNamespace()?
                    .Wrap(HostValue::Object(HostObjectRef { id: 0 })),
            );
        }
        Some(HostValue::Null(Default::default()))
    }

    /// The DOM bindings' Window conversion door over this Agent's registry.
    pub fn WindowViewConverter(&self) -> webapi::dom_bindings::DOMWindowViewConverter {
        let agent = self.self_.clone();
        Rc::new(move |value, host| {
            agent
                .upgrade()?
                .WindowForValue(value, host)?
                .interaction
                .WindowView()
        })
    }

    /// V8Window::ToWrappable and BindingSecurity::ShouldAllowAccessTo
    /// (interface.py:413-435, binding_security.cc:79-100,172-188). An
    /// operation may outlive its original frame. Resolve the current
    /// receiver on each invocation, without retaining the target Window.
    pub fn WindowOperationReceiver(
        &self,
        observer: &Rc<dyn IDocumentEngine>,
    ) -> webapi::dom_bindings::WindowOperationReceiver {
        let agent = self.self_.clone();
        let observer = Rc::downgrade(observer);
        Rc::new(move |value, host| {
            let window = agent.upgrade()?.WindowForValue(value, host)?;
            if !crate::window_proxy::CanAccess(&observer.upgrade()?, &window.document) {
                return None;
            }
            Some((window.Realm()?, window.web_api.WindowBindings().clone()))
        })
    }

    /// JSBasedEventListener::Invoke (js_based_event_listener.cc:103-147).
    /// A borrowed dispatchEvent runs with the method's JS context but
    /// the target's bindings. Resolve both live Windows before entering
    /// the target context. A detached or inaccessible frame fails closed.
    pub fn EventTargetRealm(
        &self,
        document: &Rc<dyn IDocumentEngine>,
    ) -> webapi::dom_bindings::EventTargetRealm {
        let agent = self.self_.clone();
        let document = Rc::downgrade(document);
        Rc::new(move |host| {
            let windows = agent.upgrade()?.Windows();
            let document = document.upgrade()?;
            let target = windows.iter().find(|w| Rc::ptr_eq(&w.document, &document))?;
            let identity = host.RealmIdentity();
            let caller = windows.iter().find(|window| {
                let Some(realm) = window.Realm() else { return false };
                let mut same = false;
                host.WithRealm(&realm, &mut |current| same = current.RealmIdentity() == identity)
                    .is_ok() && same
            })?;
            if !crate::window_proxy::CanAccess(&caller.document, &document) {
                return None;
            }
            target.Realm()
        })
    }

    /// The DOM bindings' Window projection door over this Agent's registry.
    pub fn WindowViewProjector(&self) -> webapi::dom_bindings::DOMWindowViewProjector {
        let agent = self.self_.clone();
        Rc::new(move |view| agent.upgrade()?.ProjectWindowView(view))
    }

    /// The isolate's cycle collector asked to be scheduled.
    pub fn GarbageCollectionRequested(&self) -> bool {
        self.script
            .get()
            .is_some_and(|script| script.borrow().GarbageCollectionRequested())
    }

    pub fn CollectGarbage(&self) {
        if let Some(script) = self.script.get() {
            script.borrow_mut().CollectGarbage();
        }
    }

    /// The isolate's and the main Window's DOM host memory diagnostics.
    pub fn MemoryDiagnostics(
        &self,
    ) -> Option<(
        Option<javascript::javascript_runtime::JavaScriptMemoryDiagnostics>,
        webapi::dom_bindings::DOMHostMemoryDiagnostics,
    )> {
        let script = self.script.get()?;
        let window = self.MainWindow()?;
        let diagnostics = window.web_api.DOMBindings().borrow().MemoryDiagnostics();
        Some((script.borrow().MemoryDiagnostics(), diagnostics))
    }
}

/// The one Window effect route (LocalDOMWindow's frame-bound effects): a
/// binding's DOM mutation, a Location navigation and an animation tick reach
/// the Window's frame while the Window's Document is still active;
/// otherwise a mutation stays on the Window's own Document and the rest is
/// dropped (a detached Window navigates nothing).
fn WindowEffects(
    frame: &Weak<dyn DOMWindowFrame>,
    document: &Rc<dyn IDocumentEngine>,
    navigation_slot: NavigationSlot,
) -> Rc<dyn Fn(WebApiEffect)> {
    let frame = frame.clone();
    let original = document.clone();
    Rc::new(move |effect: WebApiEffect<'_>| {
        let active = frame
            .upgrade()
            .filter(|_| original.borrow().GetDocument().IsActive());
        match effect {
            WebApiEffect::DocumentMutation(mutation) => match active {
                Some(frame) => frame
                    .ApplyDOMMutation(&mutation, None)
                    .unwrap_or_else(|error| std::panic::panic_any(error)),
                None => {
                    original
                        .ApplyDOMMutation(&mutation)
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
            },
            WebApiEffect::Navigate(navigation, invocation) => {
                // Location::SetLocation's LocalFrame::Navigate
                // (location.cc:335-342) of the Window's frame.
                if let Some(frame) = active {
                    let load = if navigation.reload {
                        // Location::reload's LocalFrame::Reload(kReload)
                        // (location.cc:262-272, local_frame.cc:1127-1145).
                        FrameLoadType::Reload
                    } else if navigation.replace_history {
                        FrameLoadType::ReplaceCurrentItem
                    } else {
                        FrameLoadType::Standard
                    };
                    // Inside the calling script: FrameLoader::StartNavigation
                    // through the Window's navigation owner, which commits a
                    // fragment navigation in the same Document
                    // (frame_loader.cc:778-819) and dispatches the navigate
                    // event before a cross-document one (:925-938), as an
                    // anchor's navigation does.
                    let window = navigation_slot
                        .get()
                        .and_then(Weak::upgrade)
                        .filter(|window| {
                            window.Live() && Rc::ptr_eq(&window.Document(), &original)
                        });
                    if let (Some(invocation), Some(window)) = (invocation, window) {
                        if navigation.reload {
                            window.ReloadFrame(invocation);
                        } else {
                            window.NavigateForLocation(invocation, &navigation.url, load);
                        }
                        return;
                    }
                    // No script invocation: the plain request.
                    frame.StartNavigation(
                        None,
                        URLRequest {
                            url: navigation.url,
                            referrer: navigation.referrer,
                            ..Default::default()
                        },
                        load,
                    );
                }
            }
            WebApiEffect::AnimationTick { monotonic_time_ms } => {
                let _trace = browser_tracing::span("animation", "Page.AnimationFrameTick");
                if let Some(frame) = active {
                    frame.TickAnimations(monotonic_time_ms);
                }
            }
        }
    })
}

/// The Window's scoped DOM binding mutation (a binding call's DOM change,
/// run in that call's host runtime): popover and dialog methods run their
/// popup lifecycle (HTMLElement::ShowPopoverInternal,
/// HTMLDialogElement::showModal/close); any other mutation goes through the
/// frame with the call's runtime lent to a removal's focus step
/// (container_node.cc:982), then the popup lifecycle it recorded drains in
/// the same runtime. A retired Window's Document keeps its own mutations.
fn InstallScopedMutationEmitter(window: &Rc<LocalDOMWindow>) {
    let weak = Rc::downgrade(window);
    let original = window.document.clone();
    window
        .web_api
        .DOMBindings()
        .borrow_mut()
        .SetScopedMutationEmitter(Rc::new(move |mutation, runtime| {
            let current = weak.upgrade().filter(|window| window.IsCurrent());
            let Some((window, frame)) =
                current.and_then(|window| window.Frame().map(|frame| (window, frame)))
            else {
                return original.ApplyDOMMutation(mutation).map(|_| ());
            };
            if window
                .interaction
                .ApplyPopupMutation(mutation, runtime)
                .map_err(PopupMutationError)?
            {
                window
                    .interaction
                    .DrainPopupLifecycle(runtime)
                    .map_err(PopupMutationError)?;
                return Ok(());
            }
            let result = {
                let mut turn = HostRuntimeFocusTurn {
                    interaction: &*window.interaction,
                    runtime: &mut *runtime,
                };
                frame.ApplyDOMMutation(mutation, Some(&mut turn))
            };
            window
                .interaction
                .DrainPopupLifecycle(runtime)
                .map_err(PopupMutationError)?;
            // The insertion's post-insertion steps: inline classic scripts
            // it connected run before the inserting call returns
            // (ContainerNode::DidInsertNodeVector -> HTMLScriptElement::
            // DidNotifySubtreeInsertionsToDocument -> ScriptLoader::
            // PrepareScript, kImmediate).
            if result.is_ok() {
                window.ExecuteImmediateScripts(runtime);
            }
            result
        }));
}
