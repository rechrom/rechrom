//! One Window's interaction services (Blink LocalDOMWindow's script-facing
//! side of core/input, core/editing and core/html/forms): the frame's
//! `Interaction` bound to its Window's DOM bindings, and the Window's
//! JS-based listeners (`interaction::mutation::WindowEventListeners`, Blink
//! JSBasedEventListener::Invoke), through which every turn lending a script
//! runtime runs the listeners of this Window's Document and, through the
//! Agent's Window registry (`WindowAgent`, window_agent.cc), of any other
//! Document of the Agent. The WebAPI areas call the frame's Interaction
//! directly (`DOMJavaScriptBindings::BindInteraction`).
#![allow(non_snake_case)]

use crate::window_agent::WindowAgent;
use dom::{InteractionStateMutation, UserInteractionState, DOM};
use interaction::{
    Interaction,
    events::{EventListenerInvocation, EventListenerResult},
    output::InteractionOutput,
};
use javascript::javascript_runtime::JavaScriptHostRuntime;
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

/// The frame's Interaction as one Window binds it: its Document, DOM
/// bindings, interaction state and FormController, and the dirty flags a
/// standalone owner reads.
pub struct WindowInteraction {
    form_controller: Rc<interaction::embedder::forms::PageFormController>,
    engine: Interaction<'static>,
    listeners: Rc<WindowListenerRouting>,
    document: Rc<RefCell<DOM>>,
    bindings: std::rc::Weak<RefCell<DOMJavaScriptBindings>>,
    state: Rc<RefCell<UserInteractionState>>,
    dirty: Rc<Cell<bool>>,
    styles_resolved: Rc<Cell<bool>>,
}

// The registry identities are non-owning. Every listener selection resolves
// its original Document's bindings afresh and runs in the turn's lent
// ScriptState; each listener enters its own realm (the events area's
// JSBasedEventListener::Invoke). Neither a callback nor an event path
// survives the dispatch.
struct WindowListenerRouting {
    document: std::rc::Weak<RefCell<DOM>>,
    bindings: std::rc::Weak<RefCell<DOMJavaScriptBindings>>,
    /// The Agent's Window registry (WindowAgent), through which a listener
    /// of another Document of this Agent resolves its own Window.
    agent: RefCell<std::rc::Weak<WindowAgent>>,
}
impl WindowListenerRouting {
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
            return self.bindings.upgrade();
        }
        let agent = self.agent.borrow().upgrade()?;
        agent
            .WindowForDocument(document)?
            .interaction
            .listeners
            .bindings
            .upgrade()
    }
}

impl interaction::mutation::WindowEventListeners for WindowListenerRouting {
    fn Invoke(
        &self,
        script: &dyn interaction::script::ScriptInvocation,
        document: &interaction::mutation::InteractionDocument,
        invocation: &EventListenerInvocation<'_>,
    ) -> EventListenerResult {
        let Some(bindings) = self.Bindings(document) else {
            return EventListenerResult::default();
        };
        DOMJavaScriptBindings::DispatchNavigationDOMListeners(&bindings, invocation, script)
    }
}

impl WindowInteraction {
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
    /// Window; the Page's InteractionEngine owns the engine's emitter and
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
        // fans it out (InteractionEngine::Attach → DidBindDocument), and the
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
        // The WebAPI areas call the frame's Interaction directly
        // (focus, click, validation, submission, FormData, selection,
        // execCommand, pointer capture, the CloseWatcher stack).
        bindings.borrow_mut().BindInteraction(engine.clone());
        // EventTarget listener interest is a retained read-only owner, separate
        // from the turn's listener invocation. Boundary event phases re-query
        // it after synchronous listener mutation.
        engine.Bind(interaction::mutation::InteractionBinding::EventListenerInterest(Some(
            Rc::new(bindings.borrow().EventListenerInterest()),
        )));
        // The Window's JS-based listeners, bound once per Window.
        let window_listeners: Rc<dyn interaction::mutation::WindowEventListeners> =
            listeners.clone();
        engine.Bind(interaction::mutation::InteractionBinding::WindowListeners(Some(
            window_listeners,
        )));
        let form_controller = retained_controller.unwrap_or_else(|| {
            interaction::embedder::forms::PageFormController::Install(
                document.clone(),
                engine.clone(),
            )
        });
        Self {
            form_controller,
            engine,
            listeners,
            document,
            bindings: weak,
            state,
            dirty,
            styles_resolved,
        }
    }

    /// Bind the Agent whose Window registry resolves the other Documents'
    /// Windows (WindowAgent, window_agent.cc).
    pub fn BindAgent(&self, agent: std::rc::Weak<WindowAgent>) {
        *self.listeners.agent.borrow_mut() = agent;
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

    pub fn State(&self) -> Rc<RefCell<UserInteractionState>> {
        self.state.clone()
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
    /// The Window's Document (the frame's Interaction's Document).
    pub fn Document(&self) -> &Rc<RefCell<DOM>> {
        &self.document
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

    /// One turn of the frame's Interaction inside the host runtime the
    /// caller already holds: this Window's ScriptState is lent as the turn's
    /// script, so every listener runs in it (each entering its own realm),
    /// and the form submissions the turn prepared complete before it ends.
    pub fn WithScriptRuntime<T>(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        run: impl FnOnce(&Interaction<'_>) -> T,
    ) -> T {
        let Some(bindings) = self.bindings.upgrade() else {
            return run(&self.engine);
        };
        let mut run = Some(run);
        let mut result = None;
        DOMJavaScriptBindings::RunNavigationInvocation(&bindings, runtime, &mut |script| {
            let scoped = self.engine.WithScriptInvocation(script);
            let run = run.take().expect("one native invocation scope");
            result = Some(run(&scoped));
            scoped.CompleteFormSubmissions(&self.document);
        });
        result.expect("navigation invocation runs synchronously")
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
    use javascript::javascript_runtime::JavaScriptException;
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
        // The listener exception is reported through the runtime at the
        // listener boundary (JSBasedEventListener::Invoke).
        drop(service);
        let errors = runtime.TakePendingExceptions(&realm);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("reported listener"));
        assert!(runtime.TakePendingExceptions(&realm).is_empty());
    }
}
