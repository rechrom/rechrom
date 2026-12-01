#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationEmitter, DOMMutationType};
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::DOM;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostFunctionBinding, HostMethodRef, HostObjectId, HostObjectRef,
    HostOperation, HostResult, HostSymbol, HostValue, JavaScriptExceptionKind, JavaScriptFunction,
    JavaScriptHostBindings, JavaScriptHostObjectNamespace, JavaScriptHostRuntime, JavaScriptNull,
    JavaScriptRealm, JavaScriptValue, WeakJavaScriptHostObjectNamespace, WeakJavaScriptRealm,
};
use webapi_bindings::idl::{IDLInterfaceEntry, IDLOperation, IDLRegistry};
use webapi_bindings::idl_conversion::dom_string_argument;

mod attributes;
mod css_wrappers;
mod custom_elements;
use css_wrappers::{CSSWrapperKey, CSSWrapperTable};
mod editor_commands;
mod fetch_bindings;
mod geometry_wrappers;
mod token_lists;
mod dom_objects;
mod element_internals;
mod host_graph;
mod input_event;
mod script_event;
mod range_selection;
mod doors;
mod validity_states;
mod dataset;
mod fullscreen;
use host_graph::{DOMHostGraph, LiveCollectionIds};
mod window_store;
use window_store::{WindowDataTransfer, WindowFetch, WindowGPU, WindowMembers};
use webapi_window::window_members;
mod event_listeners;
use event_listeners::{Listener, ListenerCallback, ListenerTargets};
use interaction::core::frame::event_handler_registry::EventHandlerRegistryTargets;
/// JSBasedEventListener invocation (crate `webapi_events`).
use webapi_events::event_listener_invocation;
/// Read-only access to the original Document's live listener registrations
/// (crate `webapi_events`).
pub use webapi_events::event_listeners::DOMEventListenerInterest;
/// The listener-invocation vocabulary `DOMJavaScriptBindings::DispatchEventListeners`
/// takes. Script loading runs a document lifecycle step's listeners through
/// these bindings (Blink: ScriptLoader::DispatchLoadEvent,
/// Document::FinishedParsing and Document::SetReadyState call
/// `DispatchEvent(*Event::Create(...))`, core/script/script_loader.cc,
/// core/dom/document.cc) and names it here, not through the Interaction facade.
pub use interaction::event::{EventListenerInvocation, EventListenerResult, EventPhase};
pub use doors::{
    CloseWatcherHost, DOMBindingsHost, DOMSelectionHost, DOMWindowViewConverter,
    DOMWindowViewProjector, DocumentFocusState, FrameProperty, FramePropertyGetter,
    TextControlSelectionHost,
};
mod viewport_scroll;
pub use viewport_scroll::{ViewportScrollBehavior, ViewportScrollState};
// The Page's observer targets door and the ResizeObserver step result
// (`webapi_dom::observers`).
pub use webapi_dom::doors::ObserverTargets;
pub use webapi_dom::observers::ResizeObserverSteps;
// MutationObserverAgentData lives in the DOM area (Blink core/dom).
pub use webapi_dom::mutation_observers::DOMNativeMutationObservers;
// Native DOM interface implementations (Blink core/dom) live in the
// `webapi_dom` area package; the free-function names stay for the dispatch
// below and its submodules.
use webapi_dom::collections::{
    CollectionIterator, CollectionNodes, NodeCollection,
};
use webapi_dom::node::IsCharacterData as is_character_data;
// Native HTML interface implementations (Blink core/html) live in the
// `webapi_html` area package.
use webapi_html::forms::IsFormControl as is_control;
// CSSStyleDeclaration's inline-style property vocabulary (Blink core/css)
// lives in the `webapi_css` area package.
use webapi_css::css_style_declaration::InlineStyleProperty;

const GLOBAL_NAMES: &[&str] = &[
    "document",
    "__domInvoke",
    "__domInstall",
    "__domWrap",
    "window",
    "event",
    "self",
    "parent",
    "top",
    "addEventListener",
    "removeEventListener",
    "dispatchEvent",
    "onload",
    "onerror",
    "onclick",
    "oninput",
    "onchange",
    "onkeydown",
    "onkeyup",
];

// HTMLElement::focus / blur door (`webapi_html::doors`).
pub use webapi_html::doors::FocusChangeHandler;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCaptureOperation {
    Set,
    Release,
    Has,
}
pub type PointerCaptureHandler = Rc<
    dyn Fn(
        PointerCaptureOperation,
        interaction::input::public::common::input::pointer_id::PointerId,
        HostObjectId,
    ) -> Result<bool, interaction::PointerCaptureError>,
>;
/// Canvas draw commands request a rendering opportunity without fabricating a
/// DOM attribute/text mutation. Page supplies the scheduler-facing callback.
pub type CanvasDirtyHandler = Rc<dyn Fn(HostObjectId)>;
// A source Emit can synchronously reenter JavaScript (image events and
// mutation notifications). Execute it after releasing the host borrow.
pub type ScopedDOMMutationEmitter = Rc<
    dyn Fn(&DOMMutation, &mut dyn JavaScriptHostRuntime) -> Result<(), dom::error::DOMException>,
