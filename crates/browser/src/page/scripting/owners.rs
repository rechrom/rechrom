//! DocumentLoader::InitializeWindow, document_loader.cc:2784-2868,3027-3044;
//! LocalDOMWindow::InstallNewDocument, local_dom_window.cc:925-953.
//! Each new Window receives new WebAPI/context owners. Preparation never
//! rewrites the old Window or publishes a partially constructed owner graph.
use super::*;
use crate::interaction_services::PageInteraction;
use std::rc::Weak;

/// A Document task borrows the frame's runtime with its original realm, even
/// after ScriptController has selected a new Window. Neither backreference
/// keeps the runtime/realm alive independently of its source owners.
/// Transport service identity is Page scoped; requests/tasks remain owned by
/// their original Window. A new Window never steals the old Window's jobs.
pub(super) struct PageWindowScriptFactory {
    pub(in crate::page) xhr: Rc<RefCell<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>>>,
    pub(in crate::page) user_agent: String,
}
impl PageWindowScriptFactory {
    pub(super) fn new(
        xhr: Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>,
        user_agent: String,
    ) -> Self {
        Self {
            xhr: Rc::new(RefCell::new(xhr)),
            user_agent,
        }
    }
    /// `page` is the Page of `document`, the main frame's current Document.
    pub(super) fn Create(
        &self,
        page: MainDocumentPage,
        document: &Rc<document::DocumentEngine>,
        host: DOMBindingsHost,
        timing: Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) -> WebApiEngine {
        let effects = self.Effects(page, document);
        WebApiEngine::WithPerformanceTiming(
            document.Handle(),
            host,
            Box::new(loader::fetch::xhr_transport::SharedXMLHttpRequestTransport(self.xhr.clone())),
            self.user_agent.clone(),
            effects,
            timing,
        )
    }
    fn CreateForReuse(
        &self,
        page: MainDocumentPage,
        document: &Rc<document::DocumentEngine>,
        host: DOMBindingsHost,
        previous: &WebApiEngine,
    ) -> WebApiEngine {
        WebApiEngine::ForWindowReuse(
            document.Handle(),
            host,
            previous,
            self.Effects(page, document),
        )
    }
    /// The Window's effects reach the Page only while `document` is still
    /// the active main Document (`page`); otherwise they stay on `document`.
    fn Effects(
        &self,
        page: MainDocumentPage,
        document: &Rc<document::DocumentEngine>,
    ) -> Rc<dyn Fn(WebApiEffect)> {
        let original = document.clone();
        let identity = document.borrow().GetDocument().RootHandle();
        Rc::new(move |effect: WebApiEffect| {
            let active = page.upgrade().filter(|page| {
                let current_main = page.main.Current();
                let document = current_main.document.borrow();
                document.GetDocument().RootHandle() == identity && document.GetDocument().IsActive()
            });
            match effect {
                WebApiEffect::DocumentMutation(mutation) => {
                    if let Some(page) = active {
                        page.ApplyDOMMutationWithoutScript(&mutation);
                    } else {
                        original
                            .ApplyDOMMutation(&mutation)
                            .unwrap_or_else(|error| std::panic::panic_any(error));
                    }
                }
                WebApiEffect::Navigate(navigation) => {
                    // LocalFrame::StartNavigation of the Window's frame, the
                    // same entry an iframe's Window takes.
                    if let Some(page) = active {
                        let load = if navigation.replace_history {
                            navigation_history::FrameLoadType::ReplaceCurrentItem
                        } else {
                            navigation_history::FrameLoadType::Standard
                        };
                        page.FrameTree().main_frame.StartNavigation(
                            NavigationRequest {
                                request: URLRequest {
                                    url: navigation.url,
                                    referrer: navigation.referrer,
                                    ..Default::default()
                                },
                                target: "_self".into(),
                                replace_history: navigation.replace_history,
                                host: None,
                            },
                            load,
                        );
                    }
                }
                WebApiEffect::AnimationTick { monotonic_time_ms } => {
                    let _trace = browser_tracing::span("animation", "Page.AnimationFrameTick");
                    if let Some(page) = active {
                        let last_time = page.main.Current().animation_engine.borrow().LastTime();
                        page.ApplyAnimationMutation(animation::AnimationMutation::Tick(
                            animation::AnimationTick {
                                monotonic_time: (monotonic_time_ms / 1000.0).max(last_time),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
        })
    }
}

/// The script turn of one binding mutation, lent to the DOM
/// (`dom::node_removal_observer::MutationFocusTurn`): the Document's focus
/// step runs in the host runtime that called the binding. The runtime stays
/// in the resource client, which the mutation's image events use after the
/// DOM change; the two never run nested.
struct ScriptMutationFocusTurn<'a, 'r> {
    interaction: &'a PageInteraction,
    client: &'a RefCell<ScopedResourceClient<'r>>,
}
impl dom::node_removal_observer::MutationFocusTurn for ScriptMutationFocusTurn<'_, '_> {
    fn RemoveFocusedElementOfSubtree(&mut self, node_id: u64, among_children_only: bool) {
        let mut client = self.client.borrow_mut();
        self.interaction
            .RemoveFocusedElementOfSubtree(&mut *client.runtime, node_id, among_children_only);
    }
}

/// Retained by the original DOM binding, independently of which Window is
/// current in PageScripts. All backreferences to Frame/executor/bindings are
/// weak in these source owners; this lease does not form a realm/host cycle.
pub(super) struct PageWindowDocumentOwners {
    document: Rc<document::DocumentEngine>,
    _interaction: Rc<PageInteraction>,
    _executor: javascript::script_engine::ScriptExecutorHandle,
}
impl webapi::dom_bindings::NativeDOMDocumentOwner for PageWindowDocumentOwners {
    fn DocumentIdentity(&self) -> dom::Node {
        self.document.borrow().GetDocument().RootHandle()
    }
}
/// The single immutable document/Window owner bundle. It deliberately does
/// not own its realm or ScriptEngine. The Window retains only the smaller
/// Document-owner lease; no retired Page snapshots accumulate in the runtime.
pub(super) struct PageWindowScriptSnapshot {
    pub(super) state: Rc<PageState>,
    /// The main frame's Window record (web_api, executor, Document,
    /// interaction, navigation, connected resources): the record the main
    /// FrameDocument publishes as its Window once this owner bundle is
    /// published (PageScripts::new / PublishNewWindow).
    pub(super) window: Rc<super::super::local_frame_window::FrameWindow>,
    pub(super) document_owners: Rc<PageWindowDocumentOwners>,
    document_executor: Rc<javascript::script_engine::DocumentScriptExecutor>,
    script: Weak<RefCell<ScriptEngine>>,
}
impl PageWindowScriptSnapshot {
    pub(super) fn Create(
        state: &Rc<PageState>,
        document: Rc<document::DocumentEngine>,
        web_api: WebApiEngine,
        script: &Rc<RefCell<ScriptEngine>>,
        initial: bool,
        reuse_navigation: Option<Rc<super::super::navigation_api::NavigationWindowEnvironment>>,
    ) -> Rc<Self> {
        let bindings = web_api.DOMBindings().clone();
        let document_executor = javascript::script_engine::DocumentScriptExecutor::new(Rc::downgrade(script));
        if initial {
            document_executor.BindWeak(script.borrow().Realm());
        }
        let executor: javascript::script_engine::ScriptExecutorHandle = document_executor.clone();
        let page = Rc::downgrade(state);
        let original = document.clone();
        let popup_interaction: Rc<RefCell<Weak<PageInteraction>>> = Default::default();
        let popup_mutations = popup_interaction.clone();
        bindings
            .borrow_mut()
            .SetScopedMutationEmitter(Rc::new(move |mutation, runtime| {
                let active = page.upgrade().filter(|page| {
                    let current_main = page.main.Current();
                    let current = current_main.document.borrow();
                    current.GetDocument().RootHandle()
                        == original.borrow().GetDocument().RootHandle()
                        && current.GetDocument().IsActive()
                });
                let Some(state) = active else {
                    return original.ApplyDOMMutation(mutation).map(|_| ());
                };
                let popup = popup_mutations
                    .borrow()
                    .upgrade()
                    .expect("current Document interaction owner");
                if popup
                    .ApplyPopupMutation(mutation, runtime)
                    .map_err(super::super::popup_tasks::PopupMutationError)?
                {
                    popup
                        .DrainPopupLifecycle(runtime)
                        .map_err(super::super::popup_tasks::PopupMutationError)?;
                    return Ok(());
                }
                let resources = state.main.Current().resources.borrow().clone();
                let client = RefCell::new(ScopedResourceClient {
                    state: state.clone(),
                    runtime,
                });
                // The script turn is lent to the removal's focus step
                // (container_node.cc:982): blur and focusout listeners run
                // nested in this binding call, in this host runtime.
                let mut turn = ScriptMutationFocusTurn {
                    interaction: &*popup,
                    client: &client,
                };
                let result = state.TryApplyDOMMutationInTurn(
                    mutation,
                    &mut |id, loaded| {
                        if let Some(resources) = &resources {
                            resources.DispatchImageEvent(id, loaded, &mut *client.borrow_mut());
                        }
                    },
                    Some(&mut turn),
                );
                // The normal mutation has released all DOM borrows. Resume
                // its source lifecycle in this same host runtime before return.
                let client = client.into_inner();
                popup
                    .DrainPopupLifecycle(client.runtime)
                    .map_err(super::super::popup_tasks::PopupMutationError)?;
                result
            }));
        let identity = document.borrow().GetDocument().RootHandle();
        let page = Rc::downgrade(state);
        bindings
            .borrow_mut()
            .SetCanvasDirtyHandler(Rc::new(move |_| {
                if let Some(page) = page.upgrade().filter(|page| {
                    let current_main = page.main.Current();
                    let document = current_main.document.borrow();
                    document.GetDocument().RootHandle() == identity
                        && document.GetDocument().IsActive()
                }) {
                    page.paint_resources_dirty.set(true);
                    page.ScheduleFrame();
                }
            }));
        let mutate = Rc::downgrade(state);
        let original = document.clone();
        let interaction = Rc::new(PageInteraction::InstallWithEmitter(
            document.Handle(),
            &bindings,
            state.main.Current().interaction_state.clone(),
            Some(Rc::new(move |output| {
                let active = mutate.upgrade().filter(|page| {
                    let current_main = page.main.Current();
                    let current = current_main.document.borrow();
                    current.GetDocument().RootHandle()
                        == original.borrow().GetDocument().RootHandle()
                        && current.GetDocument().IsActive()
                });
                if let Some(page) = active {
                    page.ApplyInteractionOutput(output);
                } else if let ::interaction::output::InteractionOutput::DocumentMutation(mutation) = output
                {
                    original
                        .ApplyDOMMutation(&mutation)
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
            })),
            state.main.Current().editing.selections.clone(),
            state.InteractionEventClock(),
        ));
        {
            // LocalFrame::DidAttachDocument for the Window's Document: the
            // engine fans it out to every unit before the realm, bootstrap
            // or any binding can dispatch over it.
            let root = state.FrameTree().root;
            state
                .interaction_engine.Current()
                .AttachFrame(root, interaction.Engine().clone());
            state
                .interaction_engine.Current()
                .DidBindDocument(root, true, &document.Handle());
        }
        interaction.Engine().Bind(::interaction::mutation::InteractionBinding::WindowPerformance(
            state.MainWindowPerformanceTiming().EventTimingSource(),
        ));
        interaction.BindFrameDomain(Rc::downgrade(state.FrameTree()));
        if initial {
            interaction.BindRealm(script.borrow().Realm());
        }
        if let Some(reader) = state.native_file_reader.borrow().clone() {
            interaction.SetFormStateFileReader(reader);
        }
        let form_data_page = Rc::downgrade(state);
        interaction.SetFormDataTransaction(Rc::new(move |engine, document, token| {
            use interaction::fileapi::FormDataConstructionError;
            let page = form_data_page
                .upgrade()
                .ok_or(FormDataConstructionError::InvalidState(
                    "The form's Page is no longer active.",
                ))?;
            page.CompleteFormDataConstruction(engine, document, token)
        }));
        let submission_page = Rc::downgrade(state);
        interaction.SetFormSubmissionTransaction(Rc::new(move |engine, document| {
            if let Some(page) = submission_page.upgrade() {
                page.CompleteFormSubmissions(engine, document);
            }
        }));
        let client = state.client.clone();
        *popup_interaction.borrow_mut() = Rc::downgrade(&interaction);
        *state.main.Current().popup_interaction.borrow_mut() = Rc::downgrade(&interaction);
        interaction.SetScriptErrorReporter(Rc::new(move |error| {
            client.borrow_mut().DidReportScriptError(error)
        }));
        let document_owners = Rc::new(PageWindowDocumentOwners {
            document: document.clone(),
            _interaction: interaction.clone(),
            _executor: executor.clone(),
        });
        bindings
            .borrow_mut()
            .BindNativeDocumentOwner(document_owners.clone());
        let navigation = if let Some(navigation) = reuse_navigation {
            let navigation_interaction: Rc<dyn super::super::navigation_api::NavigationInteraction> =
                interaction.clone();
            navigation.Rebind(
                super::super::navigation_api::PageNavigationHost::For(
                    super::super::frame_api::FrameDocumentRef::Main(state),
                ),
                &document,
                &web_api,
                &navigation_interaction,
                state.MainWindowPerformanceTiming().ExistingEventTimingSource(),
            );
            navigation
        } else {
            super::super::navigation_api::InstallNavigationWindow(
                Rc::downgrade(state),
                super::super::frame_api::FrameDocumentRef::Main(state),
                &document,
                &web_api,
                &interaction,
                state.MainWindowPerformanceTiming().ExistingEventTimingSource(),
            )
        };
        // The main Window's realm stays the Agent ScriptEngine's (bound
        // weakly by `document_executor`); the record holds none.
        let window = Rc::new(super::super::local_frame_window::FrameWindow {
            web_api,
            executor,
            realm: None,
            document,
            credentialless: state.main.Current().window_credentialless,
            interaction,
            navigation,
            connected: state.main.Current().connected_resources.clone(),
            frame: Rc::downgrade(&state.FrameTree().main_frame),
        });
        Rc::new(Self {
            state: state.clone(),
            window,
            document_owners,
            document_executor,
            script: Rc::downgrade(script),
        })
    }
    pub(super) fn InteractionEnvironment(&self) -> PageScriptInteractionEnvironment {
        PageScriptInteractionEnvironment {
            bindings: self.window.web_api.DOMBindings().clone(),
            script: self.script.upgrade().expect("live frame ScriptController"),
            window: self.window.web_api.WindowBindings().clone(),
            executor: self.window.executor.clone(),
        }
    }
    pub(super) fn LoaderServices(&self) -> LoaderScriptServices {
        LoaderScriptServices {
            bindings: self.window.web_api.DOMBindings().clone(),
            pending_host_errors: Some(self.window.interaction.ExceptionSource()),
        }
    }
}
pub(in crate::page) struct PreparedPageWindow {
    pub(super) expected: Rc<PageWindowScriptSnapshot>,
    pub(super) next: Rc<PageWindowScriptSnapshot>,
}
pub(in crate::page) struct InstalledPageWindow {
    pub(super) prepared: PreparedPageWindow,
    pub(super) old_realm: javascript::javascript_runtime::JavaScriptRealm,
    pub(super) bootstrap_errors: Vec<JavaScriptException>,
    disposition: loader::document_loader::StaticDocumentWindowDisposition,
}
impl InstalledPageWindow {
    pub(in crate::page) fn Engine(&self) -> ::interaction::Interaction<'static> {
        self.prepared.next.window.interaction.Engine().clone()
    }
    pub(in crate::page) fn InteractionEnvironment(&self) -> PageScriptInteractionEnvironment {
        self.prepared.next.InteractionEnvironment()
    }
    pub(in crate::page) fn Document(&self) -> Rc<document::DocumentEngine> {
        self.prepared.next.window.document.clone()
    }
    pub(in crate::page) fn Executor(&self) -> javascript::script_engine::ScriptExecutorHandle {
        self.prepared.next.window.executor.clone()
    }
    pub(in crate::page) fn LoaderServices(&self) -> LoaderScriptServices {
        self.prepared.next.LoaderServices()
    }
    pub(in crate::page) fn BootstrapErrors(&self) -> &[JavaScriptException] {
        &self.bootstrap_errors
    }
}
pub(in crate::page) struct RetiredPageWindow {
    pub(super) realm: javascript::javascript_runtime::JavaScriptRealm,
    pub(super) owners: Rc<PageWindowDocumentOwners>,
}
#[derive(Debug)]
pub(in crate::page) enum PageWindowPublishError {
    StaleWindow,
    SameDocument,
    DocumentNotInstalled,
    RequiresNewWindow,
}

impl PageScripts {
    /// Prepare the new Document domain before any resource discovery.
    pub(in crate::page) fn PrepareNewWindow(
        &self,
        state: Rc<PageState>,
    ) -> Result<PreparedPageWindow, PageWindowPublishError> {
        if state.main.Current().document.borrow().GetDocument().RootHandle()
            == self.owners.window.document.borrow().GetDocument().RootHandle()
        {
            return Err(PageWindowPublishError::SameDocument);
        }
        let web_api = self.window_factory.Create(
            MainDocumentPage::new(&state),
            &state.main.Current().document,
            state.CreateWebApiDOMHost(),
            state.MainWindowPerformanceTiming(),
        );
        {
            let constraints = state.constraints.borrow();
            web_api.ApplyMutation(WebApiMutation::SetViewport {
                width: constraints.available_size.width,
                height: constraints.available_size.height,
                scale: constraints.device_pixel_ratio,
            });
            web_api.ApplyMutation(WebApiMutation::SetPrefersReducedMotion(
                constraints.prefers_reduced_motion,
            ));
        }
        web_api.ApplyMutation(WebApiMutation::SetPreferredColorScheme(
            state.preferred_color_scheme.get(),
        ));
        web_api.ApplyMutation(WebApiMutation::SetForcedColors(state.forced_colors.get()));
        web_api.ApplyMutation(WebApiMutation::SetURL(
            state
                .main.Current().document
                .borrow()
                .GetDocument()
                .DocumentURL()
                .to_owned(),
        ));
        let next = PageWindowScriptSnapshot::Create(
            &state,
            state.main.Current().document.clone(),
            web_api,
            &self.script,
            false,
            None,
        );
        next.window.navigation.SetPreviousWindow(&self.owners.window.navigation);
        Ok(PreparedPageWindow {
            expected: self.owners.clone(),
            next,
        })
    }

    /// Only DocumentLoader's source-selected NewWindow branch calls this.
    /// No caller's invocation/runtime borrow may cross this entry. Bootstrap
    /// installs trusted WebIDL infrastructure; it runs no parser/author script.
    pub(in crate::page) fn CreateNewWindowRealm(
        &self,
        prepared: PreparedPageWindow,
        choice: &loader::document_loader::StaticDocumentWindowChoice,
    ) -> Result<InstalledPageWindow, PageWindowPublishError> {
        if !Rc::ptr_eq(&self.owners, &prepared.expected) {
            return Err(PageWindowPublishError::StaleWindow);
        }
        if choice.SourceDocument()
            != prepared
                .expected
                .window
                .document
                .borrow()
                .GetDocument()
                .RootHandle()
        {
            return Err(PageWindowPublishError::StaleWindow);
        }
        if choice.Disposition() != loader::document_loader::StaticDocumentWindowDisposition::NewWindow {
            return Err(PageWindowPublishError::RequiresNewWindow);
        }
        // LocalDOMWindow::Reset -> FrameDestroyed (1119-1168). Document
        // Shutdown has already completed in FrameLoader; execution-context
        // destruction belongs only to this NewWindow branch.
        self.owners
            .window
            .web_api
            .WindowBindings()
            .borrow_mut()
            .ResetForNewWindow();
        let mut script = self.script.borrow_mut();
        let old_realm = script.InstallNewWindow(prepared.next.window.web_api.RealmGlobalHost());
        let realm = script.Realm().clone();
        prepared.next.document_executor.BindWeak(&realm);
        prepared.next.window.interaction.BindRealm(&realm);
        let bootstrap_errors = prepared
            .next
            .window
            .web_api
            .InstallWindowRealm(script.RuntimeMut(), &realm)
            .unwrap_or_else(|error| std::panic::panic_any(error));
        Ok(InstalledPageWindow {
            prepared,
            old_realm,
            bootstrap_errors,
            disposition: choice.Disposition(),
        })
    }

    /// Same Context/global and Window native identity; fresh Document bindings
    /// have their own HostGraph and wrapper namespace. No WebIDL bootstrap runs.
    pub(in crate::page) fn ReuseInitialWindow(
        &self,
        state: Rc<PageState>,
        choice: &loader::document_loader::StaticDocumentWindowChoice,
    ) -> Result<InstalledPageWindow, PageWindowPublishError> {
        if choice.Disposition()
            != loader::document_loader::StaticDocumentWindowDisposition::ReuseInitialWindow
            || choice.SourceDocument() != self.owners.window.document.borrow().GetDocument().RootHandle()
        {
            return Err(PageWindowPublishError::StaleWindow);
        }
        if state.main.Current().document.borrow().GetDocument().RootHandle()
            == self.owners.window.document.borrow().GetDocument().RootHandle()
        {
            return Err(PageWindowPublishError::SameDocument);
        }
        state.BindWindowEventTiming(
            state.FrameTree().root,
            &state.main.Current().document,
            &state.MainWindowPerformanceTiming(),
        );
        {
            let mut script = self.script.borrow_mut();
            let realm = script.Realm().clone();
            script
                .RuntimeMut()
                .WithHostRuntime(&realm, &mut |runtime| {
                    self.owners.window.navigation.AbortForWindowReuse(runtime)
                })
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
        let web_api = self.window_factory.CreateForReuse(
            MainDocumentPage::new(&state),
            &state.main.Current().document,
            state.CreateWebApiDOMHost(),
            &self.owners.window.web_api,
        );
        let realm = {
            let mut script = self.script.borrow_mut();
            let realm = script.Realm().clone();
            web_api
                .PrepareHostObjectNamespaceForReuse(script.RuntimeMut(), &realm)
                .unwrap_or_else(|error| std::panic::panic_any(error));
            realm
        };
        let next = PageWindowScriptSnapshot::Create(
            &state,
            state.main.Current().document.clone(),
            web_api,
            &self.script,
            true,
            Some(self.owners.window.navigation.clone()),
        );
        Ok(InstalledPageWindow {
            prepared: PreparedPageWindow {
                expected: self.owners.clone(),
                next,
            },
            old_realm: realm,
            bootstrap_errors: Vec::new(),
            disposition: choice.Disposition(),
        })
    }

    /// Called after the new Document services have been assembled. These
    /// stores invoke no script/callback and borrow no DOM. Every task following
    /// this synchronous commit reads one new immutable owner bundle.
    pub(in crate::page) fn PublishNewWindow(
        &mut self,
        installed: InstalledPageWindow,
    ) -> Result<RetiredPageWindow, PageWindowPublishError> {
        if !Rc::ptr_eq(&self.owners, &installed.prepared.expected) {
            return Err(PageWindowPublishError::StaleWindow);
        }
        let PreparedPageWindow { expected: _, next } = installed.prepared;
        // The Page the new Window's owner bundle was prepared for.
        let state = next.state.clone();
        if state.main.Current().document.borrow().GetDocument().RootHandle()
            != next.window.document.borrow().GetDocument().RootHandle()
        {
            return Err(PageWindowPublishError::DocumentNotInstalled);
        }
        self.owners
            .window
            .web_api
            .DOMBindings()
            .borrow_mut()
            .DisassociateWindowDocument();
        if installed.disposition
            == loader::document_loader::StaticDocumentWindowDisposition::ReuseInitialWindow
        {
            let mut script = self.script.borrow_mut();
            let realm = script.Realm().clone();
            next.window.web_api
                .PublishDocumentForReuse(script.RuntimeMut(), &realm);
        }
        next.window.web_api
            .ApplyMutation(WebApiMutation::SetBeginFrameSource(
                state.begin_frame_source.borrow().clone(),
            ));
        state.PublishPreparedDocumentInputs();
        state.ConnectDOMBindings(next.window.web_api.DOMBindings());
        // LocalDOMWindow::InstallNewDocument: the new main Document publishes
        // this Window (the retired Document left its Window when it stopped
        // being the main frame's, PageState::InstallPreparedMainDocument).
        state.main.Current().SetWindow(next.window.clone());
        // LocalDOMWindow::InstallNewDocument: the Document's element event
        // tasks (frame_events) post to this Window.
        state
            .main.Current()
            .BindEventWindow(&next.window.web_api, &next.window.interaction, state.client.clone());
        if let Some(factory) = state.FrameTree().script_factory.get() {
            factory.RebindRootWindow(&next.window);
        }
        self.flush_dynamic_scripts = None;
        let owners = std::mem::replace(&mut self.owners, next);
        Ok(RetiredPageWindow {
            realm: installed.old_realm,
            owners: owners.document_owners.clone(),
        })
    }
}
