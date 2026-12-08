//! One Window's interaction services (Blink LocalDOMWindow's script-facing
//! side of core/input, core/editing and core/html/forms): the frame's
//! `Interaction` bound to its Window's DOM bindings, the listener routing
//! that runs each listener in its original Window's realm, and the binding
//! doors (focus, click, selection, close watchers, editing commands, form
//! validation and submission) the WebAPI area calls into. Moved from the
//! browser assembly (`interaction_services::PageInteraction`); the frame
//! registry it resolves other Documents' Windows through is the Agent's
//! `WindowAgent` (window_agent.cc), not the Page's frame tree.
#![allow(non_snake_case)]

use crate::window_agent::WindowAgent;
use dom::{InteractionStateMutation, UserInteractionState, DOM};
use interaction::{
    Interaction,
    events::{EventListenerInvocation, EventListenerResult},
    input_events::{FocusEvent, FocusEventType, InputEvent},
    output::InteractionOutput,
};
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptHostRuntime, JavaScriptRealm, JavaScriptRuntime,
    WeakJavaScriptRealm,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use webapi::dom_bindings::DOMJavaScriptBindings;

pub struct MonotonicEventClock;
impl interaction::events::EventClock for MonotonicEventClock {
    fn Now(&self) -> interaction::events::TimeTicks {
        static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let elapsed = ORIGIN.get_or_init(std::time::Instant::now).elapsed();
        interaction::events::TimeTicks::FromInternalValue(
            elapsed.as_micros().min((i64::MAX - 1) as u128) as i64 + 1,
        )
    }
}

/// Browser-owned interaction service on the parser's persistent DOM. Its
/// shared state is also the input to layout/measurement, and dirty flags are
/// available to a frame owner; this service does not own a cached frame.
/// Page-owned continuation entry, invoked by the binding before returning to
/// author script. It borrows this call's Interaction/listener scope only.
pub type FormSubmissionTransaction =
    Rc<dyn for<'scope> Fn(&Interaction<'scope>, &interaction::mutation::InteractionDocument)>;

pub type FormDataTransaction = Rc<
    dyn for<'scope> Fn(
        &Interaction<'scope>,
        &interaction::mutation::InteractionDocument,
        interaction::output::FormSubmissionToken,
    ) -> Result<
        Rc<interaction::fileapi::FormDataObject>,
        interaction::fileapi::FormDataConstructionError,
    >,
>;

pub struct WindowInteraction {
    form_data_transaction: Rc<RefCell<Option<FormDataTransaction>>>,
    form_controller: Rc<interaction::embedder::forms::PageFormController>,
    form_submission_transaction: Rc<RefCell<Option<FormSubmissionTransaction>>>,
    engine: Interaction<'static>,
    listeners: Rc<WindowListenerRouting>,
    document: Rc<RefCell<DOM>>,
    bindings: std::rc::Weak<RefCell<DOMJavaScriptBindings>>,
    state: Rc<RefCell<UserInteractionState>>,
    errors: Rc<RefCell<Vec<JavaScriptException>>>,
    error_reporter: Rc<RefCell<Option<Rc<dyn Fn(&JavaScriptException)>>>>,
    dirty: Rc<Cell<bool>>,
    styles_resolved: Rc<Cell<bool>>,
}