>;
/// Lifetime-only binding to the original Document's native execution owners.
/// Implementations must not retain this binding, Window, realm or executor.
/// The old Window host retains this lease when a new Window is installed.
pub trait NativeDOMDocumentOwner {
    fn DocumentIdentity(&self) -> dom::persistent_document::DOMOwnerHandle;
}
pub struct DOMJavaScriptBindings {
    document: Rc<RefCell<DOM>>,
    form_validation_state: Rc<interaction::input_type::DefaultActionState>,
    native_document_owner: Option<Rc<dyn NativeDOMDocumentOwner>>,
    object_namespace: WeakJavaScriptHostObjectNamespace,
    services: doors::DOMServices,
    /// The CSSOM wrappers of the generated CSS interfaces (`css_wrappers`).
    css_wrappers: RefCell<CSSWrapperTable>,
    emit_mutation: Rc<RefCell<DOMMutationEmitter>>,
    scoped_emit_mutation: Option<ScopedDOMMutationEmitter>,
    // PrepareInvocation's capture of the one mutation a scoped host call
    // emits. Built once; each invocation swaps it in instead of allocating
    // a capturing emitter and its slot.
    captured_mutation: Rc<RefCell<Option<DOMMutation>>>,
    capturing_emit_mutation: Rc<RefCell<DOMMutationEmitter>>,
    // The current main-world CSSOM world value, reused while the realm and
    // world are unchanged instead of reallocated per host call.
    cssom_world_value: Option<Rc<style::ProductionCSSDOMWrapperWorld>>,
    prototypes: HashMap<String, JavaScriptValue>,
    method_wrappers: HashMap<String, JavaScriptFunction>,
    runtime_realm: WeakJavaScriptRealm,
    current_event: Rc<RefCell<Option<HostValue>>>,
    callback_context:
        Rc<RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>>,
    cssom_world: Rc<RefCell<Option<Rc<style::ProductionCSSDOMWrapperWorld>>>>,
    native_mutation_observers: Rc<DOMNativeMutationObservers>,
    current_script: HostObjectId,
    focused_node: Option<u64>,
    write_document: Option<Box<dyn FnMut(&str) -> bool>>,
    change_focus: Option<FocusChangeHandler>,
    /// HTMLElement::click's simulated click (`webapi_html::doors`).
    simulated_click: Option<webapi_html::doors::SimulatedClickHandler>,
    pointer_capture: Option<PointerCaptureHandler>,
    collections: Rc<RefCell<HashMap<HostObjectId, NodeCollection>>>,
    // cpp: NodeListsNodeData / LiveNodeList collection caching. Index by the
    // actual owner and collection key, never scan every retained collection.
    live_collection_ids: Rc<RefCell<LiveCollectionIds>>,
    iterators: Rc<RefCell<HashMap<HostObjectId, CollectionIterator>>>,
    records: Rc<RefCell<HashMap<HostObjectId, HashMap<String, HostValue>>>>,
    native_record_classes: Rc<RefCell<HashMap<HostObjectId, &'static str>>>,
    /// Each element's DOMTokenList per attribute ([SameObject] classList;
    /// Blink keeps it in the element's rare data).
    token_lists: RefCell<HashMap<(HostObjectId, &'static str), Rc<webapi_dom::dom_token_list::DOMTokenListNative>>>,
    /// Each control's ValidityState (`webapi_html::validity_state`).
    validity_states: webapi_html::validity_state::ValidityStates,
    /// Each element's DOMStringMap ([SameObject] dataset;
    /// `webapi_dom::dataset`) and the ids whose named-property wrapper
    /// exists.
    datasets: RefCell<HashMap<HostObjectId, Rc<webapi_dom::dataset::DatasetDOMStringMap>>>,
    dataset_wrappers: RefCell<std::collections::HashSet<HostObjectId>>,
    // Each custom element's ElementInternals and CustomStateSet
    // (`element_internals`).
    element_internals: webapi_html::element_internals::ElementInternalsObjects,
    /// Each Document's DOMImplementation ([SameObject] implementation).
    dom_implementations: RefCell<HashMap<HostObjectId, Rc<dyn std::any::Any>>>,
    /// The elements' NamedNodeMaps and Attr nodes (`webapi_dom::
    /// named_node_map`).
    attr_nodes: webapi_dom::named_node_map::AttrNodes,
    /// Each Document's FontFaceSet ready state (`webapi_css::font_face_set`).
    font_face_sets: RefCell<HashMap<HostObjectId, Rc<webapi_css::font_face_set::FontFaceSetDocument>>>,
    /// The document's DOMSelection ([SameObject] getSelection).
    selection_object: Rc<dyn std::any::Any>,
    /// The generated MutationObserver's delivery host; the observers owner
    /// holds it weakly.
    _mutation_observer_host: Rc<dyn webapi_dom::mutation_observers::ScriptMutationObserverHost>,
    task_attribution_tracker:
        Rc<std::cell::OnceCell<Rc<foundation::task_attribution::TaskAttributionTracker>>>,
    host_graph: Rc<DOMHostGraph>,
    next_collection_id: Rc<Cell<HostObjectId>>,
    native_store: Rc<window_store::WindowWrapperStore>,
    window_store: Rc<window_store::WindowWrapperStore>,
    listeners: ListenerTargets,
    event_handler_registry: Rc<EventHandlerRegistryTargets>,
    next_listener_slot: Cell<u64>,
    /// The backup element queue's microtask is queued
    /// (CustomElementReactionStack::EnqueueToBackupQueue); the microtask
    /// clears it.
    custom_element_backup_queued: Rc<Cell<bool>>,
    selector_service: Rc<RefCell<style::persistent_selector::PersistentSelectorService>>,
    // The realm's WebGL context wrappers (webapi_webgl area).
    webgl_contexts: webapi_webgl::context_table::WebGLContexts,
    canvas_dirty: Option<CanvasDirtyHandler>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DOMHostMemoryDiagnostics {
    pub collections: usize,
    pub iterators: usize,
    pub result_records: usize,
    pub record_fields: usize,
    pub listener_targets: usize,
    pub listener_entries: usize,
    pub events: usize,
    pub event_identities: usize,
}
impl DOMJavaScriptBindings {
    pub fn SetCloseWatcherHost(&self, host: CloseWatcherHost) {
        self.native_store.BindCloseWatcherHost(host);
    }
    pub(crate) fn BindAbortTaskScheduler(&self, scheduler: window_store::AbortTaskScheduler) {
        self.native_store.BindScheduler(scheduler);
    }
    /// The Window's posted-message task source (MessagePort's accept
    /// tasks).
    pub(crate) fn BindPostedMessageTaskRunner(&self, runner: window_store::PostedMessageTaskRunner) {
        self.window_store.BindPostedMessageTaskRunner(runner);
    }
    pub fn EventListenerInterest(&self) -> DOMEventListenerInterest {
        DOMEventListenerInterest::new(
            self.document.borrow().GetDocument().RootHandle(),
            self.listeners.clone(),
            self.event_handler_registry.clone(),
        )
    }

    /// Document's original SelectorQuery cache, shared with native consumers.
    pub fn SelectorQueryOwner(
        &self,
    ) -> Rc<RefCell<style::persistent_selector::PersistentSelectorService>> {
        self.selector_service.clone()
    }
}
impl DOMJavaScriptBindings {
    pub fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.event_handler_registry
            .HasPointerRawUpdateEventHandlers()
    }
    pub fn SetCanvasDirtyHandler(&mut self, handler: CanvasDirtyHandler) {
        self.canvas_dirty = Some(handler);
    }

    fn NotifyCanvasDirty(&self, context_id: HostObjectId) {
        if let (Some(handler), Some(dom_node_id)) = (
            self.canvas_dirty.as_ref(),
            self.webgl_contexts.CanvasFor(context_id),
        ) {
            handler(dom_node_id);
        }
    }

    /// Publish immutable front-buffer snapshots at the Page lifecycle boundary.
    /// Cross-origin texture/image uploads will flip `origin_clean` when those
    /// WebGL entry points are added; the current vertical slice accepts only
    /// same-document shader/buffer input and is therefore origin-clean.
    pub fn SnapshotCanvasPaintResources(&self) -> Vec<canvas::CanvasPaintResource> {
        self.document
            .borrow()
            .GetDocument()
            .SnapshotCanvasPaintResources()
    }

    pub fn MemoryDiagnostics(&self) -> DOMHostMemoryDiagnostics {
        let records = self.records.borrow();
        let listeners = self.listeners.borrow();
        let (events, event_identities) = self.services.MemoryCounts();
        DOMHostMemoryDiagnostics {
            collections: self.collections.borrow().len(),
            iterators: self.iterators.borrow().len(),
            result_records: records.len(),
            record_fields: records.values().map(HashMap::len).sum(),
            listener_targets: listeners
                .values()
                .filter(|target| target.HasEventListeners())
                .count(),
            listener_entries: listeners
                .values()
                .map(|target| {
                    target
                        .EventTypes()
                        .iter()
                        .map(|kind| target.NumberOfEventListeners(kind))
                        .sum::<usize>()
                })
                .sum(),
            events,
            event_identities,
        }
    }
    /// EventListenerProperties::blocking_event_listeners analogue used when
    /// deciding whether wheel input may run on the compositor thread.
    pub fn HasBlockingListener(&self, kind: &str) -> bool {
        if kind == "wheel" {
            return self.event_handler_registry.HasBlockingWheelEventHandlers();
        }
        self.listeners
            .borrow()
            .values()
            .any(|target| event_listeners::HasBlockingListener(target, kind))
    }

    /// Targets whose active listeners can cancel this event. Geometry belongs
    /// to Page/PrePaint; bindings expose identities only.
    pub fn BlockingListenerTargets(&self, kind: &str) -> Vec<HostObjectId> {
        self.listeners
            .borrow()
            .iter()
            .filter_map(|(id, target)| {
                (if kind == "wheel" {
                    self.event_handler_registry
                        .HasBlockingWheelHandler(&target.AsEventTargetRef())
                } else {
                    event_listeners::HasBlockingListener(target, kind)
                })
                .then_some(*id)
            })
            .collect()
    }
    pub fn SetBlockingWheelInvalidation(&self, emit: Rc<dyn Fn(Option<u64>)>) {
        self.event_handler_registry
            .SetBlockingWheelInvalidation(emit);
    }

    // cpp: webapi/dom_bindings.cc:236-240
    pub fn new(document: Rc<RefCell<DOM>>, emit_mutation: DOMMutationEmitter) -> Self {
        Self::WithHost(document, emit_mutation, DOMBindingsHost::default())
    }
    pub fn WithHost(
        document: Rc<RefCell<DOM>>,
        mut emit_mutation: DOMMutationEmitter,
        mut host: DOMBindingsHost,
    ) -> Self {
        // This is the script binding mutation entry. Frame-owner hooks retain
        // its explicit InContext fact through released-borrow notification
        // drains; parser/host mutations enter DOM without this scope.
        let mutation_document = Rc::downgrade(&document);
        let emit_mutation: DOMMutationEmitter = Box::new(move |mutation| {
            let _context = mutation_document.upgrade().map(|document| {
                document
                    .borrow()
                    .GetDocument()
                    .EnterFrameOwnerCreationContext(
                        dom::frame_owner_loading::FrameOwnerCreationContext::Script,
                    )
            });
            emit_mutation(mutation);
        });
        // Binding this Document to its Window supplies Document constructor's
        // dom_window_ branch (document.cc:1010), on the canonical owner.
        document
            .borrow()
            .GetDocument()
            .SetReadyState(dom::document_parser_lifecycle::DocumentReadyState::Loading);
        let collections = Rc::new(RefCell::new(HashMap::new()));
        let live_collection_ids = Rc::new(RefCell::new(HashMap::new()));
        let iterators = Rc::new(RefCell::new(HashMap::new()));
        let records = Rc::new(RefCell::new(HashMap::new()));
        let listeners = Rc::new(RefCell::new(HashMap::new()));
        if host.event_clock.is_none() {
            host.event_clock = Some(Rc::new(doors::StandaloneEventClock::new()));
        }
        let event_clock = host.event_clock.clone();
        let observer_targets = host.observer_targets.clone();
        let services = doors::DOMServices::new(host);
        let native_record_classes = Rc::new(RefCell::new(HashMap::new()));
        let host_graph = Rc::new(DOMHostGraph::new(
            document.clone(),
            collections.clone(),
            live_collection_ids.clone(),
            iterators.clone(),
            records.clone(),
            native_record_classes.clone(),
            listeners.clone(),
            services.events.clone(),
        ));
        let native_mutation_observers =
            DOMNativeMutationObservers::new(&document, host_graph.clone());
        let next_collection_id = Rc::new(Cell::new(1 << 62));
        let current_event = Rc::new(RefCell::new(None));
        let exception_ids = next_collection_id.clone();
        let exception_classes = native_record_classes.clone();
        let exception_records = records.clone();
        let exception_graph = Rc::downgrade(&host_graph);
        let native_store = window_store::WindowWrapperStore::new(
            &document,
            &host_graph,
            next_collection_id.clone(),
            native_record_classes.clone(),
            listeners.clone(),
            services.events.clone(),
            current_event.clone(),
            services.event_state.clone(),
            event_clock,
            Rc::new(move |name, message| {
                Self::CreateDOMExceptionRecord(
                    &exception_ids,
                    &exception_classes,
                    &exception_records,
                    &exception_graph
                        .upgrade()
                        .expect("live DOMException binding graph"),
                    HostValue::String(name.into()),
                    HostValue::String(message.into()),
                )
            }),
        );
        assert!(host_graph.window_store.set(native_store.clone()).is_ok());
        webapi_dom::observers::ObserverHost::ObserverState(&*native_store)
            .BindTargets(observer_targets);
        let mutation_observer_host: Rc<dyn webapi_dom::mutation_observers::ScriptMutationObserverHost> =
            Rc::new(dom_objects::MutationObserverScriptHost {
                store: native_store.clone(),
            });
        native_mutation_observers.BindScriptObserverHost(&mutation_observer_host);
        let form_validation_state = Rc::new(interaction::input_type::DefaultActionState::default());
        form_validation_state
            .SetValidationPatternEngine(crate::form_validation::CreateValidationPatternEngine());
        interaction::default_actions_unit::form_validation::InstallStandaloneInputValueSanitizer(
            &document,
            form_validation_state.clone(),
        );
        let captured_mutation = Rc::new(RefCell::new(None));
        let capture = captured_mutation.clone();
        let capturing_emit_mutation: DOMMutationEmitter = Box::new(move |m: &DOMMutation| {
            assert!(
                capture.borrow().is_none(),
                "a DOM host invocation emits one mutation"
            );
            *capture.borrow_mut() = Some(m.clone());
        });
        Self {
            captured_mutation,
            capturing_emit_mutation: Rc::new(RefCell::new(capturing_emit_mutation)),
            cssom_world_value: None,
            form_validation_state,
            native_mutation_observers,
            native_document_owner: None,
            object_namespace: Default::default(),
            services,
            document,
            emit_mutation: Rc::new(RefCell::new(emit_mutation)),
            scoped_emit_mutation: None,
            prototypes: HashMap::new(),
            method_wrappers: HashMap::new(),
            runtime_realm: WeakJavaScriptRealm::default(),
            current_event,
            callback_context: Default::default(),
            cssom_world: Default::default(),
            css_wrappers: Default::default(),
            current_script: 0,
            focused_node: None,
            write_document: None,
            change_focus: None,
            simulated_click: None,
            pointer_capture: None,
            collections,
            live_collection_ids,
            iterators,
            records,
            native_record_classes,
            token_lists: Default::default(),
            validity_states: Default::default(),
            datasets: Default::default(),
            dataset_wrappers: Default::default(),
            element_internals: Default::default(),
            dom_implementations: Default::default(),
            attr_nodes: Default::default(),
            font_face_sets: Default::default(),
            selection_object: Rc::new(dom_objects::SelectionOwner),
            _mutation_observer_host: mutation_observer_host,
            task_attribution_tracker: Default::default(),
            host_graph,
            next_collection_id,
            window_store: native_store.clone(),
            native_store,
            listeners,
            event_handler_registry: Rc::new(EventHandlerRegistryTargets::default()),
            next_listener_slot: Cell::new(1 << 61),
            custom_element_backup_queued: Default::default(),
            selector_service: Rc::new(RefCell::new(Default::default())),
            webgl_contexts: webapi_webgl::context_table::WebGLContexts::new(),
            canvas_dirty: None,
        }
    }

    fn NewListenerSlot(&self) -> u64 {
        let slot = self.next_listener_slot.get();
        assert!(slot < 1 << 62, "listener reference slots exhausted");
        self.next_listener_slot.set(slot + 1);
        slot
    }
    fn StoreListenerCallback(
        &self,
        target: HostObjectId,
        slot: u64,
        callback: &JavaScriptFunction,
    ) -> ListenerCallback {
        self.host_graph
            .ListenerReference(target, slot, Some(callback.clone()));
        ListenerCallback::Traced(callback.Downgrade())
    }
    fn RemoveListenerReference(&self, listener: &Listener) {
        if matches!(listener.callback, ListenerCallback::Traced(_)) {
            self.host_graph
                .ListenerReference(listener.target, listener.reference_slot, None);
        }
    }

    // cpp: webapi/dom_bindings.h:33
    // scoped runtime is a Rust reborrow adapter.
    pub fn BindFormValidationState(
        &mut self,
        state: Rc<interaction::input_type::DefaultActionState>,
    ) {
        self.form_validation_state = state;
    }
    pub fn SetFormValidationHandler(&mut self, handler: Option<doors::FormValidationHandler>) {
        self.services.host.validate_form = handler;
    }
    pub fn SetDocumentEditorCommandHandler(
        &mut self,
        handler: Option<doors::DocumentEditorCommandHandler>,
    ) {
        self.services.host.document_editor_command = handler;
    }
    pub fn SetDocumentEditorCommandExecutor(
        &mut self,
        handler: Option<doors::DocumentEditorCommandExecutor>,
    ) {
        self.services.host.execute_document_editor_command = handler;
    }
    pub fn SetDOMSelectionHost(&mut self, host: Option<doors::DOMSelectionHost>) {
        self.services.host.selection = host;
    }
    pub fn SetTextControlSelectionHost(
        &mut self,
        host: Option<doors::TextControlSelectionHost>,
    ) {
        self.services.host.text_control_selection = host;
    }
    pub fn SetFocusChangeHandler(&mut self, handler: Option<FocusChangeHandler>) {
        self.change_focus = handler;
    }

    /// HTMLElement.innerText's setter (HTMLElement::setInnerText) and
    /// HTMLOptionsCollection add / remove / length setter / indexed setter
    /// (html_options_collection.cc:73-109), run by the HTML area with the
    /// DOM emitter once the bindings borrow is released.
    fn PrepareHTMLTextAndOptions(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        use webapi_bindings::wrapper_store::GeneratedCall;
        let text = |value: &HostValue| -> Vec<u16> {
            match value {
                HostValue::String(text) => text.encode_utf16().collect(),
                HostValue::String16(units) => units.to_vec(),
                _ => Vec::new(),
            }
        };
        let options_root = |id: HostObjectId| {
            self.collections
                .borrow()
                .get(&id)
                .filter(|collection| collection.kind == "options")
                .map(|collection| collection.root)
        };
        let document = self.document.clone();
        let emit = self.emit_mutation.clone();
        // The indexed setter of an options collection wrapper (a host
        // property write; AnonymousIndexedSetter).
        if call.operation == HostOperation::kSet {
            let select = options_root(call.receiver)?;
            let option = call.arguments.first().cloned().unwrap_or_default();
            // The length setter reached through the exotic wrapper's host
            // property write ([CEReactions] unsigned long conversion).
            if call.member == "length" {
                let length = match &option {
                    HostValue::Number(length) if length.is_finite() => (*length as i64 as u32) as usize,
                    _ => 0,
                };
                return Some(Box::new(move |_| {
                    webapi_html::options_collection::SetLength(&document, select, length, &mut |m| {
                        (emit.borrow_mut())(m)
                    })
                }));
            }
            let index = call.member.parse::<u32>().ok().filter(|index| index.to_string() == call.member)?;
            return Some(Box::new(move |_| {
                webapi_html::options_collection::SetOption(&document, select, index as usize, &option, &mut |m| {
                    (emit.borrow_mut())(m)
                })
            }));
        }
        match GeneratedCall::Read(call)? {
            GeneratedCall::Setter {
                receiver,
                interface: "HTMLElement",
                member: "innerText",
                value,
            } => {
                let id = self.LocalHostObject(receiver)?;
                if !self.ImplementsDOMInterface(id, "HTMLElement") {
                    return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                }
                let units = text(value);
                Some(Box::new(move |_| {
                    webapi_html::html_element_text::SetInnerText(&document, id, &units, &mut |m| {
                        (emit.borrow_mut())(m)
                    })
                }))
            }
            GeneratedCall::Setter {
                receiver,
                interface: "HTMLOptionsCollection",
                member: "length",
                value,
            } => {
                let select = options_root(self.LocalHostObject(receiver)?)?;
                let length = match value {
                    HostValue::Number(length) => *length as usize,
                    _ => 0,
                };
                Some(Box::new(move |_| {
                    webapi_html::options_collection::SetLength(&document, select, length, &mut |m| {
                        (emit.borrow_mut())(m)
                    })
                }))
            }
            GeneratedCall::Operation {
                receiver,
                member: member @ ("add" | "remove"),
                arguments,
            } => {
                let select = options_root(self.LocalHostObject(receiver)?)?;
                let member = member.to_owned();
                let arguments = arguments.to_vec();
                Some(Box::new(move |_| {
                    let mut emit = |m: &DOMMutation| (emit.borrow_mut())(m);
                    if member == "add" {
                        let element = arguments.first().cloned().unwrap_or_default();
                        let before = arguments.get(1).cloned().unwrap_or_default();
                        webapi_html::options_collection::Add(&document, select, &element, &before, &mut emit)
                    } else {
                        let index = match arguments.first() {
                            Some(HostValue::Number(index)) => *index,
                            _ => -1.0,
                        };
                        webapi_html::options_collection::Remove(&document, select, index, &mut emit)
                    }
                }))
            }
            _ => None,
        }
    }

    /// HTMLElement::click's DispatchSimulatedClick door.
    pub fn SetSimulatedClickHandler(&mut self, handler: Option<webapi_html::doors::SimulatedClickHandler>) {
        self.simulated_click = handler;
    }
    pub fn SetDOMEventTargetResolver(&mut self, resolver: doors::DOMEventTargetResolver) {
        self.services.host.resolve_event_target = Some(resolver);
    }

    pub fn SetPointerCaptureHandler(&mut self, handler: Option<PointerCaptureHandler>) {
        self.pointer_capture = handler;
    }

    pub fn SetScopedMutationEmitter(&mut self, emitter: ScopedDOMMutationEmitter) {
        let document = Rc::downgrade(&self.document);
        self.scoped_emit_mutation = Some(Rc::new(move |mutation, runtime| {
            let _context = document.upgrade().map(|document| {
                document
                    .borrow()
                    .GetDocument()
                    .EnterFrameOwnerCreationContext(
                        dom::frame_owner_loading::FrameOwnerCreationContext::Script,
                    )
            });
            emitter(mutation, runtime)
        }));
    }

    pub fn BindNativeDocumentOwner(&mut self, owner: Rc<dyn NativeDOMDocumentOwner>) {
        assert!(
            self.native_document_owner.is_none(),
            "one native owner for this Window binding"
        );
        assert_eq!(
            owner.DocumentIdentity(),
            self.document.borrow().GetDocument().RootHandle()
        );
        self.native_document_owner = Some(owner);
    }

    pub fn DisassociateWindowDocument(&mut self) {
        let id = self
            .document
            .borrow()
            .GetDocument()
            .Node(self.document.borrow().GetDocument().Root())
            .Id();
        self.host_graph.SetRoot(id, 0, false);
    }
    /// Lend the Window's request loader to its wrapper store: native
    /// XMLHttpRequests start their loads there (ThreadableLoader).
    pub fn BindXMLHttpRequestLoader(
        &self,
        loader: Rc<RefCell<webapi_fetch::xml_http_request::XMLHttpRequestLoader>>,
    ) {
        self.window_store.BindXMLHttpRequestLoader(loader);
    }
    /// The Window networking task's hand-off of a native XMLHttpRequest
    /// completion to its request, in the Window's wrapper store.
    pub fn XMLHttpRequestCompletion(&self) -> window_store::XMLHttpRequestCompletion {
        self.window_store.XMLHttpRequestCompletion()
    }
    pub(crate) fn DocumentURLForWindow(&self) -> String {
        self.document
            .borrow()
            .GetDocument()
            .DocumentURL()
            .to_owned()
    }
    pub fn BindHostObjectNamespace(&mut self, namespace: &JavaScriptHostObjectNamespace) {
        assert!(
            self.object_namespace.Upgrade().is_none(),
            "one namespace for these original bindings"
        );
        self.object_namespace = namespace.Downgrade();
        self.native_store.BindNamespace(namespace);
        self.native_mutation_observers
            .BindHostObjectNamespace(namespace);
    }
    pub fn HostObjectNamespace(&self) -> Option<JavaScriptHostObjectNamespace> {
        self.object_namespace.Upgrade()
    }
    /// The generated Window's `fetch` host member
    /// (window_or_worker_global_scope_fetch.idl): GlobalFetch::fetch in the
    /// Window's wrapper store, once the bindings borrow is released.
    pub(crate) fn PrepareWindowFetch(&self, arguments: &[HostValue]) -> HostContinuation {
        let owner = self.window_store.clone();
        let arguments = arguments.to_vec();
        Box::new(move |runtime| owner.Fetch(&arguments, runtime))
    }
    /// Page changed a media value: the Window's MediaQueryMatcher
    /// re-evaluates its lists and queues their change events.
    pub fn MediaFeaturesChanged(&self, viewport: webapi_window::viewport::WindowViewport) {
        self.window_store.MediaFeaturesChanged(viewport);
    }
    pub fn HasPendingMediaQueryChanges(&self) -> bool {
        self.window_store.HasPendingMediaQueryChanges()
    }
    /// The queued MediaQueryList change events' dispatch, run before the
    /// next animation frame's callbacks without this bindings borrow.
    pub fn MediaQueryChangeDispatch(&self) -> Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)> {
        let owner = self.window_store.clone();
        Box::new(move |runtime| owner.DispatchMediaQueryChanges(runtime))
    }
    /// Whether wrapper `receiver` is an IdleDeadline of the Window's store.
    pub(super) fn IdleDeadlineImplements(&self, receiver: HostObjectId) -> bool {
        window_members::IdleDeadlineImplements(&*self.window_store, receiver)
    }
    /// An IdleDeadline wrapper of the Window's store, for a
    /// requestIdleCallback invocation.
    pub fn WrapIdleDeadline(
        &self,
        deadline: webapi_window::scripted_idle_task_controller::IdleDeadline,
    ) -> HostValue {
        self.window_store.WrapNative(Rc::new(deadline))
    }
    /// The Window's clock and time origin for its Performance
    /// (`webapi_window::performance`, in the Window's wrapper store).
    pub(crate) fn BindPerformance(&self, timing: Rc<webapi_window::performance::WindowPerformanceTiming>) {
        self.window_store.BindPerformance(timing);
    }
    /// The task runner of the Performance observer delivery task
    /// (TaskType::kPerformanceTimeline: the Window's task source).
    pub(crate) fn BindPerformanceTimelineTaskRunner(
        &self,
        runner: window_store::PerformanceTimelineTaskRunner,
    ) {
        self.window_store.BindPerformanceTimelineTaskRunner(runner);
    }
    /// `window.performance` (DOMWindowPerformance::performance): the
    /// Window store's Performance wrapper, read by the realm global host.
    /// The realm's interface prototype objects by interface name (the
    /// generated bootstrap's `install` registry), read by the realm global
    /// host for the Window-owned platform objects.
    pub(crate) fn InterfacePrototypeSource(
        this: &Rc<RefCell<Self>>,
    ) -> Rc<dyn Fn(&str) -> Option<HostValue>> {
        let owner = Rc::downgrade(this);
        Rc::new(move |name| {
            let owner = owner.upgrade()?;
            let owner = owner.try_borrow().ok()?;
            owner.prototypes.get(name).cloned().map(HostValue::JavaScriptValue)
        })
    }
    pub(crate) fn PerformanceWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move || owner.upgrade()?.PerformanceWrapper())
    }
    /// WindowPerformance's ready Event Timing entries, reported to the
    /// Window store's timeline.
    pub(crate) fn EventTimingReporter(&self) -> Rc<dyn Fn(HostValue)> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move |record| {
            if let Some(owner) = owner.upgrade() {
                owner.ReportEventTiming(&record);
            }
        })
    }
    /// `navigator.gpu` (NavigatorGPU, webapi_window navigator_gpu.idl): the
    /// Window store's GPU wrapper, read by the realm global host.
    pub(crate) fn GPUWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move || owner.upgrade()?.GPUWrapper())
    }
    /// Whether wrapper `receiver` is the Window store's GPU.
    pub(super) fn GPUImplements(&self, receiver: HostObjectId) -> bool {
        self.window_store.GPUOf(receiver).is_some()
    }
    /// Whether wrapper `receiver` of the Window's store implements the
    /// Performance-family `interface`.
    pub(super) fn PerformanceObjectImplements(&self, receiver: HostObjectId, interface: &str) -> bool {
        window_members::PerformanceObjectImplements(&*self.window_store, receiver, interface)
    }
    /// Whether wrapper `receiver` is one of the Window's Storage areas.
    pub(super) fn StorageImplements(&self, receiver: HostObjectId) -> bool {
        self.window_store.StorageOf(receiver).is_some()
    }
    /// Whether wrapper `receiver` is one of the Window's MediaQueryLists.
    pub(super) fn MediaQueryListImplements(&self, receiver: HostObjectId) -> bool {
        self.window_store.MediaQueryListOf(receiver).is_some()
    }
    /// Reusing an existing Context keeps its installed, original IDL objects;
    /// it does not evaluate bootstrap or consult replaceable author globals.
    pub fn CopyWindowIDLBindingsForReuse(&mut self, previous: &Self) {
        self.window_store = previous.window_store.clone();
        let window_target = previous.ListenerTarget(0);
        self.listeners.borrow_mut().insert(0, window_target);
        self.current_event = previous.current_event.clone();
        self.native_store
            .BindCurrentEvent(self.current_event.clone());
        if let Some(callback) = previous.method_wrappers.get("__callEventHandler") {
            self.native_store.BindHandlerWrapper(callback);
        }
        for name in ["__jsonParse", "__jsonStringify"] {
            if let Some(callback) = previous.method_wrappers.get(name) {
                self.native_store.BindScriptJSON(name, callback);
            }
        }
        assert!(self.prototypes.is_empty() && self.method_wrappers.is_empty());
        self.prototypes = previous.prototypes.clone();
        self.method_wrappers = previous.method_wrappers.clone();
        if let Some(delivery) = self.method_wrappers.get("__deliverMutationObserver") {
            // The retained IDL wrapper table owns this callback. The observer
            // keeps only its weak identity, as in the initial installation.
            self.native_mutation_observers.BindScriptDelivery(delivery);
        }
        *self.services.event_state.borrow_mut() = previous.services.event_state.borrow().clone();
    }

    // cpp: webapi/dom_bindings.h:50
    // The caller supplies a full or current-context runtime during delivery.
    // Retain only the source binding's validity, avoiding a host/realm cycle.
    pub fn BindRuntime(&mut self, realm: &JavaScriptRealm) {
        self.runtime_realm = realm.Downgrade();
        self.native_store.BindRuntime(realm);
        self.native_mutation_observers.BindRuntime(realm);
    }

    /// The Window store as the DOM area's observers borrow it.
    pub(crate) fn ObserverHost(&self) -> Rc<dyn webapi_dom::observers::ObserverHost> {
        self.native_store.clone()
    }
    pub fn NativeMutationObservers(&self) -> Rc<DOMNativeMutationObservers> {
        self.native_mutation_observers.clone()
    }

    pub fn SetReadyState(&mut self, state: String) {
        use dom::document_parser_lifecycle::DocumentReadyState as S;
        let state = match state.as_str() {
            "loading" => S::Loading,
            "interactive" => S::Interactive,
            "complete" => S::Complete,
            _ => panic!("source Document ready state"),
        };
        self.document.borrow().GetDocument().SetReadyState(state);
    }

    pub fn SetCurrentScript(&mut self, id: HostObjectId) {
        if self.current_script != id {
            self.host_graph.SetRoot(self.current_script, 5, false);
            self.host_graph.SetRoot(id, 5, true);
        }
        self.current_script = id;
    }

    // cpp: webapi/dom_bindings.h:58
    pub fn SetFocusedNode(&mut self, id: Option<u64>) {
        if self.focused_node != id {
            if let Some(old) = self.focused_node {
                self.host_graph.SetRoot(old, 3, false);
            }
            if let Some(id) = id {
                self.host_graph.SetRoot(id, 3, true);
            }
        }
        self.focused_node = id;
    }

    // Rust callback adapter for DOMBindingsHost::write_document.
    pub fn SetDocumentWriteHandler(&mut self, handler: Box<dyn FnMut(&str) -> bool>) {
        self.write_document = Some(handler);
    }

    fn value(value: HostValue) -> HostResult {
        webapi_bindings::host_result::value(value)
    }

    fn unhandled() -> HostResult {
        webapi_bindings::host_result::unhandled()
    }

    fn popup_error(error: &dom::error::DOMException) -> HostResult {
        webapi_dom::dom_exception::ThrowDOMException(error)
    }
    fn type_error(message: &str) -> HostResult {
        webapi_bindings::host_result::type_error(message)
    }

    fn node(&self, id: HostObjectId) -> Option<usize> {
        self.document.borrow().GetDocument().FindNodeById(id)
    }

    fn method(&self, receiver: HostObjectId, name: &str) -> HostResult {
        if let Some(wrapper) = self.method_wrappers.get(name) {
            return Self::value(HostValue::JavaScriptFunction(wrapper.clone()));
        }
        Self::value(HostValue::Method(HostMethodRef {
            receiver,
            name: name.into(),
        }))
    }

    fn get(&self, receiver: HostObjectId, member: &str) -> HostResult {
        if receiver == 0 && member == "event" {
            return Self::value(self.current_event.borrow().clone().unwrap_or_default());
        }
        // cpp: webapi/dom_bindings.cc:269-300
        if let Some(record) = self.records.borrow().get(&receiver) {
            return record
                .get(member)
                .cloned()
                .map_or_else(Self::unhandled, Self::value);
        }
        if self.iterators.borrow().contains_key(&receiver) {
            return if member == "next" {
                self.method(receiver, member)
            } else {
                Self::unhandled()
            };
        }
        // cpp: webapi/dom_bindings.cc:278-285
        if is_event_handler(member) {
            return self
                .listeners
                .borrow()
                .get(&receiver)
                .and_then(|target| target.GetAttributeEventListener(&member[2..]))
                .and_then(|listener| Listener::From(listener.as_ref()).callback.Resolve())
                .map_or_else(
                    || Self::value(HostValue::Null(JavaScriptNull)),
                    |callback| Self::value(HostValue::JavaScriptFunction(callback)),
                );
        }
        if let Some(collection) = self.collections.borrow().get(&receiver) {
            // HTMLOptionsCollection's own operations live on its generated
            // prototype.
            if collection.kind == "options" && matches!(member, "add" | "remove" | "selectedIndex") {
                return Self::unhandled();
            }
            if member == "item"
                || (member == "namedItem"
                    && CollectionInterfaceName(&collection.kind) != "NodeList")
            {
                let class = CollectionInterfaceName(&collection.kind);
                if self.prototypes.contains_key(class) {
                    // The generated NodeList / HTMLCollection operations
                    // live on the real prototype. Preserve Reflect getter
                    // and error frames and own/prototype overrides;
                    // argument conversion runs before host traversal.
                    return Self::unhandled();
                }
                // Preserve the raw host protocol before bootstrap installation.
                return Self::value(HostValue::Method(HostMethodRef {
                    receiver,
                    name: member.into(),
                }));
            }
            let nodes = self.collection_nodes(collection);
            if member == "length" {
                return Self::value(HostValue::Number(nodes.len() as f64));
            }
            // std::from_chars accepts decimal digits without leading +/-/space.
            if !member.is_empty() && member.bytes().all(|c| c.is_ascii_digit()) {
                if let Ok(index) = member.parse::<usize>() {
                    if let Some(&id) = nodes.get(index) {
                        return Self::value(HostValue::Object(HostObjectRef { id }));
                    }
                }
            }
            return Self::unhandled();
        }
        // cpp: webapi/dom_bindings.cc:301-322
        if receiver == 0 {
            // cpp: webapi/dom_bindings.cc:302-309
            if matches!(
                member,
                "addEventListener" | "removeEventListener" | "dispatchEvent"
            ) {
                if let Some(wrapper) = self.method_wrappers.get(&format!("__window_{member}")) {
                    return Self::value(HostValue::JavaScriptFunction(wrapper.clone()));
                }
                return Self::value(HostValue::Method(HostMethodRef {
                    receiver: 0,
                    name: member.into(),
                }));
            }
            if matches!(member, "__domInvoke" | "__domInstall" | "__domWrap") {
                return self.method(0, member);
            }
            if member == "document" {
                let root = self.document.borrow().GetDocument().Root();
                let id = self.document.borrow().GetDocument().Node(root).Id();
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            if matches!(member, "window" | "self" | "parent" | "top") {
                return Self::value(HostValue::Object(HostObjectRef { id: 0 }));
            }
            if let Some(wrapper) = self.method_wrappers.get(member) {
                return Self::value(HostValue::JavaScriptFunction(wrapper.clone()));
            }
            return Self::unhandled();
        }
        if let Some(result) = webapi_events::realm_events::GetBoundEvent(&*self, receiver, member) {
            return result;
        }
        if self.document.borrow().GetDocument().FindNodeById(receiver).is_none() {
            // Attributes of the generated Range interfaces.
            if let Some(result) =
                self.DispatchGeneratedRange(receiver, IDLOperation::Get, member, &[])
            {
                return result;
            }
            // Attributes and DOMRectList indices of the geometry wrappers.
            if let Some(result) =
                self.DispatchGeneratedGeometry(receiver, IDLOperation::Get, member, &[])
            {
                return result;
            }
            // Attributes and indices of the DOMTokenList wrappers.
            if let Some(result) =
                self.DispatchGeneratedTokenList(receiver, IDLOperation::Get, member, &[])
            {
                return result;
            }
            // Attributes of the DOM area's other objects (`dom_objects`).
            if let Some(result) = self.DispatchDOMObject(receiver, IDLOperation::Get, member, &[]) {
                return result;
            }
            return Self::type_error("host object no longer exists");
        }
        // Element.classList (generated host member): the element's one
        // DOMTokenList over `class`.
        if member == "classList" {
            return self.TokenListFor(receiver, "class");
        }
        // Document.implementation (generated host member).
        if member == "implementation" && self.IsDocumentNode(receiver) {
            return self.DocumentImplementation(receiver);
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document
            .FindNodeById(receiver)
            .expect("checked above");
        let node = document.Node(index);
        // cpp: webapi/dom_bindings.cc:384-385
        if matches!(member, "childNodes" | "children") {
            return Self::value(HostValue::Object(self.collection(receiver, member, "")));
        }
        // The generated Document's HTMLCollection attributes (document.idl,
        // [SameObject]: one live collection per kind; plugins is
        // ImplementedAs=embeds).
        if node.Type() == DOMNodeType::kDocument
            && matches!(
                member,
                "images" | "embeds" | "plugins" | "links" | "forms" | "scripts" | "anchors"
            )
        {
            let kind = if member == "plugins" { "embeds" } else { member };
            return Self::value(HostValue::Object(self.collection(receiver, kind, "")));
        }
        if member == "options" && node.IsHTMLElement("select") {
            return Self::value(HostValue::Object(self.collection(receiver, "options", "")));
        }
        if is_method(node.Type(), member) {
            return self.method(receiver, member);
        }
        // Attributes of the generated WebIDL interfaces (webidl_codegen).
        if let Some(operation) =
            DispatchGeneratedMember(document, index, receiver, IDLOperation::Get, member, &[])
        {
            drop(owner);
            return self.RunGenerated(receiver, operation);
        }
        // cpp: webapi/dom_bindings.cc:360-388
        // activeElement and currentScript read frame/binding state; the
        // other Document attributes live in `webapi_dom::document`.
        if node.Type() == DOMNodeType::kDocument {
            match member {
                "activeElement" => {
                    let focused = if let Some(read) = &self.services.host.read_document_focus {
                        read(document.RootHandle().Identity())
                            .and_then(|focus| focus.active_element)
                    } else {
                        self.focused_node
                    };
                    if let Some(id) = focused {
                        return Self::value(HostValue::Object(HostObjectRef { id }));
                    }
                    return self.get(receiver, "body");
                }
                "currentScript" => {
                    return if self.current_script == 0 {
                        Self::value(HostValue::Null(JavaScriptNull))
                    } else {
                        Self::value(HostValue::Object(HostObjectRef {
                            id: self.current_script,
                        }))
                    };
                }
                _ => {}
            }
        }
        if let Some(result) =
            webapi_dom::document::GetDocumentAttribute(document, index, receiver, node, member)
        {
            return result;
        }
        // HTMLImageElement attributes (Blink core/html).
        if let Some(result) = webapi_html::image::GetImageAttribute(document, index, node, member) {
            return result;
        }
        // Element, Node and CharacterData attributes (Blink core/dom).
        if let Some(result) = webapi_dom::element::GetElementAttribute(node, member) {
            return result;
        }
        if let Some(result) = webapi_dom::node::GetNodeAttribute(document, index, node, member) {
            return result;
        }
        // Form control attributes (Blink core/html/forms).
        webapi_html::forms::GetFormControlAttribute(document, index, node, member)
            .unwrap_or_else(Self::unhandled)
    }

    fn IsEventTargetReceiver(&self, receiver: u64) -> bool {
        receiver == 0
            || self.node(receiver).is_some()
            || self.native_store.NativeTarget(receiver).is_some()
    }
    fn SetEventHandler(&self, receiver: u64, event_type: &str, arguments: &[HostValue]) {
        let target = self.ListenerTarget(receiver);
        let previous = target.GetAttributeEventListener(event_type);
        let listener = if let Some(HostValue::JavaScriptFunction(callback)) = arguments.first() {
            let slot = self.NewListenerSlot();
            Some(
                Rc::new(Listener::new(
                    receiver,
                    self.StoreListenerCallback(receiver, slot, callback),
                    slot,
                    true,
                    self.callback_context.borrow().clone(),
                    self.callback_context.clone(),
                    { let weak = Rc::downgrade(&self.native_store); let weak: std::rc::Weak<dyn std::any::Any> = weak; weak },
                ))
                    as interaction::dispatch::core::dom::events::event_listener::EventListenerRef,
            )
        } else {
            None
        };
        target.SetAttributeEventListener(event_type, listener);
        // Replacing the callback keeps the RegisteredEventListener's place
        // in every source snapshot while updating its one traced edge.
        if let Some(previous) = previous {
            self.RemoveListenerReference(Listener::From(previous.as_ref()));
        }
    }
    fn set(&mut self, receiver: HostObjectId, member: &str, arguments: &[HostValue]) -> HostResult {
        // An Event has no host-settable members; script fields of Event
        // subclasses (CustomEvent.detail, MessageEvent.data, ...) are
        // ordinary properties of the wrapper.
        // Setters of the generated CSS interfaces (`css_wrappers`).
        if let Some(result) = self.DispatchCSS(receiver, IDLOperation::Set, member, arguments) {
            return result;
        }
        // Setters of the geometry wrappers (DOMRect x / y / width / height).
        if let Some(result) =
            self.DispatchGeneratedGeometry(receiver, IDLOperation::Set, member, arguments)
        {
            return result;
        }
        // DOMTokenList.value's setter.
        if let Some(result) =
            self.DispatchGeneratedTokenList(receiver, IDLOperation::Set, member, arguments)
        {
            return result;
        }
        // TreeWalker.currentNode's setter (`dom_objects`).
        if let Some(result) = self.DispatchDOMObject(receiver, IDLOperation::Set, member, arguments) {
            return result;
        }
        if self.services.IsEvent(receiver) {
            return Self::unhandled();
        }
        // Setters of the generated WebIDL interfaces (webidl_codegen), ahead
        // of the hand-written setters below, which keep the members the
        // generated bindings do not bind.
        if receiver != 0 {
            let operation = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                document.FindNodeById(receiver).and_then(|index| {
                    DispatchGeneratedMember(
                        document,
                        index,
                        receiver,
                        IDLOperation::Set,
                        member,
                        arguments,
                    )
                })
            };
            if let Some(operation) = operation {
                return self.RunGenerated(receiver, operation);
            }
        }
        // HTMLOptionElement.selected (Blink core/html/forms).
        if member == "selected" {
            let index = self.node(receiver);
            // The read borrow ends with this statement, before the emitter
            // applies the mutation.
            let write = webapi_html::forms::SetOptionSelected(
                self.document.borrow().GetDocument(),
                index,
                receiver,
                arguments,
            );
            return match write {
                Ok(write) => {
                    (self.emit_mutation.borrow_mut())(&write.mutation);
                    write.result
                }
                Err(error) => error,
            };
        }
        // cpp: webapi/dom_bindings.cc:479-495
        if is_event_handler(member) {
            self.SetEventHandler(receiver, &member[2..], arguments);
            return HostResult::default();
        }
        // cpp: webapi/dom_bindings.cc:499-555
        if receiver == 0 {
            return Self::unhandled();
        }
        let Some(index) = self.node(receiver) else {
            return Self::unhandled();
        };
        let owner = self.document.borrow();
        let node = owner.GetDocument().Node(index);
        // HTMLInputElement.checked / indeterminate (Blink core/html/forms).
        if let Some(write) =
            webapi_html::forms::SetInputBooleanState(node, receiver, member, arguments)
        {
            return match write {
                Ok(write) => {
                    drop(owner);
                    (self.emit_mutation.borrow_mut())(&write.mutation);
                    write.result
                }
                Err(error) => error,
            };
        }
        if !matches!(
            member,
            "textContent" | "nodeValue" | "innerHTML" | "value" | "id" | "className"
        ) {
            return Self::unhandled();
        }
        // textContent / nodeValue / innerHTML / id / className: the
        // DOM area's setters.
        if let Some(operation) = webapi_dom::operations::SetNodeAttribute(
            owner.GetDocument(),
            index,
            receiver,
            member,
            arguments,
        ) {
            drop(owner);
            return webapi_dom::operations::Run(&self.emit_mutation, operation);
        }
        // HTMLInputElement / HTMLOptionElement.value. The form control value
        // setter for a UTF-16 DOMString (Blink core/html/forms).
        if let Some(write) = webapi_html::forms::SetControlValueUTF16(node, receiver, arguments) {
            drop(owner);
            (self.emit_mutation.borrow_mut())(&write.mutation);
            return write.result;
        }
        let Some(value) = dom_string_argument(arguments.first()) else {
            return Self::type_error(&format!("{member} requires a string-convertible value"));
        };
        let option_value = node.IsHTMLElement("option");
        let mutation_type = if option_value {
            DOMMutationType::kSetAttribute
        } else {
            if !is_control(node) {
                return Self::type_error("value is only writable on form controls");
            }
            DOMMutationType::kSetControlValue
        };
        drop(owner);
        let mut trace = browser_tracing::span("dom", "DOMMutationHost");
        trace.set("mutation_type", mutation_type as u8 as f64);
        (self.emit_mutation.borrow_mut())(&DOMMutation {
            mutation_type,
            target_node_id: receiver,
            name: if option_value { "value" } else { "" }.into(),
            value: value.clone(),
            utf16_value: match arguments.first() {
                Some(HostValue::String16(units)) => Some(units.clone()),
                _ => None,
            },
            ..Default::default()
        });
        Self::value(HostValue::String(value))
    }

    fn call(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        // V8CSSStyleDeclaration's named/indexed property callbacks are bound
        // straight to their CSSStyleDeclaration implementation
        // (css_style_declaration.cc:173-243 AnonymousNamedGetter/Setter); no
        // other host operation can claim these members, so they bypass the
        // generic operation lookup below.
        // V8Storage's named property callbacks (storage_area.cc:129-175).
        if window_store::STORAGE_NAMED_MEMBERS.contains(&member) {
            return self
                .window_store
                .StorageNamedProperty(receiver, member, arguments);
        }
        // V8DOMStringMap's named property callbacks
        // (dataset_dom_string_map.cc:153-203).
        if dataset::DATASET_NAMED_MEMBERS.contains(&member) {
            return self.CallDataset(receiver, member, arguments);
        }
        if matches!(
            member,
            "__cssStyleNamedGet"
                | "__cssStyleNamedSet"
                | "__cssStyleNamedQuery"
                | "__cssStyleLength"
                | "__cssStyleItem"
        ) {
            return self.CallCSSStyleDeclaration(receiver, member, arguments);
        }
        // Operations of the generated CSS interfaces (`css_wrappers`).
        if let Some(result) = self.DispatchCSS(receiver, IDLOperation::Call, member, arguments) {
            return result;
        }
        // Operations of the generated EventTarget and Event-family
        // interfaces (`webapi_events::bindings`).
        if let Some(result) =
            self.DispatchEventsMember(receiver, IDLOperation::Call, member, arguments)
        {
            return result;
        }
        if matches!(
            member,
            "querySelector" | "querySelectorAll" | "matches" | "closest"
        ) {
            if let Err(error) = interaction::default_actions_unit::form_validation::RefreshControlValidity(
                &self.document,
                &self.form_validation_state,
            ) {
                return Self::type_error(&format!("Form validation service required: {error:?}"));
            }
        }
        // HTMLElement.attachInternals and the generated ElementInternals /
        // CustomStateSet operations (`element_internals`).
        if member == "attachInternals" {
            return self.AttachInternals(receiver);
        }
        if let Some(result) =
            self.DispatchElementInternalsMember(receiver, IDLOperation::Call, member, arguments)
        {
            return result;
        }
        // Constraint validation (Blink core/html/forms; `webapi_html`).
        if webapi_html::form_validation::IsFormValidationMember(member) {
            let emit = self.emit_mutation.clone();
            return webapi_html::form_validation::CallFormValidation(
                &self.document,
                &self.form_validation_state,
                &mut |mutation| (emit.borrow_mut())(mutation),
                receiver,
                member,
                arguments,
            );
        }
        if self.webgl_contexts.Contains(receiver) {
            // The generated WebGLRenderingContextBase members
            // (modules/webgl), then the host-answered ones; draw calls mark
            // the canvas dirty through the Page handler.
            if let Some(result) = webapi_webgl::bindings::Dispatch(
                &self.webgl_contexts,
                receiver,
                IDLOperation::Call,
                member,
                arguments,
                &mut || self.NotifyCanvasDirty(receiver),
            ) {
                return result;
            }
            return webapi_webgl::bindings::CallHostMember(
                &self.webgl_contexts,
                receiver,
                member,
                arguments,
                &mut || self.NotifyCanvasDirty(receiver),
            );
        }
        // Opt-in attribution of read/query work hidden inside JS callbacks.
        // Recording observes this native binding only; it never calls JS.
        enum CallProfile {
            Off,
            All,
            Layout,
        }
        static PROFILE_CALLS: std::sync::OnceLock<CallProfile> = std::sync::OnceLock::new();
        let mode = PROFILE_CALLS.get_or_init(|| {
            match std::env::var("BROWSER_PROFILE_DOM_CALLS").as_deref() {
                Ok("1") => CallProfile::All,
                Ok("layout") => CallProfile::Layout,
                _ => CallProfile::Off,
            }
        });
        let selected = matches!(mode, CallProfile::All)
            || (matches!(mode, CallProfile::Layout)
                && matches!(
                    member,
                    "getClientRects" | "getBoundingClientRect" | "metric" | "scrollOffset"
                        | "computedStyle"
                ));
        let _profile = selected.then(|| {
            let trace = browser_tracing::span("dom", "DOM.Call");
            if browser_tracing::enabled() {
                let name = match (member, arguments) {
                    (
                        "__domAttributeGetter",
                        [_, HostValue::String(interface), HostValue::String(attribute), ..],
                    ) => format!("{interface}.{attribute}"),
                    (
                        "__domAttributeSet",
                        [HostValue::String(interface), HostValue::String(attribute), ..],
                    ) => format!("{interface}.{attribute}"),
                    (
                        "metric" | "computedStyle" | "scrollOffset",
                        [HostValue::String(property), ..],
                    ) => format!("{member}.{property}"),
                    _ => member.to_owned(),
                };
                browser_tracing::instant_with_text(
                    "dom",
                    "DOM.CallName",
                    &name,
                    &[("receiver", receiver as f64)],
                );
            }
            trace
        });
        if member == "__domAttributeGetter" {
            return self.AttributeGetter(arguments);
        }
        if matches!(member, "__domHasInterface" | "__domAttributeSet") {
            return self.AttributeCall(receiver, member, arguments);
        }
        if let Some(result) = self.CallViewportScroll(receiver, member, arguments) {
            return result;
        }
        if let Some(result) = self.CallDOMService(receiver, member, arguments) {
            return result;
        }
        if matches!(member, "__eventTargetHandlerGet" | "__eventTargetHandlerSet") {
            if !self.IsEventTargetReceiver(receiver) {
                return Self::type_error("Illegal EventTarget invocation");
            }
            let Some(HostValue::String(kind)) = arguments.first() else {
                return Self::type_error("EventHandler requires an event type");
            };
            if member == "__eventTargetHandlerSet" {
                self.SetEventHandler(receiver, kind, &arguments[1..]);
                // MessagePort::setOnmessage (message_port.h): setting the
                // handler starts the port.
                if kind == "message"
                    && matches!(arguments.get(1), Some(HostValue::JavaScriptFunction(_)))
                {
                    self.window_store.StartMessagePortForHandler(receiver);
                }
                return HostResult::default();
            }
            return self
                .ListenerTarget(receiver)
                .GetAttributeEventListener(kind)
                .and_then(|listener| Listener::From(listener.as_ref()).callback.Resolve())
                .map_or_else(
                    || Self::value(HostValue::Null(JavaScriptNull)),
                    |callback| Self::value(HostValue::JavaScriptFunction(callback)),
                );
        }
        // cpp: webapi/dom_bindings.cc:701-742
        if let Some(state) = self.iterators.borrow_mut().get_mut(&receiver) {
            if member == "@@iterator" {
                return Self::value(HostValue::Object(HostObjectRef { id: receiver }));
            }
            if member == "next" {
                let collections = self.collections.borrow();
                let nodes = self.collection_nodes(&collections[&state.collection]);
                let done = state.done || state.index >= nodes.len();
                state.done = done;
                let value = if done {
                    HostValue::default()
                } else {
                    let id = nodes[state.index];
                    state.index += 1;
                    HostValue::Object(HostObjectRef { id })
                };
                let id = self.allocate_collection_id();
                self.StoreRecord(
                    id,
                    HashMap::from([
                        ("done".into(), HostValue::Boolean(done)),
                        ("value".into(), value),
                    ]),
                );
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            return Self::type_error("unknown iterator method");
        }
        if let Some(collection) = self.collections.borrow().get(&receiver) {
            if member == "@@iterator" {
                let id = self.allocate_collection_id();
                self.host_graph.Iterator(id, receiver);
                self.iterators.borrow_mut().insert(
                    id,
                    CollectionIterator {
                        collection: receiver,
                        index: 0,
                        done: false,
                    },
                );
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            let nodes = self.collection_nodes(collection);
            if member == "item" {
                if let Some(HostValue::Number(index)) = arguments.first() {
                    if *index >= 0.0 && *index < nodes.len() as f64 {
                        return Self::value(HostValue::Object(HostObjectRef {
                            id: nodes[*index as usize],
                        }));
                    }
                }
                return Self::value(HostValue::Null(JavaScriptNull));
            }
            if member == "namedItem" {
                if let Some(HostValue::String(name)) = arguments
                    .first()
                    .filter(|a| matches!(a,HostValue::String(s) if !s.is_empty()))
                {
                    let owner = self.document.borrow();
                    let tree = owner.GetDocument();
                    for &id in nodes.iter() {
                        let node = tree.Node(tree.FindNodeById(id).unwrap());
                        if node.FindAttribute("id").is_some_and(|a| a.value == *name)
                            || node.FindAttribute("name").is_some_and(|a| a.value == *name)
                        {
                            return Self::value(HostValue::Object(HostObjectRef { id }));
                        }
                    }
                }
                return Self::value(HostValue::Null(JavaScriptNull));
            }
            return Self::type_error("unknown collection method");
        }
        // cpp: webapi/dom_bindings.cc:737-759
        if receiver == 0 {
            return match member {
                "hasAttributes"
                | "getAttributeNames"
                | "__validateImportNode"
                | "importNode" => Self::type_error("Illegal invocation"),
                "__idlConstruct" => self.IDLConstruct(arguments),
                // The CSS namespace's operations (webapi_css css.idl), then
                // the geometry interfaces' static fromRect.
                "__idlStatic" => match arguments {
                    [HostValue::String(interface), HostValue::String(member), rest @ ..]
                        if interface == "CSS" =>
                    {
                        webapi_css::css_namespace::DispatchCSS(member, rest)
                            .unwrap_or_else(|| Self::type_error("Illegal invocation"))
                    }
                    [HostValue::String(interface), HostValue::String(member), rest @ ..] => self
                        .ConstructGeometry(interface, IDLOperation::Call, member, rest)
                        .unwrap_or_else(|| Self::type_error("Illegal invocation")),
                    _ => Self::type_error("Illegal invocation"),
                },
                "__domInstall" => {
                    if let [HostValue::String(name), HostValue::JavaScriptValue(value), ..] =
                        arguments
                    {
                        self.prototypes.insert(name.clone(), value.clone());
                        HostResult::default()
                    } else {
                        Self::type_error("prototype registration requires name and object")
                    }
                }
                "__domWrap" => {
                    if let [HostValue::String(name), HostValue::JavaScriptFunction(value), ..] =
                        arguments
                    {
                        self.method_wrappers.insert(name.clone(), value.clone());
                        if name == "__callEventHandler" {
                            self.native_store.BindHandlerWrapper(value);
                        }
                        if name == "__jsonParse" || name == "__jsonStringify" {
                            self.native_store.BindScriptJSON(name, value);
                            if !Rc::ptr_eq(&self.native_store, &self.window_store) {
                                self.window_store.BindScriptJSON(name, value);
                            }
                        }
                        if name == "__fetchRequest" {
                            self.window_store.BindFetchRequestConstructor(value);
                        }
                        if name == "__eventTargetAddListener"
                            || name == "__eventTargetRemoveListener"
                        {
                            self.window_store
                                .BindEventTargetListenerOperation(name, value);
                        }
                        if name == "__deliverMutationObserver" {
                            self.native_mutation_observers.BindScriptDelivery(value);
                        }
                        if name == "__eventState" {
                            *self.services.event_state.borrow_mut() = Some(value.clone());
                        }
                        HostResult::default()
                    } else {
                        Self::type_error("method registration requires name and function")
                    }
                }
                "__domInvoke" => {
                    if let [HostValue::Object(object), HostValue::String(name), rest @ ..] =
                        arguments
                    {
                        self.call(object.id, name, rest)
                    } else {
                        Self::type_error("Illegal invocation")
                    }
                }
                _ => Self::unhandled(),
            };
        }
        // cpp: webapi/dom_bindings.cc:816-823
        // The generated Document's write / writeln (document.idl, DOMString...
        // text): Document::write(isolate, text) concatenates the arguments;
        // writeln appends a newline (document.cc).
        if matches!(member, "write" | "writeln") {
            let is_document = self.node(receiver).is_some_and(|index| {
                self.document.borrow().GetDocument().Node(index).Type() == DOMNodeType::kDocument
            });
            if is_document {
                return webapi_dom::document::DocumentWrite(
                    &self.document,
                    member,
                    arguments,
                    self.write_document.as_deref_mut(),
                );
            }
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            drop(owner);
            // Range::cloneRange (range.cc): a new live Range wrapper.
            if member == "cloneRange" {
                if let Some(result) = self.CloneRange(receiver) {
                    return result;
                }
            }
            // Range::createContextualFragment (a host member: the DOM
            // area's fragment-parsing mutations).
            if member == "createContextualFragment" {
                if let Some(result) = self.CreateContextualFragment(receiver, arguments) {
                    return result;
                }
            }
            // Operations of the generated Range interfaces.
            if let Some(result) =
                self.DispatchGeneratedRange(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            // Operations of the geometry wrappers (toJSON, item).
            if let Some(result) =
                self.DispatchGeneratedGeometry(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            // Operations of the DOMTokenList wrappers.
            if let Some(result) =
                self.DispatchGeneratedTokenList(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            // Operations of the DOM area's other objects (`dom_objects`).
            if let Some(result) =
                self.DispatchDOMObject(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            return Self::type_error("host object no longer exists");
        };
        // Operations of the generated WebIDL interfaces (webidl_codegen).
        if let Some(operation) =
            DispatchGeneratedMember(document, index, receiver, IDLOperation::Call, member, arguments)
        {
            drop(owner);
            return self.RunGenerated(receiver, operation);
        }
        // Document::createRange (bound by the generated Document with the
        // Range wrapper kept here).
        if member == "createRange" && document.Node(index).Type() == DOMNodeType::kDocument {
            drop(owner);
            return self.CreateRange(receiver);
        }
        // DocumentOrShadowRoot::getSelection (document_or_shadow_root.idl, a
        // host member of the generated Document): the document's
        // DOMSelection (TreeScope::GetSelection).
        if member == "getSelection" && document.Node(index).Type() == DOMNodeType::kDocument {
            drop(owner);
            return self.DocumentSelection();
        }
        // Document::createTreeWalker / createNodeIterator (generated host
        // members; `dom_objects`).
        if matches!(member, "createTreeWalker" | "createNodeIterator")
            && document.Node(index).Type() == DOMNodeType::kDocument
        {
            drop(owner);
            return self.CreateTraversal(member, arguments);
        }
        // Node / Element / Document / ShadowRoot setters and methods live in
        // the DOM area; the mutation (if any) goes through the same emitter
        // after the read borrow is released.
        if let Some(operation) =
            webapi_dom::operations::CallNodeOperation(document, index, receiver, member, arguments)
        {
            drop(owner);
            return webapi_dom::operations::Run(&self.emit_mutation, operation);
        }
        let node = document.Node(index);
        match member {
            // Source: element.cc:10091-10131
            "setPointerCapture" | "releasePointerCapture" | "hasPointerCapture" => {
                if node.Type() != DOMNodeType::kElement {
                    return Self::type_error("pointer capture requires an element receiver");
                }
                let Some(HostValue::Number(pointer_id)) = arguments.first() else {
                    return Self::type_error("pointer capture requires a pointer id");
                };
                let Some(handler) = self.pointer_capture.clone() else {
                    return if member == "hasPointerCapture" {
                        Self::value(HostValue::Boolean(false))
                    } else {
                        HostResult::default()
                    };
                };
                let operation = match member {
                    "setPointerCapture" => PointerCaptureOperation::Set,
                    "releasePointerCapture" => PointerCaptureOperation::Release,
                    _ => PointerCaptureOperation::Has,
                };
                let pointer_id = *pointer_id as i32;
                drop(owner);
                match handler(operation, pointer_id, receiver) {
                    Ok(value) => Self::value(HostValue::Boolean(value)),
                    Err(error) => {
                        let (name, message) = match error {
                            interaction::PointerCaptureError::NoActivePointer => (
                                "NotFoundError",
                                "No active pointer with the given id is found.",
                            ),
                            interaction::PointerCaptureError::InvalidState => {
                                ("InvalidStateError", "InvalidStateError")
                            }
                        };
                        Self::value(HostValue::Record(vec![
                            ("exceptionName".into(), HostValue::String(name.into())),
                            ("message".into(), HostValue::String(message.into())),
                        ]))
                    }
                }
            }
            // HTMLCanvasElement.getContext, a host member of the generated
            // interface (width / height are generated natives).
            "getContext" if node.IsHTMLElement("canvas") => {
                // html_canvas_element.cc GetCanvasRenderingContext: the
                // canvas area converts the arguments; the WebGL context
                // factory (modules/webgl) is the webgl area's.
                let request =
                    match webapi_canvas::html_canvas_element::ParseGetContext(arguments) {
                        Ok(request) => request,
                        Err(result) => return result,
                    };
                return self.webgl_contexts.GetContext(
                    receiver,
                    || document.CanvasElementState(index),
                    request.context_id,
                    request.context_type,
                    request.attributes,
                );
            }
            "getTotalLength"
                if node.Type() == DOMNodeType::kElement
                    && node.Namespace() == DOMNamespace::kSVG
                    && node.Name() == "path" =>
            {
                let Some(data) = node
                    .FindAttribute("d")
                    .map(|attribute| attribute.value.as_str())
                else {
                    return Self::value(HostValue::Number(0.0));
                };
                let Some(parsed) = dom::svg_path_parser::ParseSVGPathDefault(data) else {
                    return Self::value(HostValue::Number(0.0));
                };
                // Blink SVGGeometryElement::getTotalLength
                // (core/svg/svg_geometry_element.cc) -> Path::length()
                // (platform/geometry/path.cc): the platform path value
                // service lives in the paint_skia value root.
                let Some(length) = paint_skia::path::PathLength(&parsed.commands) else {
                    return Self::type_error("invalid SVG path geometry");
                };
                Self::value(HostValue::Number(f64::from(length)))
            }
            // The CSS area's hand-written CSSStyleSheet members (Blink
            // core/css); document.styleSheets, adoptedStyleSheets and
            // document.fonts are generated host members (`css_wrappers`).
            // cpp: webapi/dom_bindings.cc:833-869
            member if webapi_css::style_sheet::IsStyleSheetMember(member) => {
                drop(owner);
                // DocumentOrShadowRoot::setAdoptedStyleSheets
                // (tree_scope.cc): each sheet must be constructed
                // (NotAllowedError); the area takes their identities.
                let identities: Vec<HostValue>;
                let arguments = if member == "setAdoptedStyleSheets" {
                    let mut converted = Vec::with_capacity(arguments.len());
                    for sheet in arguments {
                        let key = match sheet {
                            HostValue::Object(sheet) => self.css_wrappers.borrow().Key(sheet.id),
                            _ => None,
                        };
                        match key {
                            Some(CSSWrapperKey::StyleSheet(
                                webapi_css::style_sheet::StyleSheetRef::Constructed(identity),
                            )) => converted.push(HostValue::Number(identity as f64)),
                            _ => {
                                return webapi_bindings::dom_exception::DOMExceptionRecord(
                                    "NotAllowedError",
                                    "Can't adopt non-constructed stylesheets.",
                                )
                            }
                        }
                    }
                    identities = converted;
                    &identities[..]
                } else {
                    arguments
                };
                webapi_css::style_sheet::Call(
                    &self.document,
                    index,
                    member,
                    arguments,
                    self.services.host.invalidate_style.as_mut(),
                    self.services.host.emit_style_sheet.as_mut(),
                )
            }
            "hasFocus" => Self::value(HostValue::Boolean(
                self.services
                    .host
                    .read_document_focus
                    .as_ref()
                    .and_then(|read| read(document.RootHandle().Identity()))
                    .is_some_and(|focus| focus.has_focus),
            )),
            // cpp: webapi/dom_bindings.cc:899-921
            "getStyle" | "setStyle" | "hasStyle" => {
                let Some(HostValue::String(property)) = arguments.first() else {
                    return Self::type_error("style property name is required");
                };
                // CSSStyleDeclaration lives in the CSS area (Blink core/css).
                if member == "hasStyle" {
                    return Self::value(HostValue::Boolean(
                        webapi_css::css_style_declaration::HasNamedProperty(property),
                    ));
                }
                if member == "setStyle" {
                    let Some(HostValue::String(value)) = arguments.get(1) else {
                        return Self::type_error("style value is required");
                    };
                    let priority = match arguments.get(2) {
                        Some(HostValue::String(priority)) => priority.as_str(),
                        _ => "",
                    };
                    drop(owner);
                    return self.SetInlineStyleDeclaration(
                        receiver,
                        InlineStyleProperty::Name(property.as_str()),
                        value,
                        priority,
                    );
                }
                Self::value(HostValue::String(
                    webapi_css::css_style_declaration::GetPropertyValue(
                        document,
                        index,
                        property,
                        self.services.host.cssom_document.as_ref(),
                        &self.cssom_world,
                    ),
                ))
            }
            // cpp: webapi/dom_bindings.cc:922-949
            "querySelectorAll" => {
                let Some(HostValue::String(selector)) = arguments.first() else {
                    return Self::type_error("querySelectorAll requires a selector");
                };
                // SelectorQuery lives in the CSS area (Blink core/css); this
                // branch keeps the static NodeList wrapper.
                let snapshot = match webapi_css::selector_query::QueryAll(
                    &self.selector_service,
                    self.focused_node,
                    document,
                    index,
                    selector,
                ) {
                    Ok(snapshot) => snapshot,
                    Err(error) => return error,
                };
                let id = self.allocate_collection_id();
                let collection = NodeCollection {
                    root: receiver,
                    kind: "snapshot".into(),
                    query: selector.clone(),
                    snapshot,
                    membership_cache: RefCell::new(None),
                };
                self.StoreCollection(id, collection);
                Self::value(HostValue::Object(HostObjectRef { id }))
            }
            "getElementsByTagName" | "getElementsByClassName" => {
                let Some(HostValue::String(query)) = arguments.first() else {
                    return Self::type_error(&format!("{member} requires a string"));
                };
                Self::value(HostValue::Object(self.collection(
                    receiver,
                    if member == "querySelectorAll" {
                        "snapshot"
                    } else {
                        member
                    },
                    query,
                )))
            }
            // Document::getElementsByName: the document's live NameNodeList.
            "getElementsByName" if node.Type() == DOMNodeType::kDocument => {
                let name = match arguments.first() {
                    Some(HostValue::String(name)) => name.clone(),
                    Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
                    _ => return Self::type_error("getElementsByName requires a string"),
                };
                Self::value(HostValue::Object(self.collection(receiver, member, &name)))
            }
            "querySelector" | "matches" | "closest" => webapi_css::selector_query::QueryOne(
                &self.selector_service,
                self.focused_node,
                document,
                index,
                member,
                arguments,
            ),
            // cpp: html_dialog_element.cc:148-224,552-616;
            //      html_element.cc:1927-1935, Show/HidePopoverInternal.
            // The mutation is built by the HTML area (`webapi_html::dialog`);
            // the facade emits it and maps the owner's DOMException.
            "showModal" | "close" | "showPopover" | "hidePopover" => {
                let mutation = match webapi_html::dialog::DialogOrPopoverMutation(
                    node, receiver, member, arguments,
                ) {
                    Ok(mutation) => mutation,
                    Err(error) => return error,
                };
                drop(owner);
                if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    (self.emit_mutation.borrow_mut())(&mutation)
                })) {
                    if let Some(error) = payload.downcast_ref::<dom::error::DOMException>() {
                        return Self::popup_error(error);
                    }
                    std::panic::resume_unwind(payload);
                }
                HostResult::default()
            }
            _ => Self::type_error("host method is not installed"),
        }
    }
}

impl DOMJavaScriptBindings {
    /// The host members of the generated interfaces answered with the
    /// realm's doors: Document.createEvent, document.domain (for the Window
    /// bindings), the animation script's sample, a bound Event's methods
    /// (`webapi_events::realm_events`) and Element.getClientRects /
    /// getBoundingClientRect.
    fn CallDOMService(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        // Document.createEvent (document.idl, a host member of the
        // generated Document).
        if member == "createEvent" && self.IsDocumentNode(receiver) {
            let event_type = match arguments.first() {
                Some(HostValue::String(text)) => text.clone(),
                Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
                _ => String::new(),
            };
            return Some(webapi_events::bindings::CreateEventForDocument(self, &event_type));
        }
        if receiver == 0 && member == "__documentDomainGet" {
            let owner = self.document.borrow();
            let origin = owner.GetDocument().SecurityContext().Origin();
            return Some(Self::value(HostValue::String(origin.Domain())));
        }
        if receiver == 0 && member == "__documentDomainSet" {
            let Some(HostValue::String(domain)) = arguments.first() else {
                return Some(Self::type_error("document.domain requires a string"));
            };
            self.document
                .borrow()
                .GetDocument()
                .SecurityContext()
                .Origin()
                .SetDomainFromDOM(domain.clone());
            return Some(HostResult::default());
        }
        // cpp: webapi/dom_bindings.cc:562-569
        if member == "animationSample" {
            return Some(webapi_css::animation_sample::Sample(
                &self.document,
                receiver,
                arguments,
                self.services.host.sample_animation.as_mut(),
            ));
        }
        if member == "dispatchEvent" {
            // Without an active-runtime continuation, Source rejects dispatch.
            return Some(Self::type_error("Invalid event dispatch"));
        }
        if let Some(result) = webapi_events::realm_events::CallBoundEvent(&*self, receiver, member) {
            return Some(result);
        }
        // Element.getClientRects / getBoundingClientRect (generated host
        // members of Element; `geometry_wrappers`).
        if matches!(member, "getClientRects" | "getBoundingClientRect") {
            if self.node(receiver).is_none() {
                return Some(Self::type_error("Illegal invocation"));
            }
            return self.ElementGeometryCall(receiver, member);
        }
        None
    }
}

impl Drop for DOMJavaScriptBindings {
    fn drop(&mut self) {
        self.native_store.ContextDestroyed();
    }
}

impl JavaScriptHostBindings for DOMJavaScriptBindings {
    fn NativeObject(&self, id: HostObjectId) -> Option<Rc<dyn std::any::Any>> {
        self.native_store.NativeObject(id).or_else(|| {
            self.services
                .events
                .borrow()
                .NativeEvent(id)
                .map(|event| Rc::new(event) as Rc<dyn std::any::Any>)
        })
    }
    fn NativeObjectOwnerIdentity(
        &self,
    ) -> Option<javascript::javascript_runtime::HostObjectOwnerIdentity> {
        Some(javascript::javascript_runtime::HostObjectOwnerIdentity(
            self.document.borrow().GetDocument().RootHandle().Identity(),
        ))
    }
    fn DocumentHostObjectId(&self) -> Option<HostObjectId> {
        let owner = self.document.borrow();
        Some(owner.GetDocument().Node(owner.GetDocument().Root()).Id())
    }
    fn BindTaskAttributionTracker(
        &mut self,
        tracker: Rc<foundation::task_attribution::TaskAttributionTracker>,
    ) {
        if let Some(old) = self.task_attribution_tracker.get() {
            assert!(Rc::ptr_eq(old, &tracker), "same Window/VM task tracker");
        } else {
            assert!(self.task_attribution_tracker.set(tracker).is_ok());
        }
    }
    fn ArgumentPolicy(
        &self,
        receiver: HostObjectId,
        member: &str,
    ) -> javascript::javascript_runtime::HostArgumentPolicy {
        use javascript::javascript_runtime::HostArgumentPolicy as P;
        match member {
            "execCommand" => P::NativeIdentity,
            member if member.starts_with("__trustedTypes") => P::NativeIdentity,
            "__navigationCreateNavigateEvent" => P::NativeIdentity,
            member if member.starts_with("__navigation") => P::Identity,
            "__domInvoke" if receiver == 0 => P::Forwarded {
                receiver: 0,
                member: 1,
                arguments: 2,
            },
            _ => P::Values,
        }
    }
    fn ObjectTraceSource(
        &self,
    ) -> Option<Rc<dyn javascript::javascript_runtime::HostObjectTraceSource>> {
        Some(self.host_graph.clone())
    }

    fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        // A FileList / DataTransferItemList wrapper's indexed reads; its
        // other property reads resolve the generated prototype members.
        if call.operation == HostOperation::kGet {
            let member = if call.symbol == HostSymbol::kNone { call.member } else { "" };
            if let Some(get) = webapi_events::data_transfer::PrepareInputIndexedGet(
                &self.native_store,
                call.receiver,
                member,
            ) {
                return Some(get);
            }
        }
        // Reads never dispatch JS or emit a mutation through this seam. Leave
        // their receiver validation to get(), instead of looking up every DOM
        // Proxy receiver once here and again in the actual property read.
        if call.symbol != HostSymbol::kNone || call.operation == HostOperation::kGet {
            return None;
        }
        // Window.localStorage / sessionStorage (window_local_storage.idl,
        // window_session_storage.idl: host members of the generated Window):
        // the Window store's areas, whose first read creates the
        // named-property wrapper.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                // LocalDOMWindow::history() and the Window's Navigation
                // (window.idl host members): the fetch area's wrappers in
                // the Window store, read with the script invocation.
                if interface == "Window" && member == "history" {
                    return self.native_store.Prepare(0, "__navigationHistoryWindow", &[]);
                }
                if interface == "Window" && member == "navigation" {
                    return self.native_store.Prepare(0, "__navigationWindow", &[]);
                }
                // LocalDOMWindow::customElements: the Window's registry.
                if interface == "Window" && member == "customElements" {
                    return Some(self.PrepareCustomElementsGetter());
                }
                // WindowOrWorkerGlobalScope::trustedTypes
                // (window_or_worker_global_scope_trusted_types.idl): the
                // Window's TrustedTypePolicyFactory (the fetch area's).
                if interface == "Window" && member == "trustedTypes" {
                    let document = {
                        let owner = self.document.borrow();
                        owner.GetDocument().Node(owner.GetDocument().Root()).Id()
                    };
                    return self.native_store.Prepare(document, "__trustedTypesFactory", &[]);
                }
                if interface == "Window" && matches!(member.as_str(), "localStorage" | "sessionStorage") {
                    let owner = self.window_store.clone();
                    let local = member == "localStorage";
                    let prototype = self.prototypes.get("Storage").cloned();
                    return Some(Box::new(move |runtime| owner.StorageWrapper(local, prototype, runtime)));
                }
            }
        }
        // ElementCSSInlineStyle::style (element_css_inline_style.idl, a host
        // member of the generated HTMLElement / SVGElement / MathMLElement):
        // the element's one InlineCSSStyleDeclaration.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: element }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                if member == "style"
                    && matches!(interface.as_str(), "HTMLElement" | "SVGElement" | "MathMLElement")
                {
                    if !self.ImplementsDOMInterface(*element, interface) {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    }
                    return Some(self.PrepareStyleDeclaration(CSSWrapperKey::InlineStyle(*element)));
                }
                // HTMLOrSVGOrMathMLElement::dataset: the element's
                // DOMStringMap (`dataset`).
                if member == "dataset"
                    && matches!(interface.as_str(), "HTMLElement" | "SVGElement" | "MathMLElement")
                {
                    if !self.ImplementsDOMInterface(*element, interface) {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    }
                    return Some(self.PrepareDataset(*element));
                }
            }
        }
        // The generated members on the Window store's wrappers, routed to
        // their areas: Storage, IdleDeadline and the Performance family
        // (webapi_window), the GPU (webapi_webgpu).
        let local = |value: &HostValue| self.LocalHostObject(value);
        let store = &self.window_store;
        if let Some(continuation) = window_members::PrepareStorageMember(store, call, &local)
            .or_else(|| window_members::PrepareIdleDeadlineMember(store, call, &local))
            .or_else(|| window_members::PreparePerformanceMember(store, call, &local))
            .or_else(|| webapi_webgpu::window_gpu::PrepareGPUMember(store, call, &local))
        {
            return Some(continuation);
        }
        // The generated Window's fetch() host member.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domInvoke" {
            if let [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(member), arguments @ ..] =
                call.arguments
            {
                if member == "fetch" {
                    return Some(self.PrepareWindowFetch(arguments));
                }
                // The [HTMLConstructor] of the generated HTML element
                // interfaces (the Web IDL runtime's constructHTMLElement).
                if member == "__htmlConstruct" {
                    return Some(self.PrepareHTMLConstructor(arguments));
                }
                // Window::getComputedStyle (local_dom_window.cc): the
                // element's CSSComputedStyleDeclaration. The generated
                // binding checked the Element argument.
                if member == "getComputedStyle" {
                    // The Element crossed from the realm global host's
                    // namespace (a retained reference of this one).
                    let Some(element) = arguments.first().and_then(|value| self.LocalHostObject(value))
                    else {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    };
                    return Some(self.PrepareStyleDeclaration(CSSWrapperKey::ComputedStyle(element)));
                }
                if member == "matchMedia" {
                    let owner = self.window_store.clone();
                    let arguments = arguments.to_vec();
                    return Some(Box::new(move |_| owner.MatchMedia(&arguments)));
                }
            }
        }
        // WebGLRenderingContextBase getParameter / readPixels (generated
        // host members): typed-array results and the destination view need
        // the realm runtime (`webapi_webgl::bindings::PrepareContextMember`).
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domInvoke" {
            if let [value, HostValue::String(member), rest @ ..] = call.arguments {
                if let Some(id) = self.LocalHostObject(value).filter(|id| self.webgl_contexts.Contains(*id)) {
                    if let Some(continuation) =
                        webapi_webgl::bindings::PrepareContextMember(&self.webgl_contexts, id, member, rest)
                    {
                        return Some(continuation);
                    }
                }
            }
        }
        // HTMLElement.innerText's setter and HTMLOptionsCollection's
        // mutators (`webapi_html::html_element_text`, `options_collection`):
        // several DOM mutations, each applied before the next is computed.
        if let Some(continuation) = self.PrepareHTMLTextAndOptions(call) {
            return Some(continuation);
        }
        // FontFaceSet.ready (a host member: the Document's ready property)
        // and the CSS area's promise-returning operations
        // (CSSStyleSheet.replace, FontFaceSet.load), whose value the area
        // answers and whose promise is ToResolvedPromise in the realm.
        match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver,
                interface: "FontFaceSet",
                member: "ready",
            }) => {
                if let Some(continuation) =
                    self.LocalHostObject(receiver).and_then(|id| self.PrepareFontFaceSetReady(id))
                {
                    return Some(continuation);
                }
            }
            Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
                receiver,
                member: member @ ("replace" | "load"),
                arguments,
            }) => {
                if let Some(id) = self.LocalHostObject(receiver).filter(|id| self.CSSReceiverOf(*id).is_some()) {
                    let mut result = self
                        .DispatchCSS(id, IDLOperation::Call, member, arguments)
                        .unwrap_or_else(Self::unhandled);
                    // The DOMException a member raised is thrown, which the
                    // generated promise wrapper turns into a rejection.
                    if let HostValue::Record(fields) = &result.value {
                        if let [(name_key, name), (message_key, message)] = fields.as_slice() {
                            if name_key == "exceptionName" && message_key == "message" {
                                let thrown =
                                    self.CreateNativeDOMExceptionValues(name.clone(), message.clone());
                                result = HostResult {
                                    thrown: Some(thrown),
                                    ..Default::default()
                                };
                            }
                        }
                    }
                    return Some(Box::new(move |runtime| {
                        webapi_bindings::host_result::ToResolvedPromise(result, runtime)
                    }));
                }
            }
            _ => {}
        }
        // The fetch area's generated members (AbortController, AbortSignal,
        // Trusted Types) run with the script invocation.
        if let Some(continuation) = self.PrepareFetchMember(call) {
            return Some(continuation);
        }
        // The generated Event attributes of a NavigateEvent read its native
        // event's base (the fetch area's `__navigationEventBase`).
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
            receiver,
            interface: "Event",
            member,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if matches!(
                member,
                "type" | "bubbles" | "cancelable" | "composed" | "isTrusted" | "defaultPrevented"
                    | "timeStamp"
            ) {
                if let Some(id) = self.LocalHostObject(receiver) {
                    if self.native_record_classes.borrow().get(&id) == Some(&"NavigateEvent") {
                        return self.native_store.Prepare(
                            id,
                            "__navigationEventBase",
                            &[HostValue::String(member.into())],
                        );
                    }
                }
            }
        }
        // The generated DataTransfer family (webapi_events data_transfer),
        // DataTransfer.setDragImage over the Page's doors.
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
            receiver,
            member: "setDragImage",
            arguments,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if let Some(id) = self.LocalHostObject(receiver) {
                if webapi_events::data_transfer::DataTransferInterfaceOf(&*self.native_store, id)
                    == Some("DataTransfer")
                {
                    let result = self.SetInputDataTransferDragImage(id, arguments);
                    return Some(Box::new(move |_| result));
                }
            }
        }
        if let Some(continuation) = webapi_events::data_transfer::PrepareDataTransferMember(
            &self.native_store,
            call,
            &|value| self.LocalHostObject(value),
        ) {
            return Some(continuation);
        }
        // The generated CustomElementRegistry (webapi_html
        // custom_element_registry.idl).
        if let Some(continuation) = self.PrepareCustomElementRegistryMember(call) {
            return Some(continuation);
        }
        // The generated CloseWatcher (webapi_html close_watcher.idl).
        if let Some(continuation) = webapi_html::close_watcher::PrepareCloseWatcherMember(
            &self.native_store,
            call,
            &|value| self.LocalHostObject(value),
        ) {
            return Some(continuation);
        }
        // The Window's generated History and MediaQueryLists (webapi_window
        // history.idl, media_query_list.idl).
        let local = |value: &HostValue| self.LocalHostObject(value);
        if let Some(continuation) =
            window_members::PrepareHistoryMember(&self.window_store, call, &local).or_else(|| {
                window_members::PrepareMediaQueryListMember(&self.window_store, call, &local)
            })
        {
            return Some(continuation);
        }
        // TreeWalker / NodeIterator traversals run the NodeFilter.
        if let Some(continuation) = self.PrepareTraversalMember(call) {
            return Some(continuation);
        }
        // Ordinary properties are resolved by the JavaScript engine. Do not
        // prepare a native mutation until an installed IDL setter is selected.
        if call.operation == HostOperation::kSet && self.UsesOrdinaryNodeProperties(call.receiver) {
            return None;
        }
        let (id, member) = if call.operation == HostOperation::kCall
            && call.receiver == 0
            && call.member == "__domInvoke"
        {
            if let [HostValue::Object(o), HostValue::String(n), ..] = call.arguments {
                (o.id, n.as_str())
            } else {
                return None;
            }
        } else {
            (call.receiver, call.member)
        };
        // A named CSSStyleDeclaration write (V8CSSStyleDeclaration's
        // NamedPropertySetterCallback -> AnonymousNamedSetter) is none of the
        // special operations below: go straight to its receiver check and
        // mutation scope.
        let named_style_write =
            call.operation == HostOperation::kCall && member == "__cssStyleNamedSet";
        'operations: {
        if named_style_write {
            break 'operations;
        }
        if call.operation == HostOperation::kCall {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            if let Some(continuation) = self.PrepareRangeSelection(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareElementScroll(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareFullscreen(id, member) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareEditorCommand(id, member, arguments) {
                return Some(continuation);
            }
        }
        // HTMLFrameOwnerElement::contentWindow / contentDocument (host
        // members of the generated HTMLIFrameElement). Release the bindings
        // and DOM borrows before lazily initializing the child's
        // LocalWindowProxy (which can execute binding bootstrap).
        let frame_member = match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver: HostValue::Object(object),
                interface: "HTMLIFrameElement",
                member: member @ ("contentWindow" | "contentDocument"),
            }) => Some((object.id, member)),
            _ => None,
        };
        if let Some((id, member)) = frame_member {
            let valid = self.node(id).is_some_and(|index| {
                self.document
                    .borrow()
                    .GetDocument()
                    .Node(index)
                    .IsHTMLElement("iframe")
            });
            if !valid {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let property = if member == "contentWindow" {
                FrameProperty::ContentWindow
            } else {
                FrameProperty::ContentDocument
            };
            let getter = self.services.host.read_frame.clone();
            return Some(Box::new(move |runtime| {
                getter.as_ref().map_or_else(
                    || Self::value(HostValue::Null(JavaScriptNull)),
                    |getter| getter(id, property, runtime),
                )
            }));
        }
        if call.operation == HostOperation::kCall
            && (member.starts_with("__abort")
                || member.starts_with("__navigation")
                || member.starts_with("__trustedTypes")
                || (member.starts_with("__inputDataTransfer")
                    && member != "__inputDataTransferSetDragImage")
                || member == "__eventTargetCreate"
                || member == "__fetchStart")
        {
            let args = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            return self.native_store.Prepare(id, member, args);
        }
        // The generated DOMException constructor (webapi_dom
        // dom_exception.idl): DOMException::Create's native record, with
        // the current VM stack captured on it.
        if id == 0 && call.operation == HostOperation::kCall && member == "__idlConstruct" {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            if let [HostValue::String(interface), rest @ ..] = arguments {
                if interface == "DOMException" {
                    return Some(self.PrepareDOMExceptionConstructor(rest));
                }
            }
        }
        if call.operation == HostOperation::kCall && member == "__domCreateGetter" {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            return Some(Self::PrepareGetter(arguments));
        }
        // This internal getter only reads the tree. Validate its receiver in
        // call(), without a second node lookup or preparing a mutation emitter.
        if call.operation == HostOperation::kCall
            && matches!(
                member,
                "__sibling" | "__domHasInterface" | "__domAttributeGetter"
            )
        {
            return None;
        }
        // cpp: webapi/dom_bindings.cc:634-653
        // Synthetic dispatch can call back into this host. Prepare under the
        // host borrow, then enter Interaction on the active runtime after it
        // has been released (including Window's delegating host borrow).
        if call.operation == HostOperation::kCall && member == "dispatchEvent" {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            // The generated EventTarget.dispatchEvent passes the checked
            // Event alone (`webapi_events::bindings`).
            if let [event] = arguments {
                return Some(webapi_events::realm_events::PrepareGeneratedDispatch(&*self, id, event));
            }
            return Some(webapi_events::realm_events::PrepareSyntheticDispatch(&*self, id, arguments));
        }
        }
        // ElementInternals.checkValidity / reportValidity validate the
        // form-associated target element (element_internals.cc) through
        // the same FormValidationHandler continuation as a listed element.
        let internals_target = if call.operation == HostOperation::kCall
            && matches!(member, "checkValidity" | "reportValidity")
        {
            self.InternalsTarget(id)
        } else {
            None
        };
        if let Some(target) = internals_target {
            if let Err(error) =
                webapi_html::element_internals::RequireFormAssociated(&self.document, target)
            {
                return Some(Box::new(move |_| webapi_dom::dom_exception::ThrowDOMException(&error)));
            }
        }
        let id = internals_target.unwrap_or(id);
        // Preserve call routing: collections/bound events/invalid objects must
        // go through Invoke; source Node(receiver) precedes focus/blur.
        // cpp: webapi/dom_bindings.cc:773-774
        if self.node(id).is_none() {
            return None;
        }
        // Attribute writes only need the two-phase continuation when applying
        // the mutation can reenter JavaScript. Blink similarly skips mutation
        // observer record delivery when no observer has attribute interest.
        // Keep image request attributes on the scoped path because a cached
        // resource may synchronously dispatch its completion event.
        if call.operation == HostOperation::kCall
            && matches!(member, "setAttribute" | "removeAttribute")
            && !self
                .document
                .borrow()
                .GetDocument()
                .HasMutationObserversOfType(dom::mutation_observers::MutationType::Attributes)
            && !self
                .document
                .borrow()
                .GetDocument()
                .HasCustomElementDefinitions()
        {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            let resource_request = arguments.first().is_some_and(|value| {
                matches!(value, HostValue::String(name) if matches!(name.to_ascii_lowercase().as_str(), "src" | "srcset" | "sizes" | "referrerpolicy"))
            });
            if !resource_request {
                return None;
            }
        }
        // cpp: webapi/dom_bindings.cc:818-821
        // Copy callback out of bindings
        //
        // caller executes only after host/window/DOM borrows are released.
        if call.operation == HostOperation::kCall && matches!(member, "focus" | "blur") {
            let handler = self.change_focus.clone();
            let focus = member == "focus";
            return Some(Box::new(move |runtime| {
                if let Some(handler) = handler {
                    handler(id, focus, runtime);
                }
                HostResult::default()
            }));
        }
        // HTMLElement::click (a host member of the generated HTMLElement):
        // the Page's simulated click from script.
        if call.operation == HostOperation::kCall && member == "click" {
            if !self.ImplementsDOMInterface(id, "HTMLElement") {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let handler = self.simulated_click.clone();
            return Some(Box::new(move |runtime| {
                if let Some(handler) = handler {
                    handler(id, runtime);
                }
                HostResult::default()
            }));
        }
        if call.operation == HostOperation::kCall
            && matches!(member, "checkValidity" | "reportValidity")
        {
            if !webapi_html::form_validation::IsValidationTarget(&self.document, id) {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let handler = self.services.host.validate_form.clone();
            let report = member == "reportValidity";
            return Some(Box::new(move |runtime| match handler {
                Some(handler) => match handler(id, report, runtime) {
                    Ok(value) => Self::value(HostValue::Boolean(value)),
                    Err(error) => {
                        Self::type_error(&format!("Form validation service required: {error:?}"))
                    }
                },
                None => Self::type_error("Native validation dispatcher required"),
            }));
        }
        if call.operation == HostOperation::kCall && matches!(member, "submit" | "requestSubmit") {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            let submitter = arguments.first().and_then(|value| {
                if let HostValue::Object(object) = value {
                    Some(object.id)
                } else {
                    None
                }
            });
            // HTMLFormElement::requestSubmit's submitter checks
            // (html_form_element.cc).
            if member == "requestSubmit" {
                let checked = {
                    let owner = self.document.borrow();
                    webapi_html::form_controls::CheckSubmitter(owner.GetDocument(), id, submitter)
                };
                if let Err(error) = checked {
                    return Some(Box::new(move |_| error));
                }
            }
            let handler = self.services.host.submit_form.clone();
            let dispatch_event = member == "requestSubmit";
            return Some(Box::new(move |runtime| {
                if let Some(handler) = handler {
                    handler(id, submitter, dispatch_event, runtime);
                }
                HostResult::default()
            }));
        }
        let custom_elements_active = self
            .document
            .borrow()
            .GetDocument()
            .HasCustomElementDefinitions();
        // CEReactions is an attribute of the selected IDL accessor, not of the
        // general host setter bridge (checked/indeterminate/data have no scope).
        let has_reaction_scope = member != "__domAttributeSet" || {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            matches!(arguments.get(3), Some(HostValue::Boolean(true)))
        };
        let reactions = (custom_elements_active && has_reaction_scope)
            .then(|| self.CustomElementReactionInvoker());
        let custom_elements = self.window_store.CustomElementRegistry();
        let emitter = match self.scoped_emit_mutation.clone() {
            Some(emitter) => emitter,
            None if reactions.is_some() => {
                let emitter = self.emit_mutation.clone();
                Rc::new(
                    move |mutation: &DOMMutation, _: &mut dyn JavaScriptHostRuntime| {
                        (emitter.borrow_mut())(mutation);
                        Ok(())
                    },
                )
            }
            None => return None,
        };
        let emits = match call.operation {
            HostOperation::kSet => matches!(
                member,
                "checked"
                    | "files"
                    | "textContent"
                    | "data"
                    | "nodeValue"
                    | "innerHTML"
                    | "value"
                    | "id"
                    | "className"
            ),
            HostOperation::kCall => matches!(
                member,
                "__domAttributeSet"
                    | "createHTMLDocument"
                    | "cloneNode"
                    | "importNode"
                    | "createElement"
                    | "createElementNS"
                    | "createTextNode"
                    | "createComment"
                    | "createDocumentFragment"
                    | "attachShadow"
                    | "appendChild"
                    | "insertBefore"
                    | "removeChild"
                    | "replaceChild"
                    | "append"
                    | "prepend"
                    | "replaceChildren"
                    | "before"
                    | "after"
                    | "replaceWith"
                    | "normalize"
                    | "remove"
                    | "toggleAttribute"
                    | "removeAttributeNS"
                    | "appendData"
                    | "insertData"
                    | "deleteData"
                    | "replaceData"
                    | "setStyle"
                    | "__cssStyleNamedSet"
                    | "__datasetSet"
                    | "__datasetDelete"
                    | "setAttribute"
                    | "setAttributeNS"
                    | "removeAttribute"
                    | "togglePopover"
                    | "assign"
                    | "showModal"
                    | "close"
                    | "showPopover"
                    | "hidePopover"
                    | "requestFullscreen"
                    | "exitFullscreen"
            ),
            _ => false,
        };
        if !emits {
            return None;
        }
        // Each of these source Set/Call branches checks arguments, constructs
        // one mutation, emits it, then returns a value independent of the DOM.
        // Reuse that exact argument/return-value logic; no tree mutation or
        // connected-subtree preparation occurs under the bindings borrow.
        let original = std::mem::replace(
            &mut self.emit_mutation,
            self.capturing_emit_mutation.clone(),
        );
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.Invoke(call)));
        self.emit_mutation = original;
        // Empty the reused slot before any unwind resumes.
        let mutation = self.captured_mutation.borrow_mut().take();
        let result = result.unwrap_or_else(|error| std::panic::resume_unwind(error));
        let catches_errors = matches!(
            member,
            "attachShadow"
                | "appendChild"
                | "insertBefore"
                | "removeChild"
                | "replaceChild"
                | "append"
                | "prepend"
                | "replaceChildren"
                | "before"
                | "after"
                | "replaceWith"
                | "normalize"
                | "remove"
                | "requestFullscreen"
                | "exitFullscreen"
                | "showModal"
                | "close"
                | "showPopover"
                | "hidePopover"
                | "togglePopover"
        );
        let popup_method = matches!(
            member,
            "showModal" | "close" | "showPopover" | "hidePopover" | "togglePopover"
        );
        let document = self.document.clone();
        let member_name = member.to_owned();
        Some(Box::new(move |runtime| {
            if reactions.is_some() {
                document
                    .borrow_mut()
                    .GetDocumentMut()
                    .PushCustomElementReactionScope();
            }
            let mut outcome = result;
            // Document::CreateElementForBinding with a definition and the
            // synchronous custom elements flag unset: the new element's
            // upgrade reaction (custom_element_definition.cc:200-208), which
            // this [CEReactions] scope invokes before createElement returns.
            let created = matches!(member_name.as_str(), "createElement" | "createElementNS")
                .then(|| mutation.as_ref().map(|mutation| mutation.child_node_id))
                .flatten();
            if let Some(mutation) = mutation {
                // Attribution of the binding -> Page mutation route (popup
                // routing, Page.ApplyDOMMutation, lifecycle drains).
                let mut emit_trace = browser_tracing::span("dom", "DOM.ScriptMutation");
                emit_trace.set("mutation_type", mutation.mutation_type as u8 as f64);
                let emitted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    emitter(&mutation, runtime)
                }));
                drop(emit_trace);
                match emitted {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) if catches_errors => {
                        outcome = if popup_method {
                            Self::popup_error(&error)
                        } else {
                            Self::type_error(error.message)
                        };
                    }
                    Ok(Err(error)) => std::panic::panic_any(error),
                    Err(error) if catches_errors => {
                        if let Some(error) = error.downcast_ref::<std::io::Error>() {
                            outcome = Self::type_error(&error.to_string());
                        } else {
                            std::panic::resume_unwind(error);
                        }
                    }
                    Err(error) => std::panic::resume_unwind(error),
                }
            }
            dom::attribute_lifecycle::DrainAttributeLifecycle(&document);
            if let Some(invoke) = reactions {
                if let Some(created) = created {
                    let mut owner = document.borrow_mut();
                    let d = owner.GetDocumentMut();
                    if let Some(index) = d.FindNodeById(created) {
                        d.EnqueueCustomElementUpgradeSubtree(index);
                    }
                }
                invoke(runtime);
                // The upgraded element's wrapper is createElement's answer
                // (its constructor's expandos and prototype live on it).
                if let Some(wrapper) = created.and_then(|id| custom_elements.TakeConstructed(id)) {
                    if outcome.thrown.is_none() && outcome.exception.is_none() {
                        outcome.value = wrapper;
                    }
                }
                let popped = document
                    .borrow_mut()
                    .GetDocumentMut()
                    .PopCustomElementReactionScope();
                assert!(popped, "CEReactions scope must be drained before pop");
            }
            outcome
        }))
    }
    // cpp: webapi/dom_bindings.cc:243-264
    fn GlobalNames(&self) -> Vec<String> {
        GLOBAL_NAMES.iter().map(|name| (*name).into()).collect()
    }

    fn InvokeWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        struct WorldScope {
            slot: Rc<RefCell<Option<Rc<style::ProductionCSSDOMWrapperWorld>>>>,
            previous: Option<Rc<style::ProductionCSSDOMWrapperWorld>>,
        }
        impl Drop for WorldScope {
            fn drop(&mut self) {
                *self.slot.borrow_mut() = self.previous.take();
            }
        }
        struct CallbackScope {
            slot: Rc<RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>>,
            previous: Option<javascript::javascript_runtime::JavaScriptCallbackContext>,
        }
        impl Drop for CallbackScope {
            fn drop(&mut self) {
                *self.slot.borrow_mut() = self.previous.take();
            }
        }
        let callback_context = runtime.CallbackContext();
        let world_id = callback_context.WorldId();
        let slot = self.callback_context.clone();
        let previous = slot.borrow_mut().replace(callback_context);
        let _callback_scope = CallbackScope { slot, previous };
        let slot = self.cssom_world.clone();
        // This binding is installed only for the actual main-world ScriptState;
        // no isolated-world constructor is admitted by BindRuntime.
        let identity = runtime.RealmIdentity();
        let world = match &self.cssom_world_value {
            Some(world) if world.identity == identity && world.world_id == world_id => {
                world.clone()
            }
            _ => {
                let world = Rc::new(style::ProductionCSSDOMWrapperWorld { identity, world_id });
                self.cssom_world_value = Some(world.clone());
                world
            }
        };
        let previous = slot.borrow_mut().replace(world);
        let _scope = WorldScope { slot, previous };
        self.Invoke(call)
    }
    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
        if self.DocumentHostObjectId() == Some(call.receiver)
            && call.operation == HostOperation::kGet
            && matches!(
                call.member,
                "URL" | "documentURI" | "domain" | "location" | "cookie"
            )
        {
            // An old Document remains in its original namespace after the
            // Window's current Document changes. Its URL and detached-Window
            // state must not be read from the new Window's equal native id.
            return self.get(call.receiver, call.member);
        }
        // Blink installs regular IDL attributes/methods on interface prototypes.
        // The wrapper's existing Reflect path must select the own/inherited
        // descriptor and carry the actual ECMAScript receiver. Only genuine
        // exotic records, collections, bound events and globals use projection.
        if matches!(call.operation, HostOperation::kGet | HostOperation::kSet)
            && (self.UsesOrdinaryNodeProperties(call.receiver))
        {
            return Self::unhandled();
        }
        if call.symbol != HostSymbol::kNone {
            if call.operation == HostOperation::kGet
                && call.symbol == HostSymbol::kIterator
                && (self.collections.borrow().contains_key(&call.receiver)
                    || self.iterators.borrow().contains_key(&call.receiver))
            {
                return Self::value(HostValue::Method(HostMethodRef {
                    receiver: call.receiver,
                    name: "@@iterator".into(),
                }));
            }
            return Self::unhandled();
        }
        // CSSRuleList's host property path (its indexed getter); a CSS
        // wrapper takes no host-intercepted writes.
        if matches!(call.operation, HostOperation::kGet | HostOperation::kSet)
            && self.css_wrappers.borrow().Key(call.receiver).is_some()
        {
            return if call.operation == HostOperation::kGet {
                self.CSSPropertyGet(call.receiver, call.member)
            } else {
                Self::unhandled()
            };
        }
        match call.operation {
            HostOperation::kGet => {
                // A bound Event's members: the generated events-area
                // attributes first, then the wrapper's dispatch state.
                if self.services.IsEvent(call.receiver) {
                    if let Some(result) = self.DispatchEventsMember(
                        call.receiver,
                        IDLOperation::Get,
                        call.member,
                        &[],
                    ) {
                        return result;
                    }
                }
                self.get(call.receiver, call.member)
            }
            HostOperation::kSet => self.set(call.receiver, call.member, call.arguments),
            HostOperation::kCall => self.call(call.receiver, call.member, call.arguments),
            HostOperation::kConstruct => Self::type_error("DOM constructors are not installed yet"),
        }
    }

    fn UsesOrdinaryProperties(&self, id: HostObjectId) -> bool {
        if self.DocumentHostObjectId() == Some(id) {
            return false;
        }
        // Blink's ordinary IDL Node/Element wrappers use their installed
        // prototype descriptors. Collections and other exotic records still
        // require host property interception.
        (self.native_record_classes.borrow().contains_key(&id)
            && !self.native_store.IsInputIndexedObject(id)
            && !self.IsGeometryList(id)
            && !self.IsTokenList(id)
            && !self.IsNamedNodeMap(id))
            || self.webgl_contexts.WrapperInterfaceName(id).is_some()
            || self.UsesOrdinaryNodeProperties(id)
            || self.css_wrappers.borrow().UsesOrdinaryProperties(id)
    }

    fn PrototypeFor(&mut self, id: HostObjectId) -> HostResult {
        let css_interface = self.css_wrappers.borrow().InterfaceName(id);
        if let Some(name) = css_interface {
            return self
                .prototypes
                .get(name)
                .cloned()
                .map_or_else(Self::unhandled, |value| {
                    Self::value(HostValue::JavaScriptValue(value))
                });
        }
        if let Some(name) = self.services.EventInterfaceName(id) {
            // Interaction has no native CustomEvent: the wrapper with a
            // detail_ is one (custom_event.h InterfaceName).
            let name = if self.services.events.borrow().CustomEventDetail(id).is_some() {
                "CustomEvent".to_owned()
            } else {
                name
            };
            return self
                .prototypes
                .get(&name)
                .cloned()
                .map_or_else(Self::unhandled, |value| {
                    Self::value(HostValue::JavaScriptValue(value))
                });
        }
        if let Some(name) = self.native_record_classes.borrow().get(&id) {
            return self
                .prototypes
                .get(*name)
                .cloned()
                .map_or_else(Self::unhandled, |value| {
                    Self::value(HostValue::JavaScriptValue(value))
                });
        }
        if let Some(prototype) = self.webgl_contexts.WrapperInterfaceName(id) {
            return self
                .prototypes
                .get(prototype)
                .cloned()
                .map_or_else(Self::unhandled, |value| {
                    Self::value(HostValue::JavaScriptValue(value))
                });
        }
        if let Some(collection) = self.collections.borrow().get(&id) {
            let name = CollectionInterfaceName(&collection.kind);
            return self
                .prototypes
                .get(name)
                .cloned()
                .map_or_else(Self::unhandled, |value| {
                    Self::value(HostValue::JavaScriptValue(value))
                });
        }
        // cpp: webapi/dom_bindings.cc:1043-1094
        let document = self.document.borrow();
        let document = document.GetDocument();
        let Some(index) = document.FindNodeById(id) else {
            return Self::unhandled();
        };
        let node = document.Node(index);
        let prototype = match node.Type() {
            DOMNodeType::kDocument => "Document",
            DOMNodeType::kElement => match node.Namespace() {
                DOMNamespace::kHTML => match node.Name() {
                    "input" => "HTMLInputElement",
                    "textarea" => "HTMLTextAreaElement",
                    "button" => "HTMLButtonElement",
                    "form" => "HTMLFormElement",
                    "select" => "HTMLSelectElement",
                    "option" => "HTMLOptionElement",
                    "label" => "HTMLLabelElement",
                    "details" => "HTMLDetailsElement",
                    "pre" | "listing" | "xmp" => "HTMLPreElement",
                    "dialog" => "HTMLDialogElement",
                    "script" => "HTMLScriptElement",
                    "style" => "HTMLStyleElement",
                    "link" => "HTMLLinkElement",
                    "meta" => "HTMLMetaElement",
                    "iframe" => "HTMLIFrameElement",
                    "img" => "HTMLImageElement",
                    "canvas" => "HTMLCanvasElement",
                    "template" => "HTMLTemplateElement",
                    "slot" => "HTMLSlotElement",
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "HTMLHeadingElement",
                    "div" => "HTMLDivElement",
                    "li" => "HTMLLIElement",
                    "a" => "HTMLAnchorElement",
                    "video" => "HTMLVideoElement",
                    "audio" => "HTMLAudioElement",
                    // Group 7b (html_tag_names.json5 interfaceName).
                    "area" => "HTMLAreaElement",
                    "base" => "HTMLBaseElement",
                    "body" => "HTMLBodyElement",
                    "br" => "HTMLBRElement",
                    "data" => "HTMLDataElement",
                    "datalist" => "HTMLDataListElement",
                    "dl" => "HTMLDListElement",
                    "embed" => "HTMLEmbedElement",
                    "fieldset" => "HTMLFieldSetElement",
                    "font" => "HTMLFontElement",
                    "head" => "HTMLHeadElement",
                    "hr" => "HTMLHRElement",
                    "html" => "HTMLHtmlElement",
                    "legend" => "HTMLLegendElement",
                    "map" => "HTMLMapElement",
                    "menu" => "HTMLMenuElement",
                    "meter" => "HTMLMeterElement",
                    "ins" | "del" => "HTMLModElement",
                    "object" => "HTMLObjectElement",
                    "ol" => "HTMLOListElement",
                    "optgroup" => "HTMLOptGroupElement",
                    "output" => "HTMLOutputElement",
                    "p" => "HTMLParagraphElement",
                    "param" => "HTMLParamElement",
                    "picture" => "HTMLPictureElement",
                    "progress" => "HTMLProgressElement",
                    "q" | "blockquote" => "HTMLQuoteElement",
                    "source" => "HTMLSourceElement",
                    "span" => "HTMLSpanElement",
                    "table" => "HTMLTableElement",
                    "caption" => "HTMLTableCaptionElement",
                    "col" | "colgroup" => "HTMLTableColElement",
                    "thead" | "tbody" | "tfoot" => "HTMLTableSectionElement",
                    "tr" => "HTMLTableRowElement",
                    "td" | "th" => "HTMLTableCellElement",
                    "time" => "HTMLTimeElement",
                    "title" => "HTMLTitleElement",
                    "track" => "HTMLTrackElement",
                    "ul" => "HTMLUListElement",
                    _ => "HTMLElement",
                },
                DOMNamespace::kSVG => match node.Name() {
                    "path" => "SVGPathElement",
                    _ => "SVGElement",
                },
                DOMNamespace::kMathML => "MathMLElement",
                DOMNamespace::kNone => "Element",
            },
            DOMNodeType::kText if node.IsCDATASection() => "CDATASection",
            DOMNodeType::kText => "Text",
            DOMNodeType::kComment => "Comment",
            DOMNodeType::kProcessingInstruction => "ProcessingInstruction",
            DOMNodeType::kDocumentFragment if document.ShadowHost(index).is_some() => "ShadowRoot",
            DOMNodeType::kDocumentFragment => "DocumentFragment",
            _ => "Node",
        };
        self.prototypes
            .get(prototype)
            .cloned()
            .map_or_else(Self::unhandled, |value| {
                Self::value(HostValue::JavaScriptValue(value))
            })
    }
}

