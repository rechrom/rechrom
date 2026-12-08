//! LocalDOMWindow, lazy ScriptController context and stable WindowProxy owners.
//! The WindowProxy holds a weak native Frame identity; every access resolves
//! the Frame's current Window and checks its current SecurityOrigin.
use super::local_frame::{LocalFrame, FrameTree};
use super::local_frame_navigation::LocalFrameScriptFactory;
use super::*;
use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind,
};
use javascript::script_engine::ScriptExecutorHandle;
use webapi::dom_bindings::{FrameProperty, FramePropertyGetter};

/// One Document's LocalDOMWindow record (Blink LocalDOMWindow, reached as
/// LocalFrame::DomWindow()): its WebAPI engine, script executor, realm,
/// Document, interaction owner, navigation environment and
/// connected-resource discovery. The main frame's Window and each child
/// frame's Window are this record; it lives on its Document's
/// `FrameDocument::window`.
pub(super) struct FrameWindow {
    pub(super) web_api: WebApiEngine,
    pub(super) executor: ScriptExecutorHandle,
    /// A child Window holds its realm (ScriptController's child context).
    /// The main frame's realm is the Agent ScriptEngine's main realm, which
    /// its Document executor binds weakly; the record does not own it.
    pub(super) realm: Option<JavaScriptRealm>,
    pub(super) document: Rc<DocumentEngine>,
    pub(super) credentialless: bool,
    pub(super) interaction: Rc<crate::interaction_services::PageInteraction>,
    pub(super) navigation: Rc<super::navigation_api::NavigationWindowEnvironment>,
    pub(super) connected: Rc<document_resources::ConnectedResourceDiscovery>,
    /// The LocalFrame this Window belongs to (LocalDOMWindow::GetFrame); its
    /// Page is reached through the frame API.
    pub(super) frame: Weak<LocalFrame>,
}
impl FrameWindow {
    /// The realm a child Window owns (every child Window has one).
    pub(super) fn ChildRealm(&self) -> &JavaScriptRealm {
        self.realm.as_ref().expect("a child Window owns its realm")
    }
}
impl LocalFrame {
    /// LocalFrame::DomWindow(): the Window of the frame's current Document.
    pub(super) fn DomWindow(&self) -> Option<Rc<FrameWindow>> {
        self.runtime.borrow().as_ref().and_then(|runtime| runtime.Window())
    }
}
impl LocalFrameScriptFactory {
    fn PrepareWindow(
        &self,
        frame: &Rc<LocalFrame>,
        runtime: &Rc<FrameDocument>,
        previous: Option<&WebApiEngine>,
    ) -> WebApiEngine {
        let target = Rc::downgrade(frame);
        let original = runtime.document.clone();
        let effects: Rc<dyn Fn(WebApiEffect)> = Rc::new(move |effect| match effect {
            WebApiEffect::DocumentMutation(mutation) => {
                original
                    .ApplyDOMMutation(&mutation)
                    .unwrap_or_else(|error| std::panic::panic_any(error));
                if let Some(frame) = target.upgrade() {
                    frame.ScheduleVisualUpdate();
                }
            }
            WebApiEffect::Navigate(navigation) => {
                if let Some(frame) = target.upgrade() {
                    frame.RequestScriptNavigation(navigation.url, navigation.replace_history);
                }
            }
            WebApiEffect::AnimationTick { .. } => {
                if let Some(frame) = target.upgrade() {
                    frame.ScheduleVisualUpdate();
                }
            }
        });
        let invalidation_frame = Rc::downgrade(frame);
        let host = super::frame_dom_host::FrameWindowDOMHost(
            runtime.clone(),
            frame.domain.clone(),
            frame.state.Identity(),
            runtime.constraints.clone(),
            super::local_frame_scroll::InteractionScrollOwner::new(frame, runtime),
            frame
                .Page()
                .expect("live Frame clock")
                .InteractionEventClock(),
            // FrameDocumentLoader's DocumentResourceHost::InvalidateLifecycle.
            Rc::new(move |invalidation: LifecycleInvalidation| {
                if !invalidation.needs_lifecycle() {
                    return;
                }
                if let Some(frame) = invalidation_frame.upgrade() {
                    frame.ScheduleVisualUpdate();
                }
            }),
        );
        let web_api = if let Some(previous) = previous {
            self.windows
                .CreateWindowForReuse(&runtime.document, host, previous, effects)
        } else {
            self.windows.CreateWindow(
                &runtime.document,
                host,
                effects,
                frame
                    .WindowPerformanceTiming()
                    .expect("native LocalDOMWindow clock"),
            )
        };
        script_runner::local_dom_window::ApplyDocumentURL(&web_api, &runtime.document);
        let constraints = runtime.constraints.borrow();
        script_runner::local_dom_window::ApplyWindowEnvironment(
            &web_api,
            script_runner::local_dom_window::WindowEnvironment {
                width: constraints.available_size.width,
                height: constraints.available_size.height,
                scale: constraints.device_pixel_ratio,
                preferred_color_scheme: None,
                forced_colors: None,
                prefers_reduced_motion: None,
            },
        );
        web_api
    }
    fn FinishWindow(
        &self,
        frame: &Rc<LocalFrame>,
        runtime: &Rc<FrameDocument>,
        web_api: WebApiEngine,
        realm: JavaScriptRealm,
    ) -> Rc<FrameWindow> {
        let executor: ScriptExecutorHandle =
            javascript::script_engine::DocumentScriptExecutor::ForRealm(self.script.clone(), realm.clone());
        let owner = runtime
            .frame_interaction
            .get()
            .expect("Document input owner precedes Window realm");
        let pending_submissions = owner.pending_submissions.clone();
        let clock = frame
            .Page()
            .expect("live Window Page")
            .InteractionEventClock();
        let interaction = Rc::new(
            crate::interaction_services::PageInteraction::InstallWithFrameOwner(
                runtime.document.Handle(),
                web_api.DOMBindings(),
                runtime.interaction_state.clone(),
                runtime.editing.selections.clone(),
                clock,
                runtime.Interaction().expect("Document input owner precedes Window realm"),
                owner.controller.clone(),
            ),
        );
        if frame.Tree().is_some() {
            let client: Rc<dyn interaction::output::FormNavigationPreparation> =
                super::frame_client::FrameClient::For(frame);
            interaction.Engine().Bind(
                interaction::mutation::InteractionBinding::FormNavigationPreparation(Some(client)),
            );
        }
        interaction.BindFrameDomain(frame.domain.clone());
        interaction.BindRealm(&realm);
        runtime.ConnectDOMBindings(frame, web_api.DOMBindings());
        if let Some(ring) = frame
            .Page()
            .and_then(|page| page.kill_ring.borrow().clone())
        {
            interaction
                .Engine()
                .Bind(interaction::mutation::InteractionBinding::KillRing(ring));
        }
        let form_data_frame = Rc::downgrade(frame);
        let form_data_runtime = Rc::downgrade(runtime);
        interaction.SetFormDataTransaction(Rc::new(move |engine, document, token| {
            use interaction::{
                fileapi::FormDataConstructionError as E, output::PrepareFormEntryListResult,
            };
            let frame = form_data_frame
                .upgrade()
                .ok_or(E::InvalidState("The form's Frame is no longer active."))?;
            let runtime = form_data_runtime
                .upgrade()
                .ok_or(E::InvalidState("The form's Document is no longer active."))?;
            if !Rc::ptr_eq(document, &runtime.document.Handle())
                || !frame
                    .runtime
                    .borrow()
                    .as_ref()
                    .is_some_and(|current| Rc::ptr_eq(current, &runtime))
            {
                return Err(E::InvalidState("The form belongs to a retired Document."));
            }
            let page = frame
                .Page()
                .ok_or(E::InvalidState("The form's Page is no longer active."))?;
            // Document::UpdateStyleAndLayout for the form's Document, its
            // ancestors' first.
            page.UpdateStyleAndLayoutForFrame(frame.state.Identity())
                .map_err(|_| E::InvalidState("FormData child layout preparation failed."))?;
            let prepared = {
                let layout = runtime.layout.borrow();
                let output = layout
                    .Query().Output()
                    .ok_or(E::InvalidState("FormData requires current child layout."))?;
                engine
                    .ResumeFormSubmission(
                        document,
                        token,
                        interaction::embedder::editing::PreparedEditingGeometry::new(
                            output,
                        ),
                    )
                    .map_err(interaction::output::FormDataConstructionErrorFor)?
            };
            match prepared {
                Some(PrepareFormEntryListResult::Ready(pending)) => {
                    engine.FinishFormData(document, pending)
                }
                Some(PrepareFormEntryListResult::NeedsLifecycle(_)) => Err(E::InvalidState(
                    "FormData child layout preparation did not complete.",
                )),
                None => Err(E::InvalidState("The form is constructing entry list.")),
            }
        }));
        let completion_frame = Rc::downgrade(frame);
        let completion_runtime = Rc::downgrade(runtime);
        interaction.SetFormSubmissionTransaction(Rc::new(move |engine, document| {
            let (Some(frame), Some(runtime)) = (completion_frame.upgrade(), completion_runtime.upgrade()) else { return; };
            let Some(page) = frame.Page() else { return; };
            loop {
                let Some(submission) = pending_submissions.borrow_mut().pop_front() else { break; };
                // Document::UpdateStyleAndLayout for the form's Document, its
                // ancestors' first.
                if !page.UpdateStyleAndLayoutForFrameOrFail(frame.state.Identity()) {
                    continue;
                }
                let prepared = {
                    let layout = runtime.layout.borrow();
                    layout.Query().Output().map(|output| engine.ResumeFormSubmission(document, submission.token, interaction::embedder::editing::PreparedEditingGeometry::new(output)))
                };
                match prepared {
                    Some(Ok(Some(interaction::output::PrepareFormEntryListResult::Ready(pending)))) => engine.FinishFormSubmission(document, pending, submission.parameters),
                    Some(Ok(None)) => {},
                    Some(Err(error)) => page.client.borrow_mut().DidFail(&format!("form submission: {error:?}")),
                    _ => page.client.borrow_mut().DidFail("form submission has no prepared child layout output"),
                }
            }
        }));
        if let Some(reader) = frame
            .Page()
            .and_then(|page| page.native_file_reader.borrow().clone())
        {
            interaction.SetFormStateFileReader(reader);
        }
        // The Document's connected resource discovery, as the main frame's
        // Window binds its Document's.
        let connected = runtime.connected_resources.clone();
        connected.SetResources(runtime.Resources().expect("child frame ResourceFetcher"));
        let navigation = super::navigation_api::InstallNavigationWindow(
            frame
                .domain
                .upgrade()
                .map_or_else(Weak::new, |domain| domain.page.Downgrade()),
            super::frame_api::FrameDocumentRef::new(frame, runtime),
            &runtime.document,
            &web_api,
            &interaction,
            frame
                .WindowPerformanceTiming()
                .and_then(|timing| timing.ExistingEventTimingSource()),
        );
        let window = Rc::new(FrameWindow {
            navigation,
            web_api,
            executor,
            realm: Some(realm),
            document: runtime.document.clone(),
            credentialless: FrameCredentialless(frame),
            interaction,
            connected: connected.clone(),
            frame: Rc::downgrade(frame),
        });
        // LocalDOMWindow::InstallNewDocument: the Document's element event
        // tasks (frame_events) post to this Window.
        if let Some(page) = frame.Page() {
            runtime
                
                .BindEventWindow(&window.web_api, &window.interaction, page.client.clone());
        }
        let target = Rc::downgrade(frame);
        let original = runtime.document.clone();
        let discovery = connected.clone();
        let resources = runtime.Resources().expect("child frame ResourceFetcher");
        let event_document = Rc::downgrade(&runtime);
        window.web_api.DOMBindings().borrow_mut().SetScopedMutationEmitter(Rc::new(move |mutation, _| {
            script_runner::local_dom_window::ApplyWindowDOMMutation(
                &original,
                &discovery,
                &resources,
                mutation,
                &mut |id| {
                    if let Some(doc) = event_document.upgrade() { doc.QueueImageEvent(id); }
                },
            )?;
            if let Some(frame) = target.upgrade() { frame.ScheduleVisualUpdate(); }
            Ok(())
        }));
        window
    }
    pub(super) fn CreateWindow(
        &self,
        frame: &Rc<LocalFrame>,
        runtime: Rc<FrameDocument>,
    ) -> io::Result<Rc<FrameWindow>> {
        let web_api = self.PrepareWindow(frame, &runtime, None);
        let script = self
            .script
            .upgrade()
            .ok_or_else(|| io::Error::other("Page Agent destroyed"))?;
        let realm = script_runner::local_dom_window::CreateChildWindowRealm(
            &mut script.borrow_mut(),
            &web_api,
        )?;
        Ok(self.FinishWindow(frame, &runtime, web_api, realm))
    }
    pub(super) fn CreateNavigationWindow(
        &self,
        frame: &Rc<LocalFrame>,
        runtime: Rc<FrameDocument>,
        // The Window of the Document this commit replaces, taken from its
        // FrameDocument before the new Document was installed.
        previous: Option<Rc<FrameWindow>>,
    ) -> io::Result<Rc<FrameWindow>> {
        if let Some(previous) = &previous {
            if script_runner::local_dom_window::ShouldReuseDOMWindow(
                &previous.document,
                previous.credentialless,
                &runtime.document,
                FrameCredentialless(frame),
            ) {
                let web_api = self.PrepareWindow(frame, &runtime, Some(&previous.web_api));
                let script = self
                    .script
                    .upgrade()
                    .ok_or_else(|| io::Error::other("Page Agent destroyed"))?;
                script_runner::local_dom_window::ReuseChildWindowRealm(
                    &mut script.borrow_mut(),
                    &web_api,
                    &previous.web_api,
                    previous.ChildRealm(),
                )?;
                return Ok(self.FinishWindow(frame, &runtime, web_api, previous.ChildRealm().clone()));
            }
            script_runner::local_dom_window::RetireWindow(&previous.web_api);
        }
        self.CreateWindow(frame, runtime)
    }
    fn CreateWindowInHost(
        &self,
        frame: &Rc<LocalFrame>,
        runtime: Rc<FrameDocument>,
        host: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Rc<FrameWindow>, JavaScriptException> {
        let web_api = self.PrepareWindow(frame, &runtime, None);
        let realm = script_runner::local_dom_window::CreateChildWindowRealmInHost(host, &web_api)?;
        Ok(self.FinishWindow(frame, &runtime, web_api, realm))
    }
}
/// Root and child bindings use the same FrameTree registry and resolve the
/// original content Frame. No second DOM tree or numeric document projection.
pub(super) fn FrameReader(
    domain: Weak<FrameTree>,
    document: Rc<DocumentEngine>,
) -> FramePropertyGetter {
    Rc::new(move |id, property, host| {
        let Some(domain) = domain.upgrade() else {
            return HostResult {
                value: HostValue::Null(Default::default()),
                ..Default::default()
            };
        };
        let source = {
            let owner = document.borrow();
            let doc = owner.GetDocument();
            doc.FindNodeById(id).and_then(|node| doc.ContentFrame(node))
        };
        let Some(source) = source else {
            return HostResult {
                value: HostValue::Null(Default::default()),
                ..Default::default()
            };
        };
        if source.IsRemoteFrame() {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "remote WindowProxy requires its remote Frame owner",
            );
        }
        let Some(frame) = domain.Frame(source.State().Identity()) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "detached LocalFrame");
        };
        let current_window = frame.DomWindow();
        let window = match current_window {
            Some(window) => window,
            None => {
                let Some(factory) = domain.script_factory.get() else {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        "LocalFrame ScriptController unavailable",
                    );
                };
                let Some(runtime) = frame.runtime.borrow().clone() else {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        "LocalFrame Document unavailable",
                    );
                };
                let window = match factory.CreateWindowInHost(&frame, runtime.clone(), host) {
                    Ok(window) => window,
                    Err(error) => {
                        return HostResult {
                            exception: Some(error),
                            ..Default::default()
                        };
                    }
                };
                runtime.SetWindow(window.clone());
                frame
                    .domain
                    .upgrade()
                    .expect("live child input domain")
                    .BindChildEventHandler(frame.state.Identity());
                window
            }
        };
        if property == FrameProperty::ContentDocument {
            return script_runner::window_proxy::ContentDocument(
                host,
                &document,
                &window.document,
                window.ChildRealm(),
            );
        }
        let existing = frame.navigation.borrow().proxy.clone();
        if let Some(proxy) = existing {
            return HostResult {
                value: proxy,
                ..Default::default()
            };
        }
        // The proxy has stable Frame identity across Document commits; the
        // frame keeps it (LocalFrame's WindowProxyManager).
        let result = script_runner::window_proxy::CreateWindowProxy(
            host,
            Rc::new(FrameWindowProxyTarget(Rc::downgrade(&frame))),
            Rc::downgrade(&document),
        );
        if result.Succeeded() {
            frame.navigation.borrow_mut().proxy = Some(result.value.clone());
        }
        result
    })
}
/// WebIDL Window conversion uses the existing Frame's Window/proxy identity,
/// without reading author properties or creating another Window registry.
pub(super) fn WindowViewConverter(
    domain: Weak<FrameTree>,
) -> webapi::dom_bindings::DOMWindowViewConverter {
    Rc::new(move |value, host| {
        let domain = domain.upgrade()?;
        let factory = domain.script_factory.get()?;
        if let Some(root) = factory.RootInteraction() {
            if let Some(realm) = root.WindowRealm() {
                let mut same = false;
                host.WithRealm(&realm, &mut |host| {
                    let global = host.GlobalObject();
                    same = host.IsSameObject(value, &global);
                })
                .ok()?;
                if same {
                    return root.WindowView();
                }
            }
        }
        for frame in domain.frames.borrow().values() {
            let Some(window) = frame.DomWindow() else {
                continue;
            };
            let navigation = frame.navigation.borrow();
            if navigation
                .proxy
                .as_ref()
                .is_some_and(|proxy| host.IsSameObject(value, proxy))
            {
                return window.interaction.WindowView();
            }
            let mut same = false;
            host.WithRealm(window.ChildRealm(), &mut |host| {
                let global = host.GlobalObject();
                same = host.IsSameObject(value, &global);
            })
            .ok()?;
            if same {
                return window.interaction.WindowView();
            }
        }
        None
    })
}
pub(super) fn WindowViewProjector(
    domain: Weak<FrameTree>,
) -> webapi::dom_bindings::DOMWindowViewProjector {
    Rc::new(move |view| {
        let domain = domain.upgrade()?;
        let factory = domain.script_factory.get()?;
        if let Some(root) = factory.RootInteraction() {
            if root
                .WindowView()
                .is_some_and(|current| Rc::ptr_eq(view, &current))
            {
                return Some(
                    factory
                        .RootDOMBindings()?
                        .borrow()
                        .HostObjectNamespace()?
                        .Wrap(HostValue::Object(
                            javascript::javascript_runtime::HostObjectRef { id: 0 },
                        )),
                );
            }
        }
        for frame in domain.frames.borrow().values() {
            let Some(window) = frame.DomWindow() else {
                continue;
            };
            let navigation = frame.navigation.borrow();
            if window
                .interaction
                .WindowView()
                .is_some_and(|current| Rc::ptr_eq(view, &current))
            {
                if let Some(proxy) = navigation.proxy.as_ref() {
                    return Some(proxy.clone());
                }
                return Some(
                    window
                        .web_api
                        .DOMBindings()
                        .borrow()
                        .HostObjectNamespace()?
                        .Wrap(HostValue::Object(
                            javascript::javascript_runtime::HostObjectRef { id: 0 },
                        )),
                );
            }
        }
        // DOMWindow::Wrap (dom_window.cc:248-260) returns null when the native
        // Window no longer has a Frame and no existing wrapper was retained.
        Some(HostValue::Null(Default::default()))
    })
}
/// The WindowProxy target of a frame: its current Window.
struct FrameWindowProxyTarget(Weak<LocalFrame>);
impl script_runner::window_proxy::WindowProxyTarget for FrameWindowProxyTarget {
    fn CurrentWindow(&self) -> Result<(Rc<DocumentEngine>, JavaScriptRealm), &'static str> {
        let frame = self.0.upgrade().ok_or("detached WindowProxy")?;
        let window = frame
            .DomWindow()
            .ok_or("WindowProxy has no current Window")?;
        Ok((window.document.clone(), window.ChildRealm().clone()))
    }
}