// The registry and realm identities are non-owning. Every listener invocation
// resolves its original Document afresh and lends the current host runtime;
// neither a callback nor an event path survives this dispatch scope.
struct WindowListenerRouting {
    document: std::rc::Weak<RefCell<DOM>>,
    bindings: std::rc::Weak<RefCell<DOMJavaScriptBindings>>,
    realm: RefCell<WeakJavaScriptRealm>,
    /// The Agent's Window registry (WindowAgent), through which a listener
    /// of another Document of this Agent resolves its own Window.
    agent: RefCell<std::rc::Weak<WindowAgent>>,
}
impl WindowListenerRouting {
    /// Borrow the invocation once for the complete synchronous dispatch,
    /// including default actions after author listeners have returned. The
    /// native invoker already selects each listener's original Window/realm.
    fn WithScriptRuntime<T>(
        &self,
        engine: &Interaction<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
        run: impl FnOnce(&Interaction<'_>) -> T,
    ) -> T {
        let Some(bindings) = self.bindings.upgrade() else {
            return run(engine);
        };
        let mut run = Some(run);
        let mut result = None;
        DOMJavaScriptBindings::RunNavigationInvocation(&bindings, runtime, &mut |script| {
            let listeners = Rc::new(
                |event: &EventListenerInvocation<'_>,
                 document: &interaction::mutation::InteractionDocument,
                 _: &interaction::output::InteractionDOMMutationEmitter| {
                    let Some(bindings) = self.Bindings(document) else {
                        return EventListenerResult::default();
                    };
                    DOMJavaScriptBindings::DispatchNavigationDOMListeners(&bindings, event, script)
                },
            );
            let scoped = engine.WithScopedListeners(listeners);
            let scoped = scoped.WithScriptInvocation(script);
            result = Some(run.take().expect("one native invocation scope")(&scoped));
        });
        result.expect("navigation invocation runs synchronously")
    }

    fn ForDocument(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<WindowInteraction>> {
        let agent = self.agent.borrow().upgrade()?;
        Some(agent.WindowForDocument(document)?.interaction.clone())
    }
    fn Owns(&self, document: &interaction::mutation::InteractionDocument) -> bool {
        self.document
            .upgrade()
            .is_some_and(|owner| Rc::ptr_eq(&owner, document))
    }
    fn Bindings(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<RefCell<DOMJavaScriptBindings>>> {
        if self.Owns(document) {
            self.bindings.upgrade()
        } else {
            self.ForDocument(document)?.listeners.bindings.upgrade()
        }
    }
    fn Dispatch(
        &self,
        document: &interaction::mutation::InteractionDocument,
        invocation: &EventListenerInvocation<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> EventListenerResult {
        if !self.Owns(document) {
            return self
                .ForDocument(document)
                .map_or_else(EventListenerResult::default, |owner| {
                    owner
                        .listeners
                        .Dispatch(document, invocation, runtime, report_error)
                });
        }
        let Some(bindings) = self.bindings.upgrade() else {
            return EventListenerResult::default();
        };
        let realm = self.realm.borrow().Upgrade();
        let Some(realm) = realm else {
            if self.agent.borrow().upgrade().is_some() {
                return EventListenerResult::default();
            }
            // Standalone parser services have no Frame/Window registry. Their
            // only Document already runs in this call's originating realm.
            return DOMJavaScriptBindings::DispatchEventListenersScoped(
                &bindings,
                invocation,
                runtime,
                report_error,
            );
        };
        let mut result = EventListenerResult::default();
        if let Err(error) = runtime.WithRealm(&realm, &mut |runtime| {
            result = DOMJavaScriptBindings::DispatchEventListenersScoped(
                &bindings,
                invocation,
                runtime,
                report_error,
            );
        }) {
            report_error(&error);
        }
        result
    }
}

impl WindowInteraction {
    pub fn WindowRealm(&self) -> Option<JavaScriptRealm> {
        self.listeners.realm.borrow().Upgrade()
    }
    pub fn WindowView(
        &self,
    ) -> Option<interaction::events::AbstractViewRef> {
        self.engine
            .Query()
            .ResolveDOMEventTarget(&self.document, 0)?
            .AsAbstractView()
    }
    pub fn SetFormStateTaskRunner(
        &self,
        runner: interaction::embedder::forms::FormStateTaskRunner,
    ) {
        self.form_controller.SetTaskRunner(runner);
    }
    /// The Document's FormController (form_controller.cc), for the frame's
    /// services it takes (the platform file reader of restored file
    /// inputs, FormController::RestoreControlStateFor).
    pub fn FormController(&self) -> &Rc<interaction::embedder::forms::PageFormController> {
        &self.form_controller
    }
    // cpp: browser/browser.cc:629-631,671-676,702-734
    pub fn Install(
        document: Rc<RefCell<DOM>>,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
        state: Rc<RefCell<UserInteractionState>>,
    ) -> Self {
        let services = Self::InstallWithEmitter(
            document.clone(),
            bindings,
            state,
            None,
            Rc::new(MonotonicEventClock),
        );
        // No InteractionEngine owns a standalone Interaction, so it binds
        // its Document itself; a Page frame's engine does this
        // (InteractionEngine::DidBindDocument).
        services.engine.BindDocumentInputLifecycle(&document);
        services
    }

    pub fn InstallWithEmitter(
        document: Rc<RefCell<DOM>>,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
        state: Rc<RefCell<UserInteractionState>>,
        emitter: Option<interaction::output::InteractionOutputEmitter>,
        clock: Rc<dyn interaction::events::EventClock>,
    ) -> Self {
        Self::InstallWithRetainedOwner(document, bindings, state, emitter, clock, None)
    }

    /// The Window's services over the frame's own Interaction and
    /// FormController (LocalFrame::DidAttachDocument created them before the
    /// Window; the frame's InteractionEngine owns the engine's emitter and
    /// its Document bind).
    pub fn InstallWithFrameOwner(
        document: Rc<RefCell<DOM>>,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
        state: Rc<RefCell<UserInteractionState>>,
        clock: Rc<dyn interaction::events::EventClock>,
        engine: Interaction<'static>,
        controller: Rc<interaction::embedder::forms::PageFormController>,
    ) -> Self {
        Self::InstallWithRetainedOwner(
            document,
            bindings,
            state,
            None,
            clock,
            Some((engine, controller)),
        )
    }

    fn InstallWithRetainedOwner(
        document: Rc<RefCell<DOM>>,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
        state: Rc<RefCell<UserInteractionState>>,
        emitter: Option<interaction::output::InteractionOutputEmitter>,
        clock: Rc<dyn interaction::events::EventClock>,
        retained: Option<(
            Interaction<'static>,
            Rc<interaction::embedder::forms::PageFormController>,
        )>,
    ) -> Self {
        let weak = Rc::downgrade(bindings);
        let listeners = Rc::new(WindowListenerRouting {
            document: Rc::downgrade(&document),
            bindings: weak.clone(),
            realm: Default::default(),
            agent: Default::default(),
        });
        let mutation_document = document.clone();
        let mutation_bindings = weak.clone();
        let mutation_state = state.clone();
        let dirty = Rc::new(Cell::new(true));
        let styles_resolved = Rc::new(Cell::new(false));
        let mutation_dirty = dirty.clone();
        let mutation_styles = styles_resolved.clone();
        let (retained_engine, retained_controller) = retained
            .map_or((None, None), |(engine, controller)| {
                (Some(engine), Some(controller))
            });
        // The Document bind is not done here: a Page frame's InteractionEngine
        // fans it out (InteractionEngine::DidBindDocument, from
        // InstallRootDocumentInteraction or InstallFrameInteraction), and the
        // standalone `Install` binds its own. Binding again here would treat
        // the same Document as a replacement and drop its focus services.
        let engine = retained_engine.unwrap_or_else(|| {
            Interaction::new(
                Rc::new(move |mutation| {
                    if let Some(emitter) = &emitter {
                        emitter(mutation);
                        mutation_styles.set(false);
                        mutation_dirty.set(true);
                        return;
                    }
                    match mutation {
                        InteractionOutput::DocumentMutation(mutation) => {
                            // cpp: browser/browser.cc:950-981
                            // Connected-subtree discovery stays with the resource scheduler.
                            let mut owner = mutation_document.borrow_mut();
                            crate::dom_mutation::ApplyDOMTreeMutation(&mut owner, &mutation);
                            mutation_styles.set(false);
                            mutation_dirty.set(true);
                        }
                        InteractionOutput::StateMutation(mutation) => {
                            ApplyInteractionStateMutation(
                                &mutation_document,
                                &mutation_bindings,
                                &mutation_state,
                                &mutation_dirty,
                                &mutation_styles,
                                mutation,
                            );
                        }
                        InteractionOutput::Effect(_) => {
                            // Standalone service users have no navigation host.
                            // A composed Page always supplies an output emitter.
                        }
                    }
                }),
                None,
                clock,
            )
        });
        engine
            .FormControlState()
            .SetValidationPatternEngine(webapi::form_validation::CreateValidationPatternEngine());
        bindings
            .borrow_mut()
            .BindFormValidationState(engine.FormControlState());
        // EventTarget listener interest is a retained read-only owner, separate
        // from the call-scoped JavaScript listener dispatcher. Boundary event
        // phases re-query it after synchronous listener mutation.
        engine.Bind(interaction::mutation::InteractionBinding::EventListenerInterest(Some(
            Rc::new(bindings.borrow().EventListenerInterest()),
        )));
        let selection_read_engine = engine.clone();
        let selection_read_document = document.clone();
        let selection_write_engine = engine.clone();
        let selection_text_engine = engine.clone();
        bindings
            .borrow_mut()
            .SetDOMSelectionHost(Some(webapi::dom_bindings::DOMSelectionHost {
                read: Rc::new(move || {
                    selection_read_engine.Query().DOMSelectionSnapshot(&selection_read_document)
                }),
                write: Rc::new(move |range| selection_write_engine.SetDOMSelectionFromRange(range)),
                text: Rc::new(move || selection_text_engine.Query().DOMSelectionText()),
            }));
        let text_selection_read_engine = engine.clone();
        let text_selection_read_document = document.clone();
        let text_selection_write_engine = engine.clone();
        let text_selection_write_document = document.clone();
        bindings.borrow_mut().SetTextControlSelectionHost(Some(
            webapi::dom_bindings::TextControlSelectionHost {
                read: Rc::new(move |id| {
                    text_selection_read_engine
                        .Query()
                        .TextControlSelectionSnapshot(&text_selection_read_document, id)
                }),
                write: Rc::new(move |id, start, end, backward| {
                    text_selection_write_engine.SetTextControlSelectionRange(
                        &text_selection_write_document,
                        id,
                        start,
                        end,
                        backward,
                    )
                }),
            },
        ));
        let target_engine = engine.clone();
        let target_document = document.clone();
        bindings
            .borrow_mut()
            .SetDOMEventTargetResolver(Rc::new(move |id| {
                target_engine.Query().ResolveDOMEventTarget(&target_document, id)
            }));
        let form_controller = retained_controller.unwrap_or_else(|| {
            interaction::embedder::forms::PageFormController::Install(
                document.clone(),
                engine.clone(),
            )
        });
        let capture_engine = engine.clone();
        let close_create_engine = engine.clone();
        let close_create_document = document.clone();
        let close_invoke_engine = engine.clone();
        let close_invoke_document = document.clone();
        let close_destroy_engine = engine.clone();
        let close_destroy_document = document.clone();
        let close_listeners = listeners.clone();
        let errors = Rc::new(RefCell::new(Vec::new()));
        let error_reporter: Rc<RefCell<Option<Rc<dyn Fn(&JavaScriptException)>>>> =
            Rc::new(RefCell::new(None));
        let close_errors = errors.clone();
        let close_reporter = error_reporter.clone();
        bindings.borrow().SetCloseWatcherHost(webapi::dom_bindings::CloseWatcherHost {
            create: Rc::new(move |host_id, target, aborted| {
                close_create_engine.CreateScriptCloseWatcher(&close_create_document, host_id, target, aborted).map_err(|error| error.to_string())
            }),
            invoke: Rc::new(move |watcher, request, runtime| {
                let runtime = RefCell::new(runtime);
                let shared_runtime = &runtime;
                let listeners = close_listeners.clone();
                let errors = close_errors.clone();
                let reporter = close_reporter.clone();
                let scoped_listeners = Rc::new(move |invocation: &EventListenerInvocation<'_>, source_document: &interaction::mutation::InteractionDocument, _: &interaction::output::InteractionDOMMutationEmitter| {
                    listeners.Dispatch(source_document, invocation, &mut **shared_runtime.borrow_mut(), &mut |error| {
                        if let Some(report) = reporter.borrow().clone() { report(error); }
                        else { errors.borrow_mut().push(error.clone()); }
                    })
                });
                let result = close_invoke_engine.WithScopedListeners(scoped_listeners).InvokeScriptCloseWatcher(&close_invoke_document, watcher, request).map_err(|error| error.to_string());
                result
            }),
            destroy: Rc::new(move |watcher| close_destroy_engine.DestroyScriptCloseWatcher(&close_destroy_document, watcher)),
        });
        let capture_document = document.clone();
        bindings.borrow_mut().SetPointerCaptureHandler(Some(Rc::new(
            move |operation, pointer_id, target| match operation {
                webapi::dom_bindings::PointerCaptureOperation::Set => {
                    capture_engine.SetPointerCapture(&capture_document, pointer_id, target)?;
                    Ok(false)
                }
                webapi::dom_bindings::PointerCaptureOperation::Release => {
                    capture_engine.ReleasePointerCapture(&capture_document, pointer_id, target)?;
                    Ok(false)
                }
                webapi::dom_bindings::PointerCaptureOperation::Has => {
                    Ok(capture_engine.Query().HasPointerCapture(&capture_document, pointer_id, target))
                }
            },
        )));
        let command_engine = engine.clone();
        let command_document = document.clone();
        let command_listeners = listeners.clone();
        let command_errors = errors.clone();
        let command_reporter = error_reporter.clone();
        bindings.borrow_mut().SetDocumentEditorCommandHandler(Some(Rc::new(move |operation, name, value, runtime| {
            let scoped_runtime = RefCell::new(runtime);
            let listeners = command_listeners.clone();
            let reporter = command_reporter.clone();
            let errors = command_errors.clone();
            let scoped_listeners = Rc::new(move |invocation: &EventListenerInvocation<'_>, source_document: &interaction::mutation::InteractionDocument, _: &interaction::output::InteractionDOMMutationEmitter| {
                listeners.Dispatch(source_document, invocation, &mut **scoped_runtime.borrow_mut(), &mut |error| {
                    if let Some(report) = reporter.borrow().clone() { report(error); }
                    else { errors.borrow_mut().push(error.clone()); }
                })
            });
            let result = command_engine.WithScopedListeners(scoped_listeners).DocumentEditorCommand(&command_document, operation, name, value);
            result
        })));
        let execute_engine = engine.clone();
        let execute_document = document.clone();
        let execute_listeners = listeners.clone();
        let execute_errors = errors.clone();
        let execute_reporter = error_reporter.clone();
        bindings
            .borrow_mut()
            .SetDocumentEditorCommandExecutor(Some(Rc::new(move |name, check_value, runtime| {
                use javascript::javascript_runtime::{
                    HostResult, HostValue, JavaScriptExceptionKind,
                };
                let scoped_runtime = RefCell::new(runtime);
                let shared_runtime = &scoped_runtime;
                let listeners = execute_listeners.clone();
                let errors = execute_errors.clone();
                let reporter = execute_reporter.clone();
                let scoped_listeners = Rc::new(
                    move |invocation: &EventListenerInvocation<'_>,
                          source_document: &interaction::mutation::InteractionDocument,
                          _: &interaction::output::InteractionDOMMutationEmitter| {
                        listeners.Dispatch(
                            source_document,
                            invocation,
                            &mut **shared_runtime.borrow_mut(),
                            &mut |error| {
                                if let Some(report) = reporter.borrow().clone() {
                                    report(error);
                                } else {
                                    errors.borrow_mut().push(error.clone());
                                }
                            },
                        )
                    },
                );
                let scoped = execute_engine.WithScopedListeners(scoped_listeners);
                let prepared = match scoped.PrepareDocumentEditorCommand(&execute_document, name) {
                    Ok(Some(prepared)) => prepared,
                    Ok(None) => {
                        return HostResult {
                            value: HostValue::Boolean(false),
                            ..Default::default()
                        };
                    }
                    Err(error) => {
                        return HostResult::Failure(
                            JavaScriptExceptionKind::kTypeError,
                            &format!("Editing command service required: {error:?}"),
                        );
                    }
                };
                let value = match check_value(
                    prepared.IsValueInterpretedAsHtml(),
                    &mut **scoped_runtime.borrow_mut(),
                ) {
                    Ok(value) => value,
                    Err(error) => return error,
                };
                match prepared.Execute(&value) {
                    Ok(value) => HostResult {
                        value: HostValue::Boolean(value),
                        ..Default::default()
                    },
                    Err(error) => HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        &format!("Editing command service required: {error:?}"),
                    ),
                }
            })));
        let focus_engine = engine.clone();
        let focus_document = document.clone();
        let focus_bindings = weak.clone();
        let focus_listeners = listeners.clone();
        let focus_errors = errors.clone();
        let focus_reporter = error_reporter.clone();
        bindings
            .borrow_mut()
            .SetFocusChangeHandler(Some(Rc::new(move |id, focus, runtime| {
                let Some(_bindings) = focus_bindings.upgrade() else {
                    return;
                };
                let scoped_runtime = RefCell::new(runtime);
                let listeners = Rc::new(|invocation: &EventListenerInvocation<'_>,
                source_document: &interaction::mutation::InteractionDocument,
                _: &interaction::output::InteractionDOMMutationEmitter| {
                focus_listeners.Dispatch(source_document, invocation,
                    &mut **scoped_runtime.borrow_mut(), &mut |error| {
                        let reporter = focus_reporter.borrow().clone();
                        if let Some(reporter) = reporter { reporter(error); }
                        else { focus_errors.borrow_mut().push(error.clone()); }
                    })
            });
                let scoped = focus_engine.WithScopedListeners(listeners);
                scoped.DispatchTargeted(
                    &InputEvent::Focus(FocusEvent {
                        r#type: if focus {
                            FocusEventType::kFocus
                        } else {
                            FocusEventType::kBlur
                        },
                        target_node_id: id,
                        related_target_node_id: None,
                    }),
                    &focus_document,
                );
            })));
        // HTMLElement::click (html_element.cc:3689-3695): the frame's
        // simulated click from script, its listeners run in this runtime.
        let click_engine = engine.clone();
        let click_document = document.clone();
        let click_bindings = weak.clone();
        let click_listeners = listeners.clone();
        let click_errors = errors.clone();
        let click_reporter = error_reporter.clone();
        bindings
            .borrow_mut()
            .SetSimulatedClickHandler(Some(Rc::new(move |id, runtime| {
                let Some(_bindings) = click_bindings.upgrade() else {
                    return;
                };
                let scoped_runtime = RefCell::new(runtime);
                let listeners = Rc::new(|invocation: &EventListenerInvocation<'_>,
                source_document: &interaction::mutation::InteractionDocument,
                _: &interaction::output::InteractionDOMMutationEmitter| {
                click_listeners.Dispatch(source_document, invocation,
                    &mut **scoped_runtime.borrow_mut(), &mut |error| {
                        let reporter = click_reporter.borrow().clone();
                        if let Some(reporter) = reporter { reporter(error); }
                        else { click_errors.borrow_mut().push(error.clone()); }
                    })
            });
                let scoped = click_engine.WithScopedListeners(listeners);
                scoped.DispatchSimulatedClickFromScript(id, &click_document);
            })));
        // cpp: browser/browser.cc:668-670
        let form_data_transaction: Rc<RefCell<Option<FormDataTransaction>>> = Default::default();
        let form_submission_transaction: Rc<RefCell<Option<FormSubmissionTransaction>>> =
            Default::default();
        let synthetic_transaction = form_submission_transaction.clone();
        let synthetic_engine = engine.clone();
        let synthetic_document = document.clone();
        let synthetic_bindings = weak.clone();
        let synthetic_listeners = listeners.clone();
        bindings
            .borrow_mut()
            .SetSyntheticEventHandler(Some(Rc::new(move |event, id, runtime| {
                let Some(_bindings) = synthetic_bindings.upgrade() else {
                    return;
                };
                synthetic_listeners.WithScriptRuntime(&synthetic_engine, runtime, |scoped| {
                    scoped.DispatchEventForBindings(event, id, &synthetic_document);
                    let transaction = synthetic_transaction.borrow().clone();
                    if let Some(transaction) = transaction {
                        transaction(scoped, &synthetic_document);
                    }
                });
            })));
        let validation_engine = engine.clone();
        let validation_document = document.clone();
        let validation_bindings = weak.clone();
        let validation_listeners = listeners.clone();
        let validation_errors = errors.clone();
        let validation_reporter = error_reporter.clone();
        bindings.borrow_mut().SetFormValidationHandler(Some(Rc::new(move |id, report, runtime| {
            let Some(_bindings) = validation_bindings.upgrade() else {return Err(interaction::forms::ValidationRequired::PatternEngine);};
            let scoped_runtime = RefCell::new(runtime);
            let scoped_listeners = validation_listeners.clone();
            let scoped_reporter = validation_reporter.clone();
            let scoped_errors = validation_errors.clone();
            let listeners = Rc::new(move |invocation: &EventListenerInvocation<'_>, source_document: &interaction::mutation::InteractionDocument, _: &interaction::output::InteractionDOMMutationEmitter| {
                scoped_listeners.Dispatch(source_document, invocation, &mut **scoped_runtime.borrow_mut(), &mut |error| {
                    if let Some(reporter) = scoped_reporter.borrow().clone() {reporter(error);} else {scoped_errors.borrow_mut().push(error.clone());}
                })
            });
            let result = validation_engine
                .WithScopedListeners(listeners)
                .CheckValidity(&validation_document, id, report);
            result
        })));
        let submit_transaction = form_submission_transaction.clone();
        let submit_engine = engine.clone();
        let submit_document = document.clone();
        let submit_bindings = weak.clone();
        let submit_listeners = listeners.clone();
        let submit_errors = errors.clone();
        let submit_reporter = error_reporter.clone();
        bindings.borrow_mut().SetFormSubmissionHandler(Some(Rc::new(move |id, submitter, dispatch_event, runtime| {
            let Some(_bindings) = submit_bindings.upgrade() else { return; };
            let scoped_runtime = RefCell::new(runtime);
            let listeners = Rc::new(|invocation: &EventListenerInvocation<'_>, source_document: &interaction::mutation::InteractionDocument, _: &interaction::output::InteractionDOMMutationEmitter| {
                submit_listeners.Dispatch(source_document, invocation, &mut **scoped_runtime.borrow_mut(), &mut |error| {
                    if let Some(reporter) = submit_reporter.borrow().clone() { reporter(error); }
                    else { submit_errors.borrow_mut().push(error.clone()); }
                })
            });
            let scoped = submit_engine.WithScopedListeners(listeners);
            let _ = scoped.SubmitForm(&submit_document, id, submitter, dispatch_event);
            let transaction = submit_transaction.borrow().clone();
            if let Some(transaction) = transaction { transaction(&scoped, &submit_document); }
        })));
        let construct_transaction = form_data_transaction.clone();
        let construct_engine = engine.clone();
        let construct_document = document.clone();
        let construct_listeners = listeners.clone();
        let construct_errors = errors.clone();
        let construct_reporter = error_reporter.clone();
        bindings.borrow_mut().SetFormDataConstructor(Some(Rc::new(move |form, submitter, runtime| {
            let scoped_runtime = RefCell::new(runtime);
            let listeners = Rc::new(|invocation: &EventListenerInvocation<'_>, source_document: &interaction::mutation::InteractionDocument, _: &interaction::output::InteractionDOMMutationEmitter| {
                construct_listeners.Dispatch(source_document, invocation, &mut **scoped_runtime.borrow_mut(), &mut |error| {
                    if let Some(reporter) = construct_reporter.borrow().clone() { reporter(error); }
                    else { construct_errors.borrow_mut().push(error.clone()); }
                })
            });
            let scoped = construct_engine.WithScopedListeners(listeners);
            match scoped.CreateFormData(&construct_document, form, submitter)? {
                interaction::output::FormDataCreation::Ready(data) => Ok(data),
                interaction::output::FormDataCreation::NeedsLifecycle(token) => {
                    let transaction = construct_transaction.borrow().clone().ok_or(
                        interaction::fileapi::FormDataConstructionError::InvalidState("FormData lifecycle service is unavailable."),
                    )?;
                    transaction(&scoped, &construct_document, token)
                }
            }
        })));
        Self {
            form_controller,
            form_data_transaction,
            form_submission_transaction,
            engine,
            listeners,
            document,
            bindings: weak,
            state,
            errors,
            error_reporter,
            dirty,
            styles_resolved,
        }
    }

    /// Bind the Agent whose Window registry resolves the other Documents'
    /// Windows (WindowAgent, window_agent.cc).
    pub fn BindAgent(&self, agent: std::rc::Weak<WindowAgent>) {
        *self.listeners.agent.borrow_mut() = agent;
    }
    pub fn BindRealm(&self, realm: &JavaScriptRealm) {
        *self.listeners.realm.borrow_mut() = realm.Downgrade();
    }
    pub fn OwnsDocument(&self, document: &interaction::mutation::InteractionDocument) -> bool {
        self.listeners.Owns(document)
    }
    pub fn BindingsForDocument(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<RefCell<DOMJavaScriptBindings>>> {
        self.listeners.Bindings(document)
    }
    pub fn DispatchListeners(
        &self,
        document: &interaction::mutation::InteractionDocument,
        invocation: &EventListenerInvocation<'_>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> EventListenerResult {
        let mut result = EventListenerResult::default();
        if let Err(error) = runtime.WithHostRuntime(realm, &mut |runtime| {
            result = self
                .listeners
                .Dispatch(document, invocation, runtime, report_error);
        }) {
            report_error(&error);
        }
        result
    }

    pub fn SetFormDataTransaction(&self, transaction: FormDataTransaction) {
        *self.form_data_transaction.borrow_mut() = Some(transaction);
    }
    pub fn SetFormSubmissionTransaction(&self, transaction: FormSubmissionTransaction) {
        *self.form_submission_transaction.borrow_mut() = Some(transaction);
    }
    pub fn CompleteFormSubmissions(&self, engine: &Interaction<'_>) {
        let transaction = self.form_submission_transaction.borrow().clone();
        if let Some(transaction) = transaction {
            transaction(engine, &self.document);
        }
    }

    pub fn State(&self) -> Rc<RefCell<UserInteractionState>> {
        self.state.clone()
    }
    // cpp: browser/browser.cc:702-734
    // Actual Page reports callback errors at the source callback boundary;
    // standalone service users may still consume the retained error queue.
    pub fn SetScriptErrorReporter(&self, reporter: Rc<dyn Fn(&JavaScriptException)>) {
        *self.error_reporter.borrow_mut() = Some(reporter);
    }
    pub fn TakePendingExceptions(&self) -> Vec<JavaScriptException> {
        std::mem::take(&mut *self.errors.borrow_mut())
    }
    pub fn ExceptionSource(&self) -> Rc<dyn Fn() -> Vec<JavaScriptException>> {
        let errors = self.errors.clone();
        Rc::new(move || std::mem::take(&mut *errors.borrow_mut()))
    }
    pub fn IsDirty(&self) -> bool {
        self.dirty.get()
    }
    pub fn StylesResolved(&self) -> bool {
        self.styles_resolved.get()
    }
    // The frame owner acknowledges work only after actual style/layout/paint.
    pub fn DidResolveStyles(&self) {
        self.styles_resolved.set(true);
    }
    pub fn DidPaint(&self) {
        self.dirty.set(false);
    }
    pub fn ApplyStateMutation(&self, mutation: InteractionStateMutation) {
        ApplyInteractionStateMutation(
            &self.document,
            &self.bindings,
            &self.state,
            &self.dirty,
            &self.styles_resolved,
            mutation,
        );
    }
    pub fn Engine(&self) -> &Interaction<'static> {
        &self.engine
    }
    /// The engine's input door over this owner's Document, outside any
    /// script turn.
    pub fn Apply(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError> {
        self.engine
            .Apply(mutation, interaction::mutation::TurnScope::Document(&self.document))
    }

    /// Lend the current host invocation to popup lifecycle dispatch. This
    /// scope can synchronously reenter DOM bindings and never retains runtime.
    pub fn WithScriptRuntime<T>(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        run: impl FnOnce(&Interaction<'_>) -> T,
    ) -> T {
        self.listeners.WithScriptRuntime(&self.engine, runtime, run)
    }

    /// Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822) for a
    /// removal applied from this Document's script turn: ContainerNode::
    /// RemoveChild runs it in the caller's script context, so the frame's
    /// FocusUnit clears focus with this realm's listeners in scope and blur,
    /// focusout and DOMFocusOut listeners run nested in the removal.
    pub fn RemoveFocusedElementOfSubtree(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        node_id: u64,
        among_children_only: bool,
    ) {
        self.WithScriptRuntime(runtime, |scoped| {
            scoped
                .Apply(
                    interaction::mutation::InteractionMutation::RemoveFocusedElementOfSubtree {
                        node: node_id,
                        among_children_only,
                    },
                    interaction::mutation::TurnScope::Document(&self.document),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        });
    }
}

/// A host invocation lent to one DOM mutation as its script turn
/// (`dom::node_removal_observer::MutationFocusTurn`).
pub struct HostRuntimeFocusTurn<'a, 'r> {
    pub interaction: &'a WindowInteraction,
    pub runtime: &'a mut (dyn JavaScriptHostRuntime + 'r),
}
impl dom::node_removal_observer::MutationFocusTurn for HostRuntimeFocusTurn<'_, '_> {
    fn RemoveFocusedElementOfSubtree(&mut self, node_id: u64, among_children_only: bool) {
        self.interaction
            .RemoveFocusedElementOfSubtree(&mut *self.runtime, node_id, among_children_only);
    }
}

/// `DispatchHost` for one Window's interaction turn: the turn runs with this
/// realm's DOM listeners in scope, and the form submissions it prepared
/// complete before the invocation ends.
pub struct WindowDispatchHost<'a, 'r> {
    pub interaction: &'a WindowInteraction,
    pub runtime: &'a mut (dyn JavaScriptHostRuntime + 'r),
}

