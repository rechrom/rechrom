//! Optional JavaScript/Web API runtime used by LoaderEngine's loading scheduler.
use super::*;
use interaction::events::EventListenerInvocation;
use javascript::script_engine::ScriptExecutor;
use script_runner::{
    dynamic_scripts::DynamicScriptTasks,
    script_scheduler::{LifecycleEventType, ScriptScheduler},
    LoaderScriptServices,
};

mod owners;

/// Script-side values needed when installing a document's interaction facade.
pub(super) struct PageScriptInteractionEnvironment {
    pub executor: javascript::script_engine::ScriptExecutorHandle,
    pub bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    pub script: Rc<RefCell<ScriptEngine>>,
    pub window: Rc<RefCell<WindowJavaScriptBindings>>,
}

pub(super) struct PageScripts {
    script: Rc<RefCell<ScriptEngine>>,
    owners: Rc<owners::PageWindowScriptSnapshot>,
    window_factory: owners::PageWindowScriptFactory,
    script_client: Rc<RefCell<dyn ScriptLoadClient>>,
    flush_dynamic_scripts: Option<Rc<dyn Fn()>>,
}
impl PageScripts {
    pub(super) fn SetScriptLoadClient(&mut self, client: Rc<RefCell<dyn ScriptLoadClient>>) {
        self.script_client = client;
    }
    pub(super) fn TraverseToHistoryItem(
        &self,
        item: Arc<navigation_history::HistoryItemSnapshot>,
    ) -> bool {
        self.owners.navigation.TraverseToHistoryItem(item)
    }
    pub(super) fn TraverseToHistoryEntry(&self, key: &str) -> bool {
        self.owners.navigation.TraverseToHistoryEntry(key)
    }
    pub(super) fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.owners
            .web_api
            .EventListenerInterest()
            .HasPointerRawUpdateEventHandlers()
    }

    pub(super) fn GarbageCollectionRequested(&self) -> bool {
        self.script.borrow().GarbageCollectionRequested()
    }

    pub(super) fn CollectGarbage(&mut self) {
        self.script.borrow_mut().CollectGarbage();
    }

    pub(super) fn MemoryDiagnostics(
        &self,
    ) -> (
        Option<javascript::javascript_runtime::JavaScriptMemoryDiagnostics>,
        webapi::dom_bindings::DOMHostMemoryDiagnostics,
    ) {
        (
            self.script.borrow().MemoryDiagnostics(),
            self.owners
                .web_api
                .DOMBindings()
                .borrow()
                .MemoryDiagnostics(),
        )
    }
    pub(super) fn HasBlockingWheelListener(&self) -> bool {
        self.owners
            .web_api
            .DOMBindings()
            .borrow()
            .HasBlockingListener("wheel")
    }
    pub(super) fn BlockingWheelListenerTargets(&self) -> Vec<u64> {
        self.owners
            .web_api
            .DOMBindings()
            .borrow()
            .BlockingListenerTargets("wheel")
    }
    // cpp: browser/browser.cc:610-737
    pub(super) fn new(
        state: Rc<PageState>,
        environment: ScriptEnvironment,
        script_client: Rc<RefCell<dyn ScriptLoadClient>>,
    ) -> Self {
        let ScriptEnvironment {
            runtime,
            xhr,
            user_agent,
        } = environment;
        let client = state.client.clone();
        let window_factory = owners::PageWindowScriptFactory::new(xhr, user_agent);
        let web_api = window_factory.Create(
            &state,
            &state.document,
            state.CreateWebApiDOMHost(),
            state.window_performance_timing.clone(),
        );
        state.ConnectDOMBindings(web_api.DOMBindings());
        {
            let c = state.constraints.borrow();
            web_api.ApplyMutation(WebApiMutation::SetViewport {
                width: c.available_size.width,
                height: c.available_size.height,
                // LocalFrame::DevicePixelRatio is the inspector override
                // (host DSF / layout zoom) multiplied by LayoutZoomFactor.
                // ConstraintSpace already stores their resolved product.
                scale: c.device_pixel_ratio,
            });
        }
        web_api.ApplyMutation(WebApiMutation::SetPreferredColorScheme(
            state.preferred_color_scheme.get(),
        ));
        web_api.ApplyMutation(WebApiMutation::SetPrefersReducedMotion(
            state.constraints.borrow().prefers_reduced_motion,
        ));
        web_api.ApplyMutation(WebApiMutation::SetForcedColors(state.forced_colors.get()));
        let mut script = ScriptEngine::new(runtime, web_api.WindowBindings().clone());
        let realm = script.Realm().clone();
        web_api
            .BindInitialHostObjectNamespace(script.RuntimeMut(), &realm)
            .unwrap_or_else(|error| std::panic::panic_any(error));
        web_api.BindRuntime(script.Realm());
        let bootstrap_sources = WebApiEngine::BootstrapSources();
        let started = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        let bootstrap_bytes = bootstrap_sources
            .iter()
            .map(|source| source.source.len())
            .sum::<usize>();
        let bootstrap_errors = script.EvaluateBootstrap(&bootstrap_sources);
        if let Some(start) = started {
            eprintln!(
                "javascript-realm-profile phase=bootstrap bytes={} ms={:.3}",
                bootstrap_bytes,
                start.elapsed().as_secs_f64() * 1000.
            );
        }
        for error in bootstrap_errors {
            client.borrow_mut().DidReportScriptError(&error);
        }
        let script = Rc::new(RefCell::new(script));
        let owners = owners::PageWindowScriptSnapshot::Create(
            &state,
            state.document.clone(),
            web_api,
            &script,
            true,
            None,
        );
        let factory = Rc::new(super::local_frame_navigation::LocalFrameScriptFactory::new(
            Rc::downgrade(&script),
            window_factory.xhr.clone(),
            window_factory.user_agent.clone(),
            owners.web_api.DOMBindings(),
            owners.web_api.WindowBindings(),
            &owners.interaction,
        ));
        assert!(state
            .local_frames
            .get()
            .unwrap()
            .script_factory
            .set(factory)
            .is_ok());
        Self {
            script,
            owners,
            window_factory,
            script_client,
            flush_dynamic_scripts: None,
        }
    }
    pub(super) fn InteractionEnvironment(&self) -> PageScriptInteractionEnvironment {
        self.owners.InteractionEnvironment()
    }
    pub(super) fn Engine(&self) -> ::interaction::Interaction<'static> {
        self.owners.interaction.Engine().clone()
    }
    pub(super) fn Executor(&self) -> javascript::script_engine::ScriptExecutorHandle {
        self.owners.executor.clone()
    }
    pub(super) fn InitializeWindowNavigation(
        &self,
        loader: Rc<loader::document_loader::DocumentLoaderNavigationState>,
    ) {
        self.owners
            .executor
            .WithRuntimeAndRealm(&mut |runtime, realm| {
                let _ = runtime.WithHostRuntime(realm, &mut |host_runtime| {
                    self.owners
                        .navigation
                        .InitializeCommitted(loader.clone(), host_runtime);
                });
            });
    }
    pub(super) fn SetURL(&self, url: String) {
        self.owners
            .web_api
            .ApplyMutation(WebApiMutation::SetURL(url));
    }
    pub(super) fn SetPreferredColorScheme(&self, preference: PreferredColorScheme) {
        self.owners
            .web_api
            .ApplyMutation(WebApiMutation::SetPreferredColorScheme(preference));
    }
    pub(super) fn SetForcedColors(&self, forced_colors: ForcedColors) {
        self.owners
            .web_api
            .ApplyMutation(WebApiMutation::SetForcedColors(forced_colors));
    }
    pub(super) fn ResizeViewport(&self, width: f64, height: f64, effective_scale: f64) {
        self.owners
            .web_api
            .ApplyMutation(WebApiMutation::SetViewport {
                width,
                height,
                scale: effective_scale,
            });
    }
    pub(super) fn FinishLoad(
        &mut self,
        scheduler: Option<&mut ScriptScheduler>,
        executor: &dyn ScriptExecutor,
    ) {
        if self
            .owners
            .state
            .document
            .borrow()
            .GetDocument()
            .LoadEventFinished()
        {
            return;
        }
        self.owners
            .web_api
            .ApplyMutation(WebApiMutation::SetDocumentReadyState("complete".into()));
        let scheduler = scheduler.expect("script loading requires its lifecycle scheduler");
        executor.WithRuntimeAndRealm(&mut |runtime, realm| {
            scheduler.DispatchLifecycleEvent(
                LifecycleEventType::kReadyStateChange,
                runtime,
                realm,
                &mut *self.script_client.borrow_mut(),
            );
        });
        self.Checkpoint();
        // Source: LocalDOMWindow::DispatchLoadEvent (2331-2343) dispatches to
        // Window with Document as legacy target, without a node event path.
        self.owners
            .state
            .document
            .borrow()
            .GetDocument()
            .SetLoadEventProgress(
                dom::document_parser_lifecycle::DocumentLoadEventProgress::InProgress,
            );
        executor.WithRuntimeAndRealm(&mut |runtime, realm| {
            scheduler.DispatchLifecycleEvent(
                LifecycleEventType::kLoad,
                runtime,
                realm,
                &mut *self.script_client.borrow_mut(),
            );
        });
        self.Checkpoint();
        self.owners
            .state
            .document
            .borrow()
            .GetDocument()
            .SetLoadEventProgress(
                dom::document_parser_lifecycle::DocumentLoadEventProgress::Completed,
            );
        self.FlushTasks();
    }
    pub(super) fn DidPaint(&mut self) {
        self.owners.interaction.DidPaint();
    }
    /// LocalFrameView::RunResizeObserverSteps -> NotifyResizeObservers
    /// (local_frame_view.cc:2242-2280, 2744-2763) for the root Window: the
    /// callbacks run in this Window's invocation, followed by the
    /// microtask checkpoint.
    pub(super) fn NotifyResizeObservers(&mut self) -> webapi::dom_bindings::ResizeObserverSteps {
        let realm = self.script.borrow().Realm().clone();
        let owners = self.owners.clone();
        let mut steps = webapi::dom_bindings::ResizeObserverSteps::Settled;
        let mut script = self.script.borrow_mut();
        let _ = script.RuntimeMut().WithHostRuntime(&realm, &mut |runtime| {
            steps = owners.web_api.NotifyResizeObservers(runtime);
        });
        drop(script);
        if steps == webapi::dom_bindings::ResizeObserverSteps::Delivered {
            self.Checkpoint();
        }
        steps
    }
    /// LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
    /// DidLayout (local_frame_view.cc:1894-1920) for the root Window.
    pub(super) fn FontFaceSetDidLayout(&self) {
        self.owners.web_api.FontFaceSetDidLayout();
    }
    /// LocalFrameView::ClearResizeObserverLimit for the root Window.
    pub(super) fn ClearResizeObserverLimit(&self) {
        self.owners.web_api.ClearResizeObserverLimit();
    }
    /// One IntersectionObserverController task of the frame domain
    /// (kInternalIntersectionObserver): the root Window's observer
    /// callbacks it delivers run in this Window's invocation, followed by
    /// the microtask checkpoint.
    pub(super) fn RunIntersectionTask(&mut self, domain: &super::local_frame::LocalFrameDomain) {
        if !domain.HasIntersectionTask() {
            return;
        }
        let realm = self.script.borrow().Realm().clone();
        let owners = self.owners.clone();
        let mut script = self.script.borrow_mut();
        let _ = script.RuntimeMut().WithHostRuntime(&realm, &mut |runtime| {
            owners
                .web_api
                .WithObserverRuntime(runtime, || domain.RunIntersectionTask());
        });
        drop(script);
        self.Checkpoint();
    }
    /// Dispatch the CSSOM View per-frame scroll event queue before rAF.
    /// Blink's Document::EnqueueScrollEventForNode stores these events in the
    /// ScriptedAnimationController; they must not wait behind ordinary network,
    /// timer, or image tasks.
    pub(super) fn DispatchPendingScrollEvents(&mut self) {
        let targets = self.owners.state.document.TakePendingScrollEvents();
        if targets.is_empty() {
            return;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.DispatchPendingScrollEvents");
        trace.set("targets", targets.len() as f64);
        for target in targets {
            let (exists, is_document) = {
                let owner = self.owners.state.document.borrow();
                let tree = owner.GetDocument();
                (
                    tree.FindNodeById(target).is_some(),
                    tree.Node(tree.Root()).Id() == target,
                )
            };
            if !exists {
                continue;
            }
            let engine = self.Engine();
            // Source scroll_event_dispatch: the Document's scroll event is
            // Event::CreateBubble(kScroll), an element's Event::Create(kScroll).
            let event = {
                use ::interaction::events::{Event, EventRef};
                let clock = engine.Query().EventClock();
                EventRef::new(if is_document {
                    Event::CreateBubble("scroll", clock.as_ref())
                } else {
                    Event::CreateWithType("scroll", clock.as_ref())
                })
            };
            let realm = self.script.borrow().Realm().clone();
            let mut script = self.script.borrow_mut();
            let runtime = RefCell::new(script.RuntimeMut());
            let listeners = Rc::new(
                |invocation: &EventListenerInvocation<'_>,
                 source_document: &::interaction::mutation::InteractionDocument,
                 _: &::interaction::output::InteractionDOMMutationEmitter| {
                    self.owners.interaction.DispatchListeners(
                        source_document,
                        invocation,
                        &mut **runtime.borrow_mut(),
                        &realm,
                        &mut |error| {
                            self.owners
                                .state
                                .client
                                .borrow_mut()
                                .DidReportScriptError(error)
                        },
                    )
                },
            );
            engine.WithScopedListeners(listeners).DispatchNativeDOMEvent(
                event,
                target,
                &self.owners.document.Handle(),
            );
        }
        self.Checkpoint();
    }
    pub(super) fn DispatchImageEvent(&mut self, id: u64, loaded: bool) {
        self.owners.state.QueueImageEvent(id, loaded);
    }
    pub(super) fn DispatchStyleSheetEvent(&mut self, id: u64, signature: String, loaded: bool) {
        self.owners
            .state
            .QueueStyleSheetEvent(id, signature, loaded);
    }
    pub(super) fn LoaderServices(&self) -> LoaderScriptServices {
        self.owners.LoaderServices()
    }

    pub(super) fn InstallDynamicScriptHooks(&mut self, dynamic: &Rc<DynamicScriptTasks>) {
        let weak_prepare = Rc::downgrade(&dynamic);
        self.owners
            .state
            .connected_resources
            .SetScriptPreparer(Some(Rc::new(move |tree, node| {
                if let Some(dynamic) = weak_prepare.upgrade() {
                    dynamic.PrepareConnectedScript(tree, node, true)?;
                }
                Ok(())
            })));
        let flush_dynamic_scripts: Rc<dyn Fn()> = {
            let weak_window = Rc::downgrade(self.owners.web_api.WindowBindings());
            let weak_dynamic = Rc::downgrade(&dynamic);
            let client = self.script_client.clone();
            Rc::new(move || {
                if let (Some(window), Some(dynamic)) =
                    (weak_window.upgrade(), weak_dynamic.upgrade())
                {
                    dynamic.EnqueuePreparedTasks(&window, client.clone());
                }
            })
        };
        self.flush_dynamic_scripts = Some(flush_dynamic_scripts.clone());
        let weak_window = Rc::downgrade(self.owners.web_api.WindowBindings());
        let weak_state = Rc::downgrade(&self.owners.state);
        let weak_bindings = Rc::downgrade(self.owners.web_api.DOMBindings());
        let engine = self.Engine();
        self.owners
            .web_api
            .SetTaskRegistrationFlusher(Rc::new(move || {
                let _trace = browser_tracing::span("task", "Page.FlushTaskRegistrations");
                flush_dynamic_scripts();
                if let Some(window) = weak_window.upgrade() {
                    if let (Some(state), Some(bindings)) =
                        (weak_state.upgrade(), weak_bindings.upgrade())
                    {
                        EnqueueImageEventTasks(&state, &window, &bindings, &engine);
                        EnqueueStyleSheetEventTasks(&state, &window, &bindings, &engine);
                    }
                }
            }));
    }
    #[cfg(test)]
    pub(super) fn DrainImageEventTasks(&mut self) {
        while !self.owners.state.pending_image_events.borrow().is_empty() {
            self.FlushTasks();
            let client = self.owners.state.client.clone();
            let mut script = self.script.borrow_mut();
            let (runtime, realm) = script.RuntimeAndRealm();
            self.owners
                .web_api
                .RunTaskTurn(runtime, realm, 0.0, &mut |error| {
                    client.borrow_mut().DidReportScriptError(error)
                });
        }
    }
    pub(super) fn FlushTasks(&self) {
        EnqueueSelectionchangeEventTasks(
            &self.owners.state,
            self.owners.web_api.WindowBindings(),
            self.owners.web_api.DOMBindings(),
            &self.Engine(),
        );
        EnqueueImageEventTasks(
            &self.owners.state,
            self.owners.web_api.WindowBindings(),
            self.owners.web_api.DOMBindings(),
            &self.Engine(),
        );
        EnqueueStyleSheetEventTasks(
            &self.owners.state,
            self.owners.web_api.WindowBindings(),
            self.owners.web_api.DOMBindings(),
            &self.Engine(),
        );
        if let Some(flush) = &self.flush_dynamic_scripts {
            flush();
        }
    }
    fn ScheduleCustomElementBackupReactions(&self) {
        self.owners
            .web_api
            .DOMBindings()
            .borrow_mut()
            .ScheduleCustomElementBackupReactions()
            .expect("current Document Agent accepts its backup reaction microtask");
    }
    pub(super) fn Checkpoint(&mut self) {
        self.ScheduleCustomElementBackupReactions();
        let errors = self.script.borrow_mut().Checkpoint();
        self.ReportCheckpointEffects(errors);
    }
    fn ReportCheckpointEffects(&mut self, errors: Vec<JavaScriptException>) {
        for error in errors {
            self.owners
                .state
                .client
                .borrow_mut()
                .DidReportScriptError(&error);
        }
        for error in self.owners.interaction.TakePendingExceptions() {
            self.script_client.borrow_mut().DidReportScriptError(&error);
        }
        self.FlushTasks();
    }
    // cpp: browser/browser.cc:905-920
    pub(super) fn Evaluate(
        &mut self,
        source: &str,
        source_name: &str,
    ) -> io::Result<JavaScriptResult> {
        self.EvaluateWithDirectExceptionReporting(source, source_name, true)
    }
    pub(super) fn EvaluateForInspector(
        &mut self,
        source: &str,
        source_name: &str,
    ) -> io::Result<JavaScriptResult> {
        self.EvaluateWithDirectExceptionReporting(source, source_name, false)
    }
    fn EvaluateWithDirectExceptionReporting(
        &mut self,
        source: &str,
        source_name: &str,
        report_direct_exception: bool,
    ) -> io::Result<JavaScriptResult> {
        self.ScheduleCustomElementBackupReactions();
        let execution = self.script.borrow_mut().Evaluate(source, source_name);
        if report_direct_exception {
            if let Some(error) = &execution.result.exception {
                self.owners
                    .state
                    .client
                    .borrow_mut()
                    .DidReportScriptError(error);
            }
        }
        self.ReportCheckpointEffects(execution.pending_exceptions);
        Ok(execution.result)
    }
    pub(super) fn SetBeginFrameSource(
        &self,
        source: Option<std::sync::Arc<dyn foundation::begin_frame::BeginFrameSource>>,
    ) {
        self.owners
            .web_api
            .ApplyMutation(WebApiMutation::SetBeginFrameSource(source));
    }
    /// PendingAnimations::Update's promise notifications settle in a
    /// posted Window task (`webapi::WebApiEngine::PostAnimationNotifications`).
    pub(super) fn PostAnimationNotifications(&self) {
        self.owners.web_api.PostAnimationNotifications();
    }
    pub(super) fn HasPendingAnimationFrames(&self) -> bool {
        self.owners.web_api.HasPendingAnimationFrames()
    }
    pub(super) fn NextTaskDeadline(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        [
            self.owners.web_api.NextTaskDeadline(now),
            self.owners
                .state
                .local_frames
                .get()
                .unwrap()
                .ChildTaskDeadline(now),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub(super) fn RunAnimationFrameCallbacks(
        &mut self,
        frame_time: std::time::Instant,
    ) -> io::Result<()> {
        let client = self.owners.state.client.clone();
        let mut script = self.script.borrow_mut();
        let (runtime, realm) = script.RuntimeAndRealm();
        self.owners
            .web_api
            .RunAnimationFrameCallbacks(runtime, realm, frame_time, &mut |error| {
                client.borrow_mut().DidReportScriptError(error)
            });
        for error in self.owners.interaction.TakePendingExceptions() {
            self.script_client.borrow_mut().DidReportScriptError(&error);
        }
        self.FlushTasks();
        Ok(())
    }
    pub(super) fn PumpModuleTasks(
        &mut self,
        scheduler: &mut ScriptScheduler,
        executor: &dyn ScriptExecutor,
        limit: usize,
    ) -> io::Result<usize> {
        self.FlushTasks();
        let mut progressed = 0;
        executor.WithRuntimeAndRealm(&mut |runtime, realm| {
            progressed = scheduler.PumpModules(runtime, realm, limit);
        });
        if progressed != 0 {
            // A completed module-fetch/compile step is a JavaScript task. Its
            // microtask checkpoint resumes host-deferred import() promises;
            // postponing that checkpoint until an unrelated Window task can
            // leave a fully prepared graph permanently pending when no other
            // transport wake remains. This is the Page-owned equivalent of
            // Chromium's task-end MicrotasksScope checkpoint.
            self.Checkpoint();
        }
        Ok(progressed)
    }

    pub(super) fn RunHostTaskTurn(&mut self, milliseconds: f64) -> io::Result<()> {
        self.ScheduleCustomElementBackupReactions();
        let client = self.owners.state.client.clone();
        let mut script = self.script.borrow_mut();
        let (runtime, realm) = script.RuntimeAndRealm();
        self.owners
            .web_api
            .RunTaskTurn(runtime, realm, milliseconds, &mut |error| {
                client.borrow_mut().DidReportScriptError(error)
            });
        drop(script);
        self.Checkpoint();
        Ok(())
    }
    /// The kMiscPlatformAPI popup task borrows this Window's current runtime
    /// only for its dispatch, then performs the ordinary task-end checkpoint.
    pub(super) fn RunInteractionTask(
        &mut self,
        task: super::popup_tasks::PageInteractionTask,
    ) -> io::Result<()> {
        self.ScheduleCustomElementBackupReactions();
        let mut failure = None;
        let ran = task.AdvanceInteraction(&mut |mutation| {
            self.AdvanceRootInteraction(mutation, None)
                .unwrap_or_else(|error| {
                    let message = error.to_string();
                    failure = Some(error);
                    Err(interaction::output::InteractionError::SourceInput(
                        message,
                    ))
                })
        });
        if let Some(error) = failure {
            return Err(error);
        }
        match ran {
            Ok(result) => result,
            Err(
                super::popup_tasks::PageInteractionTask::FormRestore(task)
                | super::popup_tasks::PageInteractionTask::FormNavigation(task)
                | super::popup_tasks::PageInteractionTask::AnchorNavigation(task),
            ) => self.RunInteractionClosureTask(task),
            Err(super::popup_tasks::PageInteractionTask::LayoutShiftInputTimer) => Ok(()),
            Err(_) => unreachable!("child task routed by Page"),
        }
    }
    /// A Page closure task (form restore, form or anchor navigation) runs in
    /// the Window invocation with this realm's listeners in scope.
    fn RunInteractionClosureTask(
        &mut self,
        task: Rc<RefCell<Option<Box<dyn FnOnce()>>>>,
    ) -> io::Result<()> {
        let interaction = self.owners.interaction.clone();
        let realm = self.script.borrow().Realm().clone();
        let mut script = self.script.borrow_mut();
        let invocation = script.RuntimeMut().WithHostRuntime(&realm, &mut |runtime| {
            interaction.WithScriptRuntime(runtime, |scoped| {
                if let Some(task) = task.borrow_mut().take() {
                    task();
                }
                interaction.CompleteFormSubmissions(scoped);
            });
        });
        drop(script);
        self.Checkpoint();
        invocation.map_err(|error| io::Error::other(error.message))
    }
    /// One root-frame engine turn inside this Window's invocation, followed
    /// by the task-end microtask checkpoint.
    fn AdvanceRootInteraction(
        &mut self,
        mutation: ::interaction::mutation::InteractionMutation<'_>,
        fragments: Option<interaction::mutation::InteractionFragmentSource<'_>>,
    ) -> io::Result<
        Result<::interaction::output::InteractionResult, interaction::output::InteractionError>,
    > {
        let interaction = self.owners.interaction.clone();
        let state = self.owners.state.clone();
        let root = state.local_frames.get().expect("Page LocalFrame domain").root;
        let document = self.owners.document.Handle();
        let realm = self.script.borrow().Realm().clone();
        let mut mutation = Some(mutation);
        let mut fragments = fragments;
        let mut result = None;
        let mut script = self.script.borrow_mut();
        let invocation = script.RuntimeMut().WithHostRuntime(&realm, &mut |runtime| {
            let mut host = RootScriptDispatchHost {
                interaction: &interaction,
                runtime,
            };
            result = Some(state.interaction_engine.Advance(
                &root,
                mutation.take().expect("one interaction turn"),
                ::interaction::mutation::TurnScope {
                    document: &document,
                    fragments: fragments.take(),
                },
                &mut host,
            ));
        });
        drop(script);
        self.Checkpoint();
        invocation.map_err(|error| io::Error::other(error.message))?;
        Ok(result.expect("interaction turn runs in its Window invocation"))
    }
    // cpp: browser/browser.cc:922-929
    pub(super) fn ApplyDOMMutation(
        &mut self,
        mutation: dom::dom_mutation::DOMMutation,
    ) -> io::Result<()> {
        {
            let mut script = self.script.borrow_mut();
            let (runtime, realm) = script.RuntimeAndRealm();
            let mut result = Ok(());
            runtime
                .WithHostRuntime(realm, &mut |runtime| {
                    result = (|| {
                        if !self
                            .owners
                            .interaction
                            .ApplyPopupMutation(&mutation, runtime)
                            .map_err(|error| io::Error::other(error.to_string()))?
                        {
                            // This invocation is the mutation's script turn:
                            // a removal's blur and focusout run in it.
                            let mut turn = crate::interaction_services::HostRuntimeFocusTurn {
                                interaction: &self.owners.interaction,
                                runtime: &mut *runtime,
                            };
                            self.owners
                                .state
                                .TryApplyDOMMutationInTurn(
                                    &mutation,
                                    &mut |id, loaded| {
                                        self.owners.state.QueueImageEvent(id, loaded);
                                    },
                                    Some(&mut turn),
                                )
                                .unwrap_or_else(|error| std::panic::panic_any(error));
                        }
                        self.owners
                            .interaction
                            .DrainPopupLifecycle(runtime)
                            .map_err(|error| io::Error::other(error.to_string()))
                    })();
                })
                .map_err(|error| io::Error::other(error.message))?;
            result?;
        }
        self.FinishInputTask();
        Ok(())
    }
    /// The end of a Page input task that ran outside a script turn:
    /// custom-element backup reactions, then the tasks the input queued.
    pub(super) fn FinishInputTask(&self) {
        self.ScheduleCustomElementBackupReactions();
        self.FlushTasks();
    }
    // cpp: browser/browser.cc:894-903
    pub(super) fn Dispatch(
        &mut self,
        input: &::interaction::input_events::InputEvent,
        fragments: PaintFragmentCursor<'_>,
        packet: Option<interaction::input_events::BorrowedInputPacket<'_>>,
    ) -> io::Result<::interaction::output::InteractionResult> {
        self.AdvanceRootInteraction(
            ::interaction::mutation::InteractionMutation::Input { input, packet },
            Some(interaction::mutation::InteractionFragmentSource::new(
                fragments,
                &paint_skia::path_hit_test::SkiaPathHitTestFactory,
            )),
        )?
        .map_err(|error| io::Error::other(format!("native input: {error:?}")))
    }

    pub(super) fn RecomputeMouseHoverState(
        &mut self,
        fragments: PaintFragmentCursor<'_>,
    ) -> io::Result<()> {
        self.AdvanceRootInteraction(
            ::interaction::mutation::InteractionMutation::RecomputeMouseHoverState,
            Some(interaction::mutation::InteractionFragmentSource::new(
                fragments,
                &paint_skia::path_hit_test::SkiaPathHitTestFactory,
            )),
        )?
        .map(|_| ())
        .map_err(|error| io::Error::other(format!("native synthetic hover: {error:?}")))
    }
}

/// `DispatchHost` for the root Window: the turn runs with this realm's DOM
/// listeners in scope, and the form submissions it prepared complete before
/// the invocation ends.
struct RootScriptDispatchHost<'a, 'r> {
    interaction: &'a crate::interaction_services::PageInteraction,
    runtime: &'a mut (dyn JavaScriptHostRuntime + 'r),
}

impl ::interaction::mutation::DispatchHost for RootScriptDispatchHost<'_, '_> {
    fn RunWithListeners(
        &mut self,
        _frame: &::interaction::Interaction<'static>,
        turn: &mut dyn FnMut(&::interaction::Interaction<'_>),
    ) {
        let interaction = self.interaction;
        interaction.WithScriptRuntime(self.runtime, |scoped| {
            turn(scoped);
            interaction.CompleteFormSubmissions(scoped);
        });
    }
}