/// The realm's WebIDL registry: every area's generated interface entries
/// (crates/webapi/webidl_codegen; Blink's WrapperTypeInfo table).
fn GeneratedInterfaces() -> &'static IDLRegistry {
    &GeneratedBindings().registry
}

/// The area whose bindings implement a registered interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IDLArea {
    Events,
    Dom,
    Html,
    Css,
    /// AbortController / AbortSignal and Trusted Types (`fetch_bindings`).
    Fetch,
    /// HTMLCanvasElement (`webapi_canvas`), a node area.
    Canvas,
    /// The WebGL contexts and objects (`webapi_webgl`), wrappers of the
    /// realm's WebGL context table; never a node area.
    WebGL,
}

impl IDLArea {
    /// Inheritance between areas for node receivers: every html interface
    /// extends HTMLElement (hand-written, unregistered), which extends the
    /// dom area's Element. The events area's EventTarget is reached
    /// through registered inheritance (Node : EventTarget) and answered by
    /// `DispatchEventsMember`.
    fn Rank(self) -> u8 {
        match self {
            IDLArea::Dom => 1,
            IDLArea::Html | IDLArea::Canvas => 2,
            IDLArea::Css | IDLArea::Events | IDLArea::Fetch | IDLArea::WebGL => 0,
        }
    }
}