impl FrameTree {
    pub(super) fn QueueOwnerLoadEvent(
        &self,
        frame: &Rc<LocalFrame>,
        delay: Option<dom::load_event_delay_count::LoadEventDelayLease>,
    ) {
        let Some(owner) = frame.state.Owner() else {
            return;
        };
        let Some(document) = self.Document(frame.parent) else {
            return;
        };
        let Some(factory) = self.script_factory.get() else {
            return;
        };
        let (window, bindings, engine) = if frame.parent == self.root {
            let (Some(window), Some(bindings), Some(interaction)) = (
                factory.RootWindowBindings(),
                factory.RootDOMBindings(),
                factory.RootInteraction(),
            ) else {
                return;
            };
            (window, bindings, interaction.Engine().clone())
        } else {
            let Some(parent) = self.Frame(frame.parent) else {
                return;
            };
            let Some(window) = parent.DomWindow() else {
                return;
            };
            (
                window.web_api.WindowBindings().clone(),
                window.web_api.DOMBindings().clone(),
                window.interaction.Engine().clone(),
            )
        };
        let domain = frame.domain.clone();
        window.borrow_mut().EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let _delay = delay;
                let present = document
                    .borrow()
                    .GetDocument()
                    .FindNodeById(owner.Id())
                    .is_some();
                if present {
                    DispatchDOMEvent(
                        &document,
                        &bindings,
                        &engine,
                        &domain,
                        owner.Id(),
                        EventType::kLoad,
                        runtime,
                        realm,
                    );
                }
            }),
            None,
        );
    }
}
fn DispatchDOMEvent(
    document: &DocumentEngine,
    _bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
    engine: &interaction::Interaction<'static>,
    domain: &Weak<FrameTree>,
    id: u64,
    kind: EventType,
    runtime: &mut dyn JavaScriptRuntime,
    realm: &JavaScriptRealm,
) {
    let owner = domain
        .upgrade()
        .and_then(|domain| domain.InteractionForDocument(&document.Handle()));
    if let Some(owner) = owner {
        runtime
            .WithHostRuntime(realm, &mut |runtime| {
                owner.WithScriptRuntime(runtime, |engine| {
                    engine.DispatchNativeDOMEvent(
                        LoadOrErrorEvent(engine, kind),
                        id,
                        &document.Handle(),
                    );
                });
            })
            .unwrap_or_else(|error| std::panic::panic_any(error));
        return;
    }
    let runtime = RefCell::new(runtime);
    let listeners = Rc::new(
        |invocation: &EventListenerInvocation<'_>,
         source_document: &interaction::mutation::InteractionDocument,
         _: &interaction::output::InteractionDOMMutationEmitter| {
            let Some(domain) = domain.upgrade() else {
                return Default::default();
            };
            let Some(page) = domain.main_frame.Page() else {
                return Default::default();
            };
            let Some(interaction) = domain.InteractionForDocument(source_document) else {
                return Default::default();
            };
            interaction.DispatchListeners(
                source_document,
                invocation,
                &mut **runtime.borrow_mut(),
                realm,
                &mut |error| page.client.borrow_mut().DidReportScriptError(error),
            )
        },
    );
    let event = LoadOrErrorEvent(engine, kind);
    engine
        .WithScopedListeners(listeners)
        .DispatchNativeDOMEvent(event, id, &document.Handle());
}
// Source html_frame_owner_element.cc / html_script_element.cc callers:
// DispatchEvent(*Event::Create(kLoad or kError)), a plain Event that neither
// bubbles nor cancels. `kind` is kLoad, or kCustom for error.
fn LoadOrErrorEvent(
    engine: &interaction::Interaction<'_>,
    kind: EventType,
) -> interaction::events::EventRef {
    use interaction::events::{Event, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(Event::CreateWithType(
        if kind == EventType::kLoad { "load" } else { "error" },
        clock.as_ref(),
    ))
}

pub(super) fn FrameCredentialless(frame: &LocalFrame) -> bool {
    let Some(owner) = frame.state.Owner() else {
        return false;
    };
    let Some(document) = frame.owner_document.upgrade() else {
        return false;
    };
    let document = document.borrow();
    let doc = document.GetDocument();
    doc.FindNodeById(owner.Id())
        .is_some_and(|node| doc.Node(node).FindAttribute("credentialless").is_some())
}
impl FrameWindow {
    pub(super) fn RunTaskTurn(&self, milliseconds: f64) {
        self.executor.WithRuntimeAndRealm(&mut |runtime, realm| {
            self.web_api
                .RunTaskTurn(runtime, realm, milliseconds, &mut |error| {
                    if let Some(page) = self.frame.upgrade().and_then(|frame| frame.Page()) {
                        page.client.borrow_mut().DidReportScriptError(error);
                    }
                });
            runtime.PerformMicrotaskCheckpoint();
        });
    }
}
impl FrameTree {
    pub(super) fn ChildTaskDeadline(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        if !self.form_state_tasks.borrow().is_empty() {
            return Some(now);
        }
        if self
            .frames
            .borrow()
            .values()
            .any(|frame| frame.navigation.borrow().HasPendingNavigation())
        {
            return Some(now);
        }
        self.frames
            .borrow()
            .values()
            .filter_map(|frame| {
                frame
                    .DomWindow()
                    .and_then(|window| window.web_api.NextTaskDeadline(now))
            })
            .min()
    }
}

impl FrameTree {
    /// Resolve the actual Document's current Window through the original Frame
    /// registry. No DOM/layout projection or borrowed registry entry crosses JS.
    pub(crate) fn InteractionForDocument(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<crate::interaction_services::PageInteraction>> {
        // The main frame's current Document: its interaction owner is
        // published before its Window, so it is read from the Document.
        if let Some(main) = self.main_frame.CurrentDocument() {
            if Rc::ptr_eq(&main.document.Handle(), document) {
                return main
                    .popup_interaction
                    .borrow()
                    .upgrade()
                    .filter(|owner| owner.OwnsDocument(document));
            }
        }
        for frame in self.frames.borrow().values() {
            // The Window of the frame's current Document.
            if let Some(window) = frame.DomWindow() {
                if window.interaction.OwnsDocument(document) {
                    return Some(window.interaction.clone());
                }
            }
        }
        None
    }
}

/// Element::GetInnerTextWithoutUpdate (element_inner_text.cc:511-513):
/// Interaction's ElementInnerTextCollector over `output`'s resident
/// LayoutObjects (`LayoutNode::InnerTextLayoutFacts` / `ForEachInnerTextRun`)
/// for `element`; the door of HTMLElement.innerText's getter.
pub(crate) fn ElementInnerTextFromLayout(
    output: Option<&layout::result::LayoutOutput<'_>>,
    document: &dom::Document,
    element: dom::Element,
) -> Option<Vec<u16>> {
    use interaction::embedder::editing::{ElementInnerText, InnerTextFacts, InnerTextLayoutFns};
    let facts = |node: u64| {
        let node = output?.Node(node)?;
        let facts = node.InnerTextLayoutFacts();
        Some(InnerTextFacts {
            visible: facts.visible,
            block_level: facts.block_level,
            table_cell: facts.table_cell,
            table_row: facts.table_row,
            cell_has_next: facts.cell_has_next,
            row_needs_newline: facts.row_needs_newline,
        })
    };
    let runs = |node: u64, emit: &mut dyn FnMut(&[u16])| {
        if let Some(node) = output.and_then(|output| output.Node(node)) {
            node.ForEachInnerTextRun(&mut |text, start, end| {
                if let Some(run) = text.Span16().and_then(|units| units.get(start as usize..end as usize)) {
                    emit(run);
                }
            });
        }
    };
    let index = element.Index(document)?;
    Some(ElementInnerText(
        document,
        index,
        false,
        &InnerTextLayoutFns {
            facts: &facts,
            runs: &runs,
        },
    ))
}