impl interaction::mutation::DispatchHost for WindowDispatchHost<'_, '_> {
    fn RunWithListeners(
        &mut self,
        _frame: &Interaction<'static>,
        turn: &mut dyn FnMut(&Interaction<'_>),
    ) {
        let interaction = self.interaction;
        interaction.WithScriptRuntime(&mut *self.runtime, |scoped| {
            turn(scoped);
            interaction.CompleteFormSubmissions(scoped);
        });
    }
}

impl crate::navigation_window::NavigationInteraction for WindowInteraction {
    fn Engine(&self) -> &Interaction<'static> {
        WindowInteraction::Engine(self)
    }
    fn Apply(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError> {
        WindowInteraction::Apply(self, mutation)
    }
    fn BindingsForDocument(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<RefCell<DOMJavaScriptBindings>>> {
        WindowInteraction::BindingsForDocument(self, document)
    }
    fn SetFormStateTaskRunner(&self, runner: interaction::embedder::forms::FormStateTaskRunner) {
        WindowInteraction::SetFormStateTaskRunner(self, runner)
    }
    fn State(&self) -> Rc<RefCell<UserInteractionState>> {
        WindowInteraction::State(self)
    }
}

impl WindowInteraction {

    pub fn ApplyPopupMutation(
        &self,
        mutation: &dom::dom_mutation::DOMMutation,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<
        bool,
        interaction::embedder::popup::PointerDomError,
    > {
        // PopupLifecycle::ApplyPopupMutation owns only the popover and
        // dialog method mutations (HTMLElement::ShowPopoverInternal,
        // HTMLDialogElement::showModal/close); every other DOM mutation is not
        // a popup operation and needs no script invocation scope.
        if !matches!(
            mutation.mutation_type,
            dom::dom_mutation::DOMMutationType::kSetPopoverOpen
                | dom::dom_mutation::DOMMutationType::kSetDialogModal
        ) {
            return Ok(false);
        }
        self.WithScriptRuntime(runtime, |engine| {
            engine.ApplyPopupMutation(&self.document, mutation)
        })
    }

    pub fn DrainPopupLifecycle(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<(), interaction::embedder::popup::PointerDomError>
    {
        // Popover/dialog attribute hooks run only for a recorded lifecycle
        // fact (HTMLElement::AttributeChanged popover branch,
        // HTMLDialogElement::ParseAttribute); with none queued there is no
        // work and no reason to open a script invocation scope.
        let idle = self.document.try_borrow().is_ok_and(|document| {
            !document
                .GetDocument()
                .AttributeLifecycle()
                .HasPopupLifecycleChanges()
        });
        if idle {
            return Ok(());
        }
        self.WithScriptRuntime(runtime, |engine| engine.DrainPopupLifecycle(&self.document))
    }
}

// cpp: browser/browser.cc:985-1001
// The standalone frame owner has no resident LayoutObject, so no element has
// a native appearance to repaint (Node::InvalidateIfHasEffectiveAppearance).
fn ApplyInteractionStateMutation(
    document: &Rc<RefCell<DOM>>,
    bindings: &std::rc::Weak<RefCell<DOMJavaScriptBindings>>,
    state: &Rc<RefCell<UserInteractionState>>,
    dirty: &Cell<bool>,
    styles_resolved: &Cell<bool>,
    mutation: InteractionStateMutation,
) {
    let invalidation = document.borrow_mut().SetUserInteractionState(
        &mut state.borrow_mut(),
        mutation.state,
        &|_| false,
    );
    if invalidation.is_empty() {
        return;
    }
    if let Some(bindings) = bindings.upgrade() {
        bindings
            .borrow_mut()
            .SetFocusedNode(mutation.state.focused_element.map(dom::Element::Id));
    }
    if invalidation.style {
        styles_resolved.set(false);
    }
    dirty.set(dirty.get() || invalidation.needs_lifecycle());
}

#[cfg(test)]
mod tests {
    use super::*;
    use javascript::{
        javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
    };

    #[test]
    fn parser_reports_focus_listener_error_before_enclosing_script_error() {
        struct Offline;
        impl loader::network::URLLoader for Offline {
            fn Load(
                &mut self,
                _: &loader::network::URLRequest,
            ) -> std::io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Err(std::io::Error::other("unexpected external resource"))
            }
        }
        #[derive(Default)]
        struct Client(Vec<String>);
        impl crate::script_scheduler::ScriptLoadClient for Client {
            fn DidReportScriptError(&mut self, e: &JavaScriptException) {
                self.0.push(e.message.clone());
            }
        }
        let document = Rc::new(RefCell::new(DOM::new()));
        let mutated = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |m| {
                crate::dom_mutation::ApplyDOMTreeMutation(&mut mutated.borrow_mut(), m)
            }),
        )));
        let mut scheduler = crate::script_scheduler::ScriptScheduler::new(
            document,
            bindings.clone(),
            Rc::new(RefCell::new(Offline)),
            "https://test.test/".into(),
        );
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let mut client = Client::default();
        scheduler.ParseDocument("<input id=a><input id=b><script>var a=document.getElementById('a');a.focus();a.addEventListener('blur',()=>{throw Error('listener-first')});document.getElementById('b').focus();throw Error('script-second')</script>",256,64,&mut runtime,&realm,&mut client).unwrap();
        assert_eq!(client.0.len(), 2, "{:?}", client.0);
        assert!(client.0[0].contains("listener-first"));
        assert!(client.0[1].contains("script-second"));
    }

    #[test]
    fn source_state_consumer_validates_all_ids_and_invalidates_only_on_change() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML("<input id=a>")));
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(|_| {}),
        )));
        let state = Rc::new(RefCell::new(UserInteractionState::default()));
        let service = WindowInteraction::Install(document.clone(), &bindings, state.clone());
        service.DidResolveStyles();
        service.DidPaint();
        service.ApplyStateMutation(InteractionStateMutation::default());
        assert!(service.StylesResolved());
        assert!(!service.IsDirty());
        let node = {
            let owner = document.borrow();
            (0..owner.GetDocument().NodeCount())
                .find_map(|i| {
                    let n = owner.GetDocument().Node(i);
                    (n.FindAttribute("id").is_some_and(|a| a.value == "a"))
                        .then(|| owner.GetDocument().ElementHandle(i))
                        .flatten()
                })
                .unwrap()
        };
        service.ApplyStateMutation(InteractionStateMutation {
            state: UserInteractionState {
                focused_element: Some(node),
                ..Default::default()
            },
        });
        assert!(!service.StylesResolved());
        assert!(service.IsDirty());
        assert_eq!(state.borrow().focused_element, Some(node));
        service.DidResolveStyles();
        service.DidPaint();
        // An element of another Document is missing from this one.
        let foreign = {
            let mut other = dom::DOM::new();
            let document = other.GetDocumentMut();
            let element = document.CreateElementDefault(
                dom::persistent_document::DOMNamespace::kHTML,
                "div".into(),
            );
            document.ElementHandle(element).unwrap()
        };
        for field in 0..5 {
            let mut invalid = *state.borrow();
            match field {
                0 => invalid.focused_element = Some(foreign),
                1 => invalid.focus_visible_element = Some(foreign),
                2 => invalid.hover_element = Some(foreign),
                3 => invalid.active_element = Some(foreign),
                _ => invalid.multi_select_focused_option = Some(foreign),
            }
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || service.ApplyStateMutation(InteractionStateMutation { state: invalid })
            ))
            .is_err());
            assert_eq!(state.borrow().focused_element, Some(node));
            assert!(service.StylesResolved());
            assert!(!service.IsDirty());
        }
    }

    #[test]
    fn source_window_document_order_and_listener_exception_reporting_survive_reentry() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<input id=a><input id=b>",
        )));
        let mutated = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |m| {
                crate::dom_mutation::ApplyDOMTreeMutation(&mut mutated.borrow_mut(), m)
            }),
        )));
        let service = WindowInteraction::Install(
            document,
            &bindings,
            Rc::new(RefCell::new(UserInteractionState::default())),
        );
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
            var log=[],a=document.getElementById('a'),b=document.getElementById('b');
            window.addEventListener('focusin',()=>log.push('wc'),true);
            document.addEventListener('focusin',()=>log.push('dc'),true);
            a.addEventListener('focusin',()=>log.push('a'));
            document.addEventListener('focusin',()=>log.push('db'));
            window.addEventListener('focusin',()=>log.push('wb'));
            a.focus();
            if(log.join(',')!=='wc,dc,a,db,wb')throw Error('window/document focus order '+log);
            a.addEventListener('blur',()=>{b.setAttribute('data-blur','yes');throw Error('reported listener')});
            b.focus();
            if(document.activeElement!==b||b.getAttribute('data-blur')!=='yes')throw Error('focus failed after listener exception');
        "#,"focus-events");
        assert!(result.Succeeded(), "{:?}", result.exception);
        let errors = service.TakePendingExceptions();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("reported listener"));
        assert!(service.TakePendingExceptions().is_empty());
    }
}