pub(crate) struct GeneratedBindingTable {
    pub(crate) registry: IDLRegistry,
    areas: HashMap<&'static str, IDLArea>,
}

impl GeneratedBindingTable {
    pub(crate) fn Area(&self, interface: &str) -> Option<IDLArea> {
        self.areas.get(interface).copied()
    }
}

pub(crate) fn GeneratedBindings() -> &'static GeneratedBindingTable {
    static TABLE: std::sync::OnceLock<GeneratedBindingTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = GeneratedBindingTable {
            registry: IDLRegistry::default(),
            areas: HashMap::new(),
        };
        for (area, entries) in [
            (IDLArea::Events, webapi_events::bindings::INTERFACES),
            (IDLArea::Dom, webapi_dom::bindings::INTERFACES),
            (IDLArea::Html, webapi_html::bindings::INTERFACES),
            (IDLArea::Css, webapi_css::bindings::INTERFACES),
            (IDLArea::Fetch, webapi_fetch::bindings::INTERFACES),
            (IDLArea::Canvas, webapi_canvas::bindings::INTERFACES),
            (IDLArea::WebGL, webapi_webgl::bindings::INTERFACES),
        ] {
            table.registry.Register(entries);
            for entry in entries {
                table.areas.insert(entry.name, area);
            }
        }
        table
    })
}

/// Whether node `index` implements the registered interface `interface`
/// (the area's own receiver check).
pub(crate) fn NodeImplements(interface: &str, document: &dom::Document, index: usize) -> bool {
    match GeneratedBindings().Area(interface) {
        Some(IDLArea::Dom) => webapi_dom::bindings::Implements(interface, document, index),
        Some(IDLArea::Html) => webapi_html::bindings::Implements(interface, document, index),
        // Event-family members of a node (EventTarget) are the events
        // area's (`DispatchEventsMember`), not a node area's.
        Some(IDLArea::Canvas) => webapi_canvas::bindings::Implements(interface, document, index),
        Some(IDLArea::Css)
        | Some(IDLArea::Events)
        | Some(IDLArea::Fetch)
        | Some(IDLArea::WebGL)
        | None => false,
    }
}

/// A generated member's answer for a node receiver, run by
/// `DOMJavaScriptBindings::RunGenerated` once the document borrow is
/// released.
pub(crate) enum GeneratedOperation {
    Dom(webapi_dom::operations::DOMOperation),
    Html(webapi_html::bindings::HTMLOperation),
    Canvas(webapi_canvas::bindings::CanvasOperation),
}

/// Dispatch `member` of node `index` through the most derived generated
/// interface that declares it and that the node implements (Blink installs
/// a member once, on its declaring interface's prototype), with that
/// interface's area. `None` leaves the member to the hand-written dispatch.
fn DispatchGeneratedMember(
    document: &dom::Document,
    index: usize,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<GeneratedOperation> {
    let table = GeneratedBindings();
    let registry = &table.registry;
    let rank = |name: &str| table.Area(name).map_or(0, IDLArea::Rank);
    let mut selected: Option<&IDLInterfaceEntry> = None;
    for &entry in registry.Declaring(member) {
        if !NodeImplements(entry.name, document, index) {
            continue;
        }
        let derived = |current: &IDLInterfaceEntry| {
            registry.Inherits(entry.name, current.name) || rank(entry.name) > rank(current.name)
        };
        if selected.map_or(true, derived) {
            selected = Some(entry);
        }
    }
    let selected = selected?.name;
    match table.Area(selected)? {
        IDLArea::Dom => webapi_dom::bindings::Dispatch(
            selected, document, index, receiver, operation, member, arguments,
        )
        .map(GeneratedOperation::Dom),
        IDLArea::Html => webapi_html::bindings::Dispatch(
            selected, document, index, receiver, operation, member, arguments,
        )
        .map(GeneratedOperation::Html),
        IDLArea::Canvas => webapi_canvas::bindings::Dispatch(
            selected, document, index, receiver, operation, member, arguments,
        )
        .map(GeneratedOperation::Canvas),
        IDLArea::Css | IDLArea::Events | IDLArea::Fetch | IDLArea::WebGL => None,
    }
}

impl DOMJavaScriptBindings {
    /// Finish a generated member of a node receiver after the document
    /// borrow is released: emit its mutation, run its deferred validity
    /// work, return its result.
    fn RunGenerated(&self, receiver: HostObjectId, operation: GeneratedOperation) -> HostResult {
        use webapi_html::bindings::HTMLOperation;
        match operation {
            GeneratedOperation::Dom(operation) => {
                webapi_dom::operations::Run(&self.emit_mutation, operation)
            }
            GeneratedOperation::Html(HTMLOperation::Done(result)) => result,
            GeneratedOperation::Canvas(webapi_canvas::bindings::CanvasOperation::Done(result)) => {
                result
            }
            // HTMLCanvasElement::setWidth / setHeight: the content
            // attribute mutation.
            GeneratedOperation::Canvas(webapi_canvas::bindings::CanvasOperation::Mutate {
                mutation,
                result,
            }) => {
                (self.emit_mutation.borrow_mut())(&mutation);
                result
            }
            // A dialog / popover algorithm's DOMException becomes the
            // script exception (`popup_error`).
            GeneratedOperation::Html(HTMLOperation::Mutate {
                mutation,
                result,
                popup_exceptions,
            }) => webapi_dom::operations::Run(
                &self.emit_mutation,
                webapi_dom::operations::DOMOperation::Mutate {
                    mutation,
                    result,
                    trace: true,
                    catch_dom_exception: popup_exceptions,
                },
            ),
            // Image() / Audio(): the new element and its attributes.
            GeneratedOperation::Html(HTMLOperation::MutateAll { mutations, result }) => {
                for mutation in &mutations {
                    (self.emit_mutation.borrow_mut())(mutation);
                }
                result
            }
            // TextControlElement selection through Interaction's retained
            // selection owner (the Page's TextControlSelectionHost door).
            GeneratedOperation::Html(HTMLOperation::TextSelection(request)) => {
                let host = self.services.host.text_control_selection.clone();
                webapi_html::text_control_selection::Run(
                    request,
                    receiver,
                    &|id| host.as_ref().and_then(|host| (host.read)(id)),
                    &|id, start, end, backward| {
                        host.as_ref()
                            .is_some_and(|host| (host.write)(id, start, end, backward))
                    },
                )
            }
            GeneratedOperation::Html(HTMLOperation::FormValidation { member, arguments }) => {
                let emit = self.emit_mutation.clone();
                webapi_html::form_validation::CallFormValidation(
                    &self.document,
                    &self.form_validation_state,
                    &mut |mutation| (emit.borrow_mut())(mutation),
                    receiver,
                    member,
                    &arguments,
                )
            }
            // checkValidity / reportValidity run the FormValidationHandler
            // door from `PrepareInvocation`, which needs the runtime; a
            // direct host call has none.
            GeneratedOperation::Html(HTMLOperation::CheckValidity { .. }) => {
                Self::type_error("Native validation dispatcher required")
            }
        }
    }
}

impl DOMJavaScriptBindings {
    /// The constructor of a generated interface (`new Text(data)`), called
    /// by its generated interface object with the converted arguments.
    /// [CallWith=Document]: the window's document creates the object.
    fn IDLConstruct(&mut self, arguments: &[HostValue]) -> HostResult {
        let [HostValue::String(interface), rest @ ..] = arguments else {
            return Self::type_error("Illegal constructor");
        };
        // The events area's constructors (Event::Create, CustomEvent,
        // UIEvent, MouseEvent, EventTarget::Create).
        if GeneratedBindings().Area(interface) == Some(IDLArea::Events) {
            let interface = interface.clone();
            return webapi_events::bindings::Dispatch(
                &interface,
                self,
                0,
                IDLOperation::Construct,
                "constructor",
                rest,
            )
            .filter(|result| result.handled)
            .unwrap_or_else(|| Self::type_error("Illegal constructor"));
        }
        let root = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.Node(document.Root()).Id()
        };
        if interface == "Range" {
            return self.CreateRange(root);
        }
        // [LegacyFactoryFunction] Image() / Audio() (webapi_html).
        if matches!(interface.as_str(), "Image" | "Audio") {
            let operation = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                webapi_html::bindings::ConstructFactory(
                    interface,
                    document,
                    document.Root(),
                    root,
                    rest,
                )
            };
            return match operation {
                Some(operation) => self.RunGenerated(root, GeneratedOperation::Html(operation)),
                None => Self::type_error("Illegal constructor"),
            };
        }
        if let Some(result) =
            self.ConstructGeometry(interface, IDLOperation::Construct, "constructor", rest)
        {
            return result;
        }
        if interface == "CSSStyleSheet" {
            return self.ConstructCSSStyleSheet(rest);
        }
        if let Some(result) = self.ConstructDOMObject(interface, rest) {
            return result;
        }
        let operation = {
            let owner = self.document.borrow();
            webapi_dom::bindings::Construct(interface, owner.GetDocument(), rest)
        };
        match operation {
            Some(operation) => webapi_dom::operations::Run(&self.emit_mutation, operation),
            None => Self::type_error("Illegal constructor"),
        }
    }
}

fn is_method(node_type: DOMNodeType, member: &str) -> bool {
    if member == "isEqualNode" {
        return true;
    }
    if matches!(member, "addEventListener" | "removeEventListener") {
        return matches!(node_type, DOMNodeType::kDocument | DOMNodeType::kElement);
    }
    if matches!(
        member,
        "querySelector" | "querySelectorAll" | "getElementsByTagName" | "getElementsByClassName"
    ) {
        return matches!(
            node_type,
            DOMNodeType::kDocument | DOMNodeType::kElement | DOMNodeType::kDocumentFragment
        );
    }
    if matches!(member, "matches" | "closest") {
        return node_type == DOMNodeType::kElement;
    }
    if matches!(
        member,
        "setPointerCapture" | "releasePointerCapture" | "hasPointerCapture"
    ) {
        return node_type == DOMNodeType::kElement;
    }
    if member == "getElementById" {
        return node_type == DOMNodeType::kDocument;
    }
    if member == "requestFullscreen" {
        return node_type == DOMNodeType::kElement;
    }
    if member == "exitFullscreen" {
        return node_type == DOMNodeType::kDocument;
    }
    if matches!(
        member,
        "getAttribute" | "hasAttribute" | "setAttribute" | "setAttributeNS" | "removeAttribute"
    ) {
        return node_type == DOMNodeType::kElement;
    }
    false
}

/// The interface of a live collection of `kind`: the static and live
/// NodeLists (selector snapshots, childNodes, labels, getElementsByName),
/// HTMLSelectElement.options' HTMLOptionsCollection, or an HTMLCollection.
fn CollectionInterfaceName(kind: &str) -> &'static str {
    match kind {
        "options" => "HTMLOptionsCollection",
        "snapshot" | "childNodes" | "labels" | "getElementsByName" => "NodeList",
        _ => "HTMLCollection",
    }
}

// cpp: webapi/dom_bindings.cc:189-197
fn is_event_handler(name: &str) -> bool {
    matches!(
        name,
        "onload"
            | "onerror"
            | "onabort"
            | "onnavigate"
            | "onnavigatesuccess"
            | "onnavigateerror"
            | "oncurrententrychange"
            | "ondispose"
            | "oninput"
            | "onchange"
            | "onclick"
            | "onkeydown"
            | "onkeyup"
            | "onkeypress"
            | "onfocus"
            | "onblur"
            | "onsubmit"
            | "onreset"
            | "onmousedown"
            | "onmouseup"
            | "onmousemove"
            | "onreadystatechange"
            | "onfullscreenchange"
            | "onfullscreenerror"
    )
}

impl DOMJavaScriptBindings {
    fn StoreCollection(&self, id: HostObjectId, collection: NodeCollection) {
        self.host_graph.Collection(id, &collection);
        self.collections.borrow_mut().insert(id, collection);
    }
    fn StaticNodeList(&self, nodes: Vec<HostObjectId>) -> HostObjectRef {
        let id = self.allocate_collection_id();
        self.StoreCollection(
            id,
            NodeCollection {
                root: 0,
                kind: "snapshot".into(),
                query: String::new(),
                snapshot: nodes,
                membership_cache: RefCell::new(None),
            },
        );
        HostObjectRef { id }
    }
    /// The generated DOMException constructor (`__idlConstruct`): the
    /// generated dispatch applies the defaults (message "", name "Error")
    /// and webapi_dom's DOMException::Create makes the native record, whose
    /// stack the continuation captures.
    fn PrepareDOMExceptionConstructor(&self, arguments: &[HostValue]) -> HostContinuation {
        use webapi_dom::dom_exception::{DOMExceptionBinding, DOMExceptionValues};
        let created = RefCell::new(None);
        let create = |values: DOMExceptionValues| {
            let name = Self::DOMStringValue(&values.name);
            let message = Self::DOMStringValue(&values.message);
            let value = self.CreateNativeDOMExceptionValues(name.clone(), message.clone());
            let HostValue::Object(object) = value else {
                unreachable!("a DOMException record is a host object");
            };
            *created.borrow_mut() = Some((value, name, message));
            object
        };
        let result = webapi_dom::dom_exception::DispatchDOMException(
            &mut DOMExceptionBinding {
                exception: None,
                create: Some(&create),
            },
            IDLOperation::Construct,
            "constructor",
            arguments,
        )
        .unwrap_or_else(|| Self::type_error("Illegal constructor"));
        let created = created.into_inner();
        Box::new(move |runtime| match created {
            Some((value, name, message)) => runtime.CaptureExceptionStack(&value, &name, &message),
            None => result,
        })
    }
    /// A generated DOMException attribute (code / name / message) on
    /// native DOMException record `receiver`.
    fn DOMExceptionMember(&self, receiver: HostObjectId, member: &str) -> HostResult {
        use webapi_dom::dom_exception::{DOMExceptionBinding, DOMExceptionValues};
        let values = {
            let records = self.records.borrow();
            let Some(fields) = records.get(&receiver) else {
                return Self::type_error("Illegal invocation");
            };
            let text = |field: &str| match fields.get(field) {
                Some(HostValue::String(text)) => webapi_bindings::idl::DOMString::Text(text.clone()),
                Some(HostValue::String16(units)) => webapi_bindings::idl::DOMString::FromUnits(units),
                _ => Default::default(),
            };
            DOMExceptionValues {
                legacy_code: match fields.get("code") {
                    Some(HostValue::Number(code)) => *code as u16,
                    _ => 0,
                },
                name: text("name"),
                message: text("message"),
            }
        };
        webapi_dom::dom_exception::DispatchDOMException(
            &mut DOMExceptionBinding {
                exception: Some(&values),
                create: None,
            },
            IDLOperation::Get,
            member,
            &[],
        )
        .unwrap_or_else(|| Self::type_error("Native attribute is not implemented"))
    }
    /// A DOMString as the host value the native records hold.
    fn DOMStringValue(value: &webapi_bindings::idl::DOMString) -> HostValue {
        match value.Units() {
            Some(units) => HostValue::String16(units),
            None => HostValue::String(value.ToText()),
        }
    }
    fn CreateNativeDOMExceptionValues(&self, name: HostValue, message: HostValue) -> HostValue {
        Self::CreateDOMExceptionRecord(
            &self.next_collection_id,
            &self.native_record_classes,
            &self.records,
            &self.host_graph,
            name,
            message,
        )
    }
    fn CreateDOMExceptionRecord(
        next_id: &Cell<u64>,
        classes: &RefCell<HashMap<u64, &'static str>>,
        records: &RefCell<HashMap<u64, HashMap<String, HostValue>>>,
        graph: &DOMHostGraph,
        name: HostValue,
        message: HostValue,
    ) -> HostValue {
        let store_record = |id, fields| {
            graph.Record(id, &fields);
            records.borrow_mut().insert(id, fields);
        };
        let decoded_name = match &name {
            HostValue::String(value) => Some(value.clone()),
            HostValue::String16(value) => String::from_utf16(value).ok(),
            _ => unreachable!("DOMException name was converted by Web IDL"),
        };
        // DOMException::Create (dom_exception.cc:185-190): the legacy code of
        // the name (kDOMExceptionEntryTable), 0 for any other name.
        let code = webapi_dom::dom_exception::FindLegacyErrorCode(decoded_name.as_deref().unwrap_or(""));
        let id = {
            let id = next_id.get();
            next_id.set(id + 1);
            id
        };
        classes.borrow_mut().insert(id, "DOMException");
        store_record(
            id,
            HashMap::from([
                ("name".into(), name),
                ("message".into(), message),
                ("code".into(), HostValue::Number(f64::from(code))),
            ]),
        );
        HostValue::Object(HostObjectRef { id })
    }
    fn StoreRecord(&self, id: HostObjectId, fields: HashMap<String, HostValue>) {
        self.host_graph.Record(id, &fields);
        self.records.borrow_mut().insert(id, fields);
    }
    fn allocate_collection_id(&self) -> HostObjectId {
        let id = self.next_collection_id.get();
        self.next_collection_id.set(id + 1);
        id
    }
    /// V8CSSStyleDeclaration's named/indexed property callbacks. The CSS area
    /// (`webapi_css::css_style_declaration`) resolves the call; the setter
    /// and getter re-enter this dispatch as Blink's interceptors call
    /// SetPropertyInternal / getPropertyValue.
    fn CallCSSStyleDeclaration(
        &mut self,
        declaration: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        // The interceptor's holder is the declaration wrapper; its element
        // is the inline declaration's owner (`css_wrappers`).
        let key = self.css_wrappers.borrow().Key(declaration);
        let receiver = match key {
            Some(CSSWrapperKey::InlineStyle(element)) => element,
            Some(CSSWrapperKey::ComputedStyle(element)) => {
                return self.CallComputedStyleNamedProperty(element, member, arguments);
            }
            _ => return Self::type_error("Illegal invocation"),
        };
        let owner = self.document.borrow();
        let call = webapi_css::css_style_declaration::ResolveNamedPropertyCall(
            owner.GetDocument(),
            receiver,
            member,
            arguments,
        );
        drop(owner);
        match call {
            webapi_css::css_style_declaration::NamedPropertyCall::Done(result) => result,
            webapi_css::css_style_declaration::NamedPropertyCall::Set(property, value) => self
                .SetInlineStyleDeclaration(
                    receiver,
                    InlineStyleProperty::Resolved(&*property),
                    value,
                    "",
                ),
            webapi_css::css_style_declaration::NamedPropertyCall::Get(property) => self.call(
                receiver,
                "getStyle",
                &[HostValue::String(property.name.clone())],
            ),
        }
    }
    /// AbstractPropertySetCSSStyleDeclaration::SetPropertyInternal in the CSS
    /// area; this branch emits the InlineStyleChanged mutation it returns.
    fn SetInlineStyleDeclaration(
        &self,
        receiver: HostObjectId,
        property: InlineStyleProperty<'_>,
        value: &str,
        priority: &str,
    ) -> HostResult {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            return Self::type_error("host object no longer exists");
        };
        let mutation = webapi_css::css_style_declaration::SetPropertyInternal(
            document,
            receiver,
            index,
            property,
            value,
            priority,
            self.services.host.cssom_document.as_ref(),
            &self.cssom_world,
        );
        drop(owner);
        if let Some(mutation) = mutation {
            self.EmitOwnedMutation(mutation);
        }
        HostResult::default()
    }
    /// Emit a mutation this branch owns. While PrepareInvocation captures
    /// the scoped call's one mutation, move it into that slot instead of
    /// lending it to the capturing emitter, which can only clone it.
    fn EmitOwnedMutation(&self, mutation: DOMMutation) {
        if Rc::ptr_eq(&self.emit_mutation, &self.capturing_emit_mutation) {
            let mut captured = self.captured_mutation.borrow_mut();
            assert!(
                captured.is_none(),
                "a DOM host invocation emits one mutation"
            );
            *captured = Some(mutation);
            return;
        }
        (self.emit_mutation.borrow_mut())(&mutation);
    }
    // cpp: webapi/dom_bindings.cc:990-1006
    fn collection(&self, root: HostObjectId, kind: &str, query: &str) -> HostObjectRef {
        if kind != "snapshot" {
            if let Some(id) = self
                .live_collection_ids
                .borrow()
                .get(&root)
                .and_then(|kinds| kinds.get(kind))
                .and_then(|queries| queries.get(query))
            {
                return HostObjectRef { id: *id };
            }
        }
        let mut collection = NodeCollection {
            root,
            kind: kind.into(),
            query: query.into(),
            snapshot: Vec::new(),
            membership_cache: RefCell::new(None),
        };
        if kind == "snapshot" {
            collection.kind = "query".into();
            collection.snapshot = self.collection_nodes(&collection).into_owned();
            collection.kind = "snapshot".into();
        }
        let id = self.allocate_collection_id();
        self.StoreCollection(id, collection);
        if kind != "snapshot" {
            self.live_collection_ids
                .borrow_mut()
                .entry(root)
                .or_default()
                .entry(kind.to_owned())
                .or_default()
                .insert(query.to_owned(), id);
        }
        HostObjectRef { id }
    }
    // cpp: webapi/dom_bindings.cc:1008-1037
    // Membership lives in the DOM area (`webapi_dom::collections`); only the
    // selector-query snapshot kind resolves here, through Style's selector
    // service.
    fn collection_nodes<'a>(&self, collection: &'a NodeCollection) -> CollectionNodes<'a> {
        if collection.kind == "snapshot" {
            return CollectionNodes::Borrowed(&collection.snapshot);
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        if collection.kind == "query" {
            let Some(root) = document.FindNodeById(collection.root) else {
                return CollectionNodes::Owned(Vec::new());
            };
            let indices = self
                .selector_service
                .borrow_mut()
                .QueryAll(document, root, &collection.query)
                .expect("internal snapshot selector is validated before construction");
            return CollectionNodes::Owned(
                indices.into_iter().map(|i| document.Node(i).Id()).collect(),
            );
        }
        webapi_dom::collections::CollectionMembers(document, collection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DOMBootstrapSource;
    use dom::dom_mutation::ApplyDOMMutations;
    use dom::persistent_document::{DOMAttribute, DOMSlotAssignmentMode};
    use javascript::javascript_runtime::JavaScriptRuntime;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;

    #[test]
    fn attach_shadow_publishes_tree_scope_and_slot_assignment_to_retained_dom() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<html><body><x-host id='host'><span id='light'></span></x-host>\
             <x-host id='manual-host'><span id='manual-light' slot='named'></span></x-host>\
             </body></html>",
        )));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let script = runtime.Evaluate(
            &realm,
            r#"
                    function check(value) { if (!value) throw new Error('shadow owner'); }
                    const host = document.getElementById('host');
                    const light = document.getElementById('light');
                    const root = host.attachShadow({mode:'open'});
                    const slot = document.createElement('slot');
                    slot.setAttribute('name','named');
                    root.appendChild(slot);
                    light.setAttribute('slot','named');
                    check(host.shadowRoot === root && root.host === host);
                    check(root.parentNode === null && root.querySelector('slot') === slot);

                    const manualHost = document.getElementById('manual-host');
                    const manualRoot = manualHost.attachShadow({mode:'open',slotAssignment:'manual'});
                    const manualSlot = document.createElement('slot');
                    manualSlot.setAttribute('name','named');
                    manualRoot.appendChild(manualSlot);
                    check(manualRoot.slotAssignment === 'manual');
                "#,
            "attach-shadow.js",
        );
        assert!(script.Succeeded(), "{:?}", script.exception);

        let owner = document.borrow();
        let tree = owner.GetDocument();
        let host = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "host")
            })
            .unwrap();
        let light = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "light")
            })
            .unwrap();
        let root = tree.ShadowRoot(host).expect("native shadow root owner");
        assert_eq!(tree.ShadowHost(root), Some(host));
        assert_eq!(
            tree.OwnerShadowHost(tree.Node(root).Children()[0]),
            Some(host)
        );
        assert_eq!(
            tree.AssignedSlot(light),
            tree.Node(root).Children().first().copied()
        );

        let manual_host = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "manual-host")
            })
            .unwrap();
        let manual_light = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "manual-light")
            })
            .unwrap();
        let manual_root = tree.ShadowRoot(manual_host).unwrap();
        assert_eq!(
            tree.ShadowRootSlotAssignment(manual_root),
            Some(DOMSlotAssignmentMode::kManual)
        );
        assert_eq!(tree.AssignedSlot(manual_light), None);
    }

    #[test]
    fn blocking_listener_targets_report_only_live_non_passive_registrations() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<html><body><div id='passive'></div><div id='blocking'></div></body></html>",
        )));
        let blocking_id = {
            let owner = document.borrow();
            let document = owner.GetDocument();
            (0..document.NodeCount())
                .find_map(|index| {
                    document
                        .Node(index)
                        .FindAttribute("id")
                        .filter(|attribute| attribute.value == "blocking")
                        .map(|_| document.Node(index).Id())
                })
                .unwrap()
        };
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        assert!(runtime
            .Evaluate(
                &realm,
                r#"
                    const passiveWheel = () => {};
                    const blockingWheel = () => {};
                    document.getElementById('passive').addEventListener(
                        'wheel', passiveWheel, { passive: true });
                    document.getElementById('blocking').addEventListener(
                        'wheel', blockingWheel);
                "#,
                "blocking-wheel-targets.js",
            )
            .Succeeded());
        assert_eq!(
            bindings.borrow().BlockingListenerTargets("wheel"),
            vec![blocking_id]
        );
        assert!(runtime
            .Evaluate(
                &realm,
                "document.getElementById('blocking').removeEventListener('wheel', blockingWheel);",
                "remove-blocking-wheel-target.js",
            )
            .Succeeded());
        assert!(bindings
            .borrow()
            .BlockingListenerTargets("wheel")
            .is_empty());
        assert!(runtime
            .Evaluate(
                &realm,
                "window.addEventListener('wheel', blockingWheel);",
                "window-blocking-wheel-target.js",
            )
            .Succeeded());
        assert_eq!(bindings.borrow().BlockingListenerTargets("wheel"), vec![0]);
    }

    #[test]
    fn sibling_getters_follow_live_tree_without_creating_collections() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<html><body><div id='box'>alpha<!-- comment --><span id='left'></span>omega<b id='right'></b></div></body></html>",
        )));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let collections = bindings.borrow().collections.borrow().len();
        assert!(runtime.Evaluate(&realm, r#"
            function check(value) { if (!value) throw new Error('sibling query'); }
            const box = document.getElementById('box');
            const left = document.getElementById('left'), right = document.getElementById('right');
            const first = box.firstChild, comment = first.nextSibling, text = left.nextSibling;
            check(first.previousSibling === null && first.previousElementSibling === null);
            check(comment.nodeType === 8 && comment.previousSibling === first && comment.nextSibling === left);
            check(first.nextElementSibling === left && text.previousElementSibling === left && text.nextElementSibling === right);
            check(left.previousElementSibling === null && left.nextElementSibling === right);
            check(right.previousSibling === text && right.nextSibling === null && right.nextElementSibling === null);
        "#, "sibling-query.js").Succeeded());
        assert_eq!(bindings.borrow().collections.borrow().len(), collections);
        assert!(runtime.Evaluate(&realm, r#"
            const inserted = document.createElement('i');
            check(inserted.nextSibling === null && inserted.previousSibling === null);
            box.insertBefore(inserted, left);
            check(comment.nextSibling === inserted && left.previousSibling === inserted && first.nextElementSibling === inserted);
            box.removeChild(inserted);
            check(inserted.previousSibling === null && inserted.nextElementSibling === null && comment.nextSibling === left);
            box.appendChild(left);
            check(left.previousSibling === right && right.nextElementSibling === left && left.nextSibling === null);
        "#, "sibling-mutation.js").Succeeded());
    }

    #[test]
    fn parsed_dom_properties_mutations_and_template_serialization_match_source() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            r#"<!doctype html><html><head></head><body><div id="box">one<!-- c -->two<span>three</span></div><input id="check" type="checkbox" checked value="seed"><textarea id="area">initial</textarea><select id="choice"><option>A</option><option selected value="b">B</option></select><img id="missing" src="x.png"><img id="blank"><template id="tpl"><span data-quote="&quot;&amp;&lt;&gt;">nested &amp;&lt;&gt;</span><!-- c --><br></template><svg id="vector"></svg></body></html>"#,
        )));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let result = runtime.Evaluate(&realm, r#"
            function check(condition, message) { if (!condition) throw new Error(message); }
            check(document.documentElement.tagName === 'HTML' && document.head.tagName === 'HEAD' && document.body.tagName === 'BODY', 'document structure');
            check(document.activeElement === document.body && document.defaultView === globalThis && document.ownerDocument === null && document.textContent === null, 'document properties');
            const box = document.getElementById('box');
            check(box.parentNode === document.body && box.ownerDocument === document && box.namespaceURI === 'http://www.w3.org/1999/xhtml', 'node ownership');
            check(box.textContent === 'onetwothree' && box.nodeValue === null, 'descendant text excludes comments');
            const text = box.firstChild;
            text.data = 'changed';
            check(text.nodeValue === 'changed' && box.textContent === 'changedtwothree', 'character data mutation');
            box.nodeValue = 'ignored';
            check(box.textContent === 'changedtwothree', 'element nodeValue setter');
            box.textContent = 'new';
            check(box.firstChild === box.lastChild && box.firstChild.parentNode === box && box.innerHTML === 'new', 'replace child text');
            const control = document.getElementById('check');
            check(control.checked === true && control.value === 'seed', 'initial input state');
            control.checked = false; control.value = 'changed value';
            check(control.checked === false && control.hasAttribute('checked') && control.value === 'changed value' && control.getAttribute('value') === 'seed', 'live control state differs from attribute');
            const area = document.getElementById('area'), choice = document.getElementById('choice');
            check(area.value === 'initial' && choice.value === 'b', 'initial textarea/select');
            area.value = 'edited'; choice.value = 'chosen';
            check(area.value === 'edited' && choice.value === 'chosen' && area.textContent === 'initial', 'live textarea/select state');
            const missing = document.getElementById('missing'), blank = document.getElementById('blank');
            check(missing.complete === false && missing.naturalWidth === 0 && missing.naturalHeight === 0 && missing.currentSrc === 'x.png' && blank.complete === true, 'unloaded images');
            const template = document.getElementById('tpl');
            check(template.content.nodeType === 11 && template.content.ownerDocument === document && template.textContent === '', 'template ownership');
            check(template.innerHTML === '<span data-quote="&quot;&amp;&lt;>">nested &amp;&lt;&gt;</span><!-- c --><br>', 'template serialization');
            check(template.outerHTML === '<template id="tpl"><span data-quote="&quot;&amp;&lt;>">nested &amp;&lt;&gt;</span><!-- c --><br></template>', 'outerHTML serializes the element and template contents');
            check(document.getElementById('vector').outerHTML === '<svg id="vector"></svg>', 'SVG outerHTML serialization');
            check(document.getElementById('vector').namespaceURI === 'http://www.w3.org/2000/svg', 'SVG namespace');
            box.setAttribute('rounded', 1.23456789); box.setAttribute('scientific', 1000000); box.setAttribute('large-fixed', 100000); box.setAttribute('infinity', Infinity);
            check(box.getAttribute('rounded') === '1.23457' && box.getAttribute('scientific') === '1e+06' && box.getAttribute('large-fixed') === '100000' && box.getAttribute('infinity') === 'Infinity', 'source number formatting');
        "#, "properties.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        let check_id = {
            let mut owner = document.borrow_mut();
            owner.GetDocumentMut().SetImageResource(
                "x.png".into(),
                dom::ImageResourceMetadata {
                    id: 1,
                    natural_width: 17.0,
                    natural_height: 11.0,
                    ..Default::default()
                },
            );
            let tree = owner.GetDocument();
            tree.Node(find_element_by_id(tree, tree.Root(), "check").unwrap())
                .Id()
        };
        bindings.borrow_mut().SetFocusedNode(Some(check_id));
        let result = runtime.Evaluate(&realm,
            "check(document.activeElement === control && missing.complete && missing.naturalWidth === 17 && missing.naturalHeight === 11, 'focused node and loaded image')", "properties.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn snapshot_collection_reads_borrow_fixed_ids_without_copying() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML("<body></body>")));
        let bindings = DOMJavaScriptBindings::new(document, Box::new(|_| {}));
        let snapshot = NodeCollection {
            root: 0,
            kind: "snapshot".into(),
            query: String::new(),
            snapshot: (1..=1024).collect(),
            membership_cache: RefCell::new(None),
        };
        for _ in 0..16 {
            let nodes = bindings.collection_nodes(&snapshot);
            assert!(
                matches!(nodes, CollectionNodes::Borrowed(_)),
                "immutable snapshot must not materialize N ids per read"
            );
            assert_eq!(nodes.as_ptr(), snapshot.snapshot.as_ptr());
            assert_eq!(nodes.len(), 1024);
            assert_eq!(nodes[0], 1);
            assert_eq!(nodes[1023], 1024);
        }
        let live = NodeCollection {
            root: u64::MAX,
            kind: "children".into(),
            query: String::new(),
            snapshot: vec![7],
            membership_cache: RefCell::new(None),
        };
        assert!(
            matches!(bindings.collection_nodes(&live),CollectionNodes::Owned(ref nodes) if nodes.is_empty()),
            "live collection must recompute, never consume a fixed snapshot"
        );
    }
    #[test]
    fn snapshot_iterator_retains_detached_ids_and_sticky_done() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<main id=root><p id=a></p><p id=b></p></main>",
        )));
        let emit = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
            const root=document.getElementById('root'), snap=root.querySelectorAll('p'), live=root.children;
            const a=snap[0],b=snap[1],iter=snap[Symbol.iterator]();
            if(iter.next().value!==a)throw Error('first iterator id');
            root.removeChild(a);root.removeChild(b);
            if(live.length!==0 || snap.length!==2 || snap.item(0)!==a || snap[1]!==b)throw Error('detached snapshot');
            if(iter.next().value!==b || !iter.next().done)throw Error('detached iterator');
            root.appendChild(a);root.appendChild(b);root.appendChild(document.createElement('p'));
            if(live.length!==3 || !iter.next().done || snap.length!==2)throw Error('done or live snapshot');
            if(Array.from(snap).map(n=>n.id).join('|')!=='a|b')throw Error('snapshot iterable order');
            // Only the static list retains this removed node. A native ID is
            // insufficient: StaticNodeList::Trace must preserve its wrapper.
            const retained=(()=>{
                const p=document.createElement('p');p.authorState=42;root.appendChild(p);
                const list=root.querySelectorAll('p:last-child');p.remove();return list;
            })();
            for(let i=0;i<40000;i++){const cycle={};cycle.self=cycle;}
            if(retained.length!==1 || retained[0].authorState!==42)throw Error('snapshot wrapper lifetime');
        "#,"snapshot.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
    // Artifact: insert inside dom_bindings.rs's existing tests module.
    #[test]
    fn live_membership_cache_reuses_only_matching_arena_revision_and_reads_fresh_names() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<main><p class=one id=a></p><p id=b></p></main>",
        )));
        let bindings = DOMJavaScriptBindings::new(document.clone(), Box::new(|_| {}));
        let collection = NodeCollection {
            root: 1,
            kind: "getElementsByClassName".into(),
            query: "one".into(),
            snapshot: vec![],
            membership_cache: RefCell::new(None),
        };
        let CollectionNodes::Shared(first) = bindings.collection_nodes(&collection) else {
            panic!("cacheable live membership")
        };
        let CollectionNodes::Shared(second) = bindings.collection_nodes(&collection) else {
            panic!("repeat cacheable live membership")
        };
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(first.len(), 1);
        {
            let mut owner = document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let index = find_element_by_id(tree, root, "b").unwrap();
            tree.SetAttribute(
                index,
                DOMAttribute {
                    local_name: "class".into(),
                    value: "one".into(),
                    ..Default::default()
                },
            );
        }
        let CollectionNodes::Shared(third) = bindings.collection_nodes(&collection) else {
            panic!("updated cacheable membership")
        };
        assert!(!Rc::ptr_eq(&first, &third));
        assert_eq!(third.len(), 2);
        assert_eq!(first.len(), 1);
        {
            let mut owner = document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let a = find_element_by_id(tree, root, "a").unwrap();
            tree.Remove(a);
        }
        assert_eq!(bindings.collection_nodes(&collection).len(), 1);
        let mut other = html::html_parser::ParseHTML(
            "<main><p class=one></p><p class=one></p><p class=one></p></main>",
        );
        document.borrow_mut().SwapDocument(other.GetDocumentMut());
        assert_eq!(
            bindings.collection_nodes(&collection).len(),
            3,
            "arena identity must prevent cross-document ID reuse"
        );
        document.borrow_mut().SwapDocument(other.GetDocumentMut());
        assert_eq!(
            bindings.collection_nodes(&collection).len(),
            1,
            "restored arena must recompute after foreign cache publication"
        );
    }
    #[test]
    fn live_membership_cache_preserves_mutation_between_reads_iterators_and_argument_coercion() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<main id=root><p id=a name=first class=one></p><p id=b></p></main>",
        )));
        let emit = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
        function check(ok,message){if(!ok)throw Error(message)}
        const root=document.getElementById('root'),a=document.getElementById('a'),b=document.getElementById('b');
        const kids=root.children,tags=root.getElementsByTagName('P'),classes=root.getElementsByClassName('one');
        const snap=root.querySelectorAll('p'),nodes=root.childNodes;
        check(kids.length===2 && tags.length===2 && classes.length===1,'warm memberships');
        root.removeChild(a);check(kids.item(0)===b && kids.length===1 && classes.length===0,'remove between length/item');
        root.insertBefore(a,b);check(kids.item(0)===a && tags.item(1)===b,'insert current order');
        const iterator=kids[Symbol.iterator]();check(iterator.next().value===a,'iterator first');
        root.removeChild(b);const c=document.createElement('p');c.id='c';root.appendChild(c);
        check(iterator.next().value===c && iterator.next().done,'iterator membership mutation');
        root.appendChild(b);check(iterator.next().done,'sticky completed iterator');
        check(kids.item({valueOf(){root.removeChild(a);return 0;}})===c,'argument coercion changes membership before item');
        c.setAttribute('name','fresh');check(kids.namedItem('fresh')===c,'fresh name');
        c.setAttribute('name','new');check(kids.namedItem('fresh')===null && kids.namedItem('new')===c,'name changed after warm lookup');
        check(kids.namedItem({toString(){c.id='coerced';return 'coerced'}})===c,'name coercion side effect');
        b.className='one';check(classes.length===1 && classes[0]===b,'class change invalidation');
        const fragment=document.createDocumentFragment();fragment.appendChild(c);
        check(kids.length===1 && fragment.children.item(0)===c,'reparent roots');
        fragment.appendChild(document.createTextNode('text'));check(fragment.childNodes.length===2,'text child membership');
        // getElementsByTagName is an Element/Document operation, not a
        // DocumentFragment member. Warm the detached Element's live collection
        // and retain the original two-descendant assertion through ParentNode.
        const detachedTags=c.getElementsByTagName('P');check(detachedTags.length===0,'warm detached membership');
        c.appendChild(a);check(tags.length===1 && detachedTags.length===1 && fragment.querySelectorAll('p').length===2,'detached subtree insertion');
        check(snap.length===2 && snap[0]===a && snap[1]===b,'fixed snapshot identity retains detached nodes');
        root.textContent='new';check(kids.length===0 && nodes.length===1 && nodes[0].nodeType===3,'text replacement');
        let coercion=false;try{kids.item({valueOf(){throw Error('coercion')}})}catch(e){coercion=e.message==='coercion'}
        check(coercion,'coercion exception is not suppressed');
    "#,"live-membership-cache.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    // Insert in existing DOM binding tests. All existing mutation assertions retained.
    #[test]
    fn collection_webidl_receiver_conversion_exceptions_and_prototype_semantics() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<main id=root><p id=a></p><p id=b></p></main>",
        )));
        let emit = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
        function check(ok,label){if(!ok)throw Error(label)}
        function typeError(run,label){let seen=false;try{run()}catch(e){seen=e instanceof TypeError}check(seen,label)}
        const root=document.getElementById('root'),a=document.getElementById('a'),b=document.getElementById('b');
        const live=root.children, snap=root.querySelectorAll('p');
        const htmlItem=HTMLCollection.prototype.item,nodeItem=NodeList.prototype.item,named=HTMLCollection.prototype.namedItem;
        check(live.item===htmlItem && live.item===live.item && snap.item===nodeItem && htmlItem!==nodeItem,'per-interface prototype identity');
        check(htmlItem.name==='item' && htmlItem.length===1 && named.name==='namedItem' && named.length===1,'method descriptors');
        check(!Object.hasOwn(htmlItem,'prototype') && !Object.hasOwn(live,'item'),'nonconstructor prototype method');
        const d=Object.getOwnPropertyDescriptor(HTMLCollection.prototype,'item');check(d.writable && d.configurable && d.enumerable,'prototype method attributes');
        let coerced=0;const bad={valueOf(){coerced++;return 0},toString(){coerced++;return 'a'}};
        typeError(()=>htmlItem(bad),'detached receiver');
        typeError(()=>htmlItem.call(snap,bad),'wrong interface');
        typeError(()=>nodeItem.call(live,bad),'opposite wrong interface');
        typeError(()=>htmlItem.call(Object.create(HTMLCollection.prototype),bad),'prototype impostor');
        typeError(()=>named.call(snap,bad),'named wrong interface');
        check(coerced===0,'receiver errors precede argument coercion');
        typeError(()=>live.item(),'required item argument');typeError(()=>live.namedItem(),'required named argument');
        for(const value of [0,0.9,'0',null,undefined,NaN,Infinity,-Infinity,4294967296,-4294967296])check(live.item(value)===a,'unsigned long conversion '+value);
        check(live.item(4294967297)===b && live.item(-1)===null,'modulo and negative wrap');
        typeError(()=>live.item(1n),'BigInt ToNumber');typeError(()=>live.item(Symbol('index')),'Symbol ToNumber');
        let seenHint='';check(live.namedItem({[Symbol.toPrimitive](hint){seenHint=hint;b.id='fresh';return 'fresh'}})===b && seenHint==='string','DOMString hint and mutation');
        typeError(()=>live.namedItem(Symbol('name')),'primitive symbol DOMString');
        typeError(()=>live.namedItem({[Symbol.toPrimitive](){return Symbol('name')}}),'object symbol DOMString');
        let error=false;try{live.item({valueOf(){throw Error('coercion')}})}catch(e){error=e.message==='coercion' && e.stack.includes('collection-webidl.js')}
        check(error,'coercion failure and user source stack');
        const oldString=String;globalThis.String=()=>{throw Error('must not replace IDL intrinsic')};
        try{check(live.namedItem({toString(){return 'fresh'}})===b,'captured original String')}finally{globalThis.String=oldString}
        HTMLCollection.prototype.item=function(){return 'overridden'};
        check(live.item(0)==='overridden','prototype override');HTMLCollection.prototype.item=htmlItem;
        Object.defineProperty(live,'item',{value:()=>17,configurable:true});check(live.item(0)===17,'own override');delete live.item;
        Object.defineProperty(HTMLCollection.prototype,'item',{get(){throw Error('prototype getter')},configurable:true});
        let getter=false;try{live.item}catch(e){getter=e.message==='prototype getter' && e.stack.includes('collection-webidl.js')}
        check(getter,'Reflect getter error');Object.defineProperty(HTMLCollection.prototype,'item',d);
        let primitiveCalls=0;check(live.item({valueOf(){primitiveCalls++;root.removeChild(a);return 0}})===b && primitiveCalls===1,'coercion before membership lookup once');
        check(snap.item(0)===a && snap.item(1)===b,'fixed snapshot ID retention after coercion mutation');
    "#,"collection-webidl.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn selectors_and_collections_keep_live_identity_and_snapshot_semantics() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<main id=root><p id=a name=first class='one two'>text</p><!--comment--><p id=b class=two></p><section><span class=leaf></span></section><input id=field placeholder=hint><svg viewBox='0 0 10 10'><linearGradient id='gradient'/></svg></main>",
        )));
        let emit_document = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let bootstrap = runtime.Evaluate(&realm, DOMBootstrapSource(), "dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let result = runtime.Evaluate(&realm,r#"
            function check(value,label){if(!value)throw Error(label)}
            const root=document.querySelector('#root'), a=root.querySelector('p.one'), b=root.querySelector('#b');
            check(root === document.getElementById('root') && root.querySelector('#root') === null,'query excludes receiver');
            check(a.matches('main > p.one.two:first-child') && b.matches('p + p:nth-child(2)') && b.closest('main') === root,'combinators');
            check(root.matches(':has(> section)') && root.matches(':has(> section .leaf)') && !root.matches(':has(> .leaf)') && root.matches(':has(.leaf)'),'has source traversal');
            check(a.matches(':is(#a,.absent):not(.absent):where(p)') && !a.matches('p::before'),'selector lists and pseudo');
            check(document.querySelector(':root') === document.documentElement,'document root');
            const detached=document.createElement('div');check(!detached.matches(':root') && detached.matches(':first-child') && detached.matches(':last-child'),'detached source semantics');
            const field=document.getElementById('field');field.value='live';check(!field.matches(':placeholder-shown'),'placeholder reads live control value');field.setAttribute('value','attribute');check(!field.matches(':placeholder-shown'),'placeholder attribute');
            const svg=document.querySelector('svg');check(svg.matches('[viewBox]') && svg.matches('[viewbox]'),'SVG attribute selectors normalize in HTML documents');
            check(document.querySelector('linearGradient').id === 'gradient' && document.querySelector('lineargradient').id === 'gradient','SVG type selectors normalize in HTML documents');
            const live=root.children, childNodes=root.childNodes;
            check(live instanceof HTMLCollection && childNodes instanceof NodeList && root.children === live && root.childNodes === childNodes,'live identity and prototypes');
            check(live.length === 5 && childNodes.length === 6 && childNodes[1].nodeType === 8,'children node kinds');
            check(live.item(0.9) === a && live.item(-1) === null && live.namedItem('first') === a && live.namedItem('') === null,'collection methods');
            const snapshot=root.querySelectorAll('p'), tags=root.getElementsByTagName('P'), classes=root.getElementsByClassName('one two');
            check(snapshot instanceof NodeList && snapshot.length === 2 && tags.length === 2 && classes.length === 1,'query collections');
            let visits=0;Array.prototype.forEach.call(snapshot,()=>visits++);
            check(visits===2 && (0 in snapshot) && !(2 in snapshot),'host indices participate in HasProperty');
            check(Array.prototype.map.call(snapshot,n=>n.id).join(',')==='a,b','array methods traverse host collection');
            check(root.getElementsByTagName('P') === tags && root.querySelectorAll('p') !== snapshot,'cache and snapshots');
            const scripts=document.scripts, script=document.createElement('script');script.id='live-script';
            check(scripts instanceof HTMLCollection && scripts === document.scripts && scripts.length === 0,'document scripts collection');
            root.appendChild(script);
            check(scripts.length === 1 && scripts[0] === script && scripts.namedItem('live-script') === script,'document scripts insertion');
            root.removeChild(script);check(scripts.length === 0,'document scripts removal');
            check(document.images === document.getElementsByTagName('img') && document.forms === document.getElementsByTagName('form') && document.plugins === document.embeds,'document collection filters');
            const added=document.createElement('p');added.className='one two';root.appendChild(added);
            check(live.length === 6 && tags.length === 3 && classes.length === 2 && snapshot.length === 2,'live mutation');
            root.removeChild(a);check(snapshot[0] === a && tags.length === 2 && classes.length === 1,'snapshot retains detached node');
            const iterator=live[Symbol.iterator]();check(iterator[Symbol.iterator]() === iterator,'iterator identity');
            while(!iterator.next().done){}
            root.appendChild(a);check(iterator.next().done,'iterator remains done');
            check(Array.from(live).length === live.length && Array.from(snapshot).length === 2,'iterability');
            const fragment=document.createDocumentFragment();fragment.appendChild(document.createElement('aside'));
            check(fragment.querySelector('aside') === fragment.firstChild && fragment.children.length === 1,'fragment query');
            const clone=root.cloneNode(true);check(clone !== root && clone.children.length === root.children.length && clone.querySelector('p') !== root.querySelector('p'),'deep clone');
            const shallow=a.cloneNode(false);check(shallow.childNodes.length === 0 && shallow.className === a.className,'shallow clone');
            const text=document.createTextNode('text'), comment=document.createComment('note');
            fragment.insertBefore(text,fragment.firstChild);fragment.appendChild(comment);check(fragment.firstChild === text && fragment.lastChild === comment,'create and insert node kinds');
            let invalid=false;try{root.appendChild(root)}catch(e){invalid=e instanceof TypeError}check(invalid && root.parentNode !== null,'invalid cycle');
            a.style.setProperty('color','red');a.style.setProperty('color','blue','important');check(a.getAttribute('style') === 'color: blue !important;' && a.style.getPropertyValue('color') === 'blue','inline style');
            check('transform' in a.style && 'perspective' in a.style && !('notARealProperty' in a.style),'CSS declaration named properties');
            const separate=document.implementation.createHTMLDocument('title');check(separate.defaultView === null && separate.head.firstChild.textContent === 'title' && !separate.hasFocus(),'detached document');
            a.className='one\u000btwo';check(!a.matches('.one.two[class~=two]') && root.getElementsByClassName('one\u000btwo').length >= 1 && !a.matches('\u00a0p'),'source CSS and HTML whitespace sets');
            true
        "#,"collections.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<javascript::quickjs_javascript_runtime::JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
    }

    #[test]
    fn bootstrap_dom_script_mutation_is_synchronously_visible() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let input_id = {
            let mut owner = document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let html = tree.CreateElementDefault(DOMNamespace::kHTML, "html".into());
            tree.AppendChild(root, html);
            let body = tree.CreateElementDefault(DOMNamespace::kHTML, "body".into());
            tree.AppendChild(html, body);
            let input = tree.CreateElementDefault(DOMNamespace::kHTML, "input".into());
            tree.SetAttribute(
                input,
                DOMAttribute {
                    local_name: "id".into(),
                    value: "kw".into(),
                    ..Default::default()
                },
            );
            tree.AppendChild(body, input);
            tree.Node(input).Id()
        };
        let emit_document = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let bootstrap = runtime.Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let script = runtime.Evaluate(
            &realm,
            "const field = document.getElementById('kw');\
             field.className = 'night';\
             document instanceof Document && field instanceof HTMLInputElement && field.getAttribute('class') === 'night'",
            "page.js",
        );
        assert!(script.Succeeded(), "{:?}", script.exception);
        assert_eq!(
            script
                .value
                .Implementation::<javascript::quickjs_javascript_runtime::JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
        let owner = document.borrow();
        let tree = owner.GetDocument();
        let input = tree.FindNodeById(input_id).unwrap();
        assert_eq!(
            tree.Node(input).FindAttribute("class").unwrap().value,
            "night"
        );
    }
}
