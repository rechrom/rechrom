#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationEmitter, DOMMutationType};
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::DOM;
use memory_allocator::MemoryAllocator;
use javascript::javascript_runtime::{
    HostBindingKind, HostBindingMember, HostCall, HostContinuation, HostFunctionBinding,
    HostMethodRef, HostObjectId, HostObjectRef,
    HostOperation, HostResult, HostSymbol, HostValue, JavaScriptExceptionKind, JavaScriptFunction,
    JavaScriptHostBindings, JavaScriptHostObjectNamespace, JavaScriptHostRuntime, JavaScriptNull,
    JavaScriptRealm, JavaScriptValue, WeakJavaScriptHostObjectNamespace, WeakJavaScriptRealm,
};
use webapi_bindings::idl::{IDLInterfaceEntry, IDLOperation, IDLRegistry};
use webapi_bindings::idl_conversion::dom_string_argument;
use webapi_bindings::named_properties::{NamedPropertyCallback, NAMED_DELETER, NAMED_SETTER};

mod attributes;
mod cross_document;
mod css_wrappers;
mod custom_elements;
use css_wrappers::{CSSWrapperKey, CSSWrapperTable};
mod editor_commands;
mod fetch_bindings;
mod geometry_wrappers;
mod token_lists;
mod text_tracks;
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
mod mutation_scope;
mod area_ports;
mod window_document;
pub(crate) use window_document::WindowDocumentHandle;
use host_graph::{DOMHostGraph, LiveCollectionIds};

type BindingMap<K, V> = HashMap<K, V, std::hash::RandomState, MemoryAllocator>;
mod window_store;
pub use window_store::WindowWrapperStore;
use window_store::{WindowDataTransfer, WindowFetch, WindowMembers};
mod window_post_message;
// V8ScriptValueSerializer::WriteDOMObject / ReadDOMObject over the
// Window's platform objects (structured serialization).
mod script_value_serializer;
mod async_clipboard;
mod document_properties;
mod window_properties;
use webapi_window::window_members;
mod event_listeners;
mod event_handler_attributes;
use event_listeners::{Listener, ListenerCallback, ListenerTargets};
use interaction::events::EventHandlerRegistryTargets;
/// Read-only access to the original Document's live listener registrations
/// (crate `webapi_events`).
pub use webapi_events::event_listeners::DOMEventListenerInterest;
/// The listener-invocation vocabulary `DOMJavaScriptBindings::DispatchEventListeners`
/// takes. Script loading runs a document lifecycle step's listeners through
/// these bindings (Blink: ScriptLoader::DispatchLoadEvent,
/// Document::FinishedParsing and Document::SetReadyState call
/// `DispatchEvent(*Event::Create(...))`, core/script/script_loader.cc,
/// core/dom/document.cc) and names it here, not through the Interaction facade.
pub use interaction::events::{EventListenerInvocation, EventListenerResult, EventPhase};
pub use webapi_window::window_supplements::VisualViewportGeometry;
pub use doors::{
    CloseWatcherHost, DOMBindingsHost, DOMSelectionHost, DOMWindowViewConverter,
    DOMWindowViewProjector, WindowOperationReceiver, EventTargetRealm, DocumentFocusState, FrameProperty, FramePropertyGetter,
    ClipboardReadRepresentations, ClipboardRepresentations, NamedChildFrameGetter, PostMessageSource, ReadPostMessageSource, SystemClipboardHost,
    TextControlSelectionHost,
};
mod viewport_scroll;
pub use viewport_scroll::{ViewportScrollBehavior, ViewportScrollState};
// The Page's observer targets door and the ResizeObserver step result
// (`webapi_dom::observers`).
pub use webapi_dom::doors::ObserverTargets;
pub use webapi_dom::serialization::OuterHTML;
// The Page's scroll-into-view door request (Element.scrollIntoView /
// scrollIntoViewIfNeeded, `webapi_dom::geometry_wrappers`).
pub use webapi_dom::doors::ScrollIntoViewRequest;
mod tree_scope_queries;
/// Range::GetBorderAndTextQuads' layout sources, which the Page's range
/// geometry door answers.
pub use webapi_dom::doors::{ElementGeometry, RangeQuadSource};
/// CSS callbacks supplied by Page for FontFace / FontFaceSet and
/// grid track queries, plus the source passed to the FontFace constructor.
pub use webapi_css::doors::{FontFaceHost, FontFaceSourceInit, ReadGridTracks};
// The Document's parser door the script runner installs
// (`DOMJavaScriptBindings::SetDocumentParser`).
pub use webapi_dom::doors::DocumentParserDoor;
pub use webapi_dom::observers::ResizeObserverSteps;
// MutationObserverAgentData lives in the DOM area (Blink core/dom).
pub use webapi_dom::mutation_observers::DOMNativeMutationObservers;
// Native DOM interface implementations (Blink core/dom) live in the
// `webapi_dom` area package; the free-function names stay for the dispatch
// below and its submodules.
use webapi_dom::collections::{CollectionNodes, NodeCollection};
use webapi_dom::node::IsCharacterData as is_character_data;
// Native HTML interface implementations (Blink core/html) live in the
// `webapi_html` area package.
use webapi_html::forms::IsFormControl as is_control;
// CSSStyleDeclaration's inline-style property vocabulary (Blink core/css)
// lives in the `webapi_css` area package.
use webapi_css::css_style_declaration::InlineStyleProperty;

/// The realm's host functions the generated bootstrap's runtime
/// (idl_runtime.js) captures: the brand check (`hasInterface`), native
/// getter creation (`idlAttribute`), fetch()'s load of its Request and the
/// [HTMLConstructor] step, and the creation of the realm's WindowProperties
/// named properties object (`window_properties`). A generated member's own
/// call is its member function (`__idlMember`, `member_calls`), never one
/// of these.
const HOST_FUNCTIONS: &[&str] = &[
    "__domHasInterface",
    "__domCreateGetter",
    "__fetchStart",
    "__htmlConstruct",
    window_properties::CREATE_WINDOW_NAMED_PROPERTIES,
];

const GLOBAL_NAMES: &[&str] = &[
    "document",
    "__domHasInterface",
    "__domCreateGetter",
    "__fetchStart",
    "__htmlConstruct",
    window_properties::CREATE_WINDOW_NAMED_PROPERTIES,
    "__domInstall",
    "__domWrap",
    "window",
    "event",
    "self",
    // DOMWindow::frames (dom_window.h: `frames() const { return self(); }`).
    "frames",
    "parent",
    "top",
    "frameElement",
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

// Element's pointer capture request (`webapi_dom::doors`).
pub use webapi_dom::doors::PointerCaptureOperation;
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
    fn DocumentIdentity(&self) -> dom::Node;
}
// Shared Document tasks and drop glue can reference an empty bindings
// slot. Only creating bindings installs the realm's listeners and teardown.
struct BindingOperations {
    destroy_context: fn(&DOMJavaScriptBindings),
    dispatch_listeners: fn(
        &Rc<RefCell<DOMJavaScriptBindings>>,
        &EventListenerInvocation<'_>,
        &mut dyn JavaScriptHostRuntime,
        &mut dyn FnMut(&javascript::javascript_runtime::JavaScriptException),
    ) -> EventListenerResult,
}

impl BindingOperations {
    const SCRIPTED: Self = Self {
        destroy_context: DOMJavaScriptBindings::DestroyContext,
        dispatch_listeners: DOMJavaScriptBindings::InvokeListeners,
    };
}

pub struct DOMJavaScriptBindings {
    operations: &'static BindingOperations,
    document: Rc<RefCell<DOM>>,
    form_validation_state: interaction::forms::FormValidation,
    native_document_owner: Option<Rc<dyn NativeDOMDocumentOwner>>,
    object_namespace: WeakJavaScriptHostObjectNamespace,
    services: doors::DOMServices,
    /// The CSSOM wrappers of the generated CSS interfaces (`css_wrappers`).
    css_wrappers: RefCell<CSSWrapperTable>,
    emit_mutation: Rc<RefCell<DOMMutationEmitter>>,
    scoped_emit_mutation: Option<ScopedDOMMutationEmitter>,
    // PrepareInvocation's capture of the mutations a scoped host call
    // emits, in order (usually one; Document::setTitle creates, inserts and
    // fills its title element). Built once; each invocation swaps it in
    // instead of allocating a capturing emitter and its slot.
    captured_mutation: Rc<RefCell<Vec<DOMMutation>>>,
    capturing_emit_mutation: Rc<RefCell<DOMMutationEmitter>>,
    // The current main-world CSSOM world value, reused while the realm and
    // world are unchanged instead of reallocated per host call.
    cssom_world_value: Option<Rc<style::DOMWrapperWorld>>,
    binding_allocator: MemoryAllocator,
    prototypes: BindingMap<String, JavaScriptValue>,
    method_wrappers: BindingMap<String, JavaScriptFunction>,
    runtime_realm: WeakJavaScriptRealm,
    current_event: Rc<RefCell<Option<HostValue>>>,
    callback_context:
        Rc<RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>>,
    cssom_world: Rc<RefCell<Option<Rc<style::DOMWrapperWorld>>>>,
    native_mutation_observers: Rc<DOMNativeMutationObservers>,
    current_script: HostObjectId,
    focused_node: Option<u64>,
    /// The Document's parser_ door (Document::open / write / close),
    /// installed by the script runner (`SetDocumentParser`).
    document_parser: Rc<webapi_dom::document::DocumentParserSlot>,
    /// `PrepareDocumentParserMember`'s capture of the Document.open /
    /// close / write request its generated member asked for.
    capture_document_parser_request: Cell<bool>,
    document_parser_request: RefCell<Option<webapi_dom::node_binding::NodeRequest>>,

    collections: Rc<RefCell<foundation::IdMap<HostObjectId, NodeCollection>>>,
    // cpp: NodeListsNodeData / LiveNodeList collection caching. Index by the
    // actual owner and collection key, never scan every retained collection.
    live_collection_ids: Rc<RefCell<LiveCollectionIds>>,
    records: Rc<RefCell<foundation::IdMap<HostObjectId, HashMap<String, HostValue>>>>,
    native_record_classes: Rc<RefCell<HashMap<HostObjectId, &'static str>>>,
    /// Each element's DOMTokenList per attribute ([SameObject] classList;
    /// Blink keeps it in the element's rare data).
    token_lists: RefCell<HashMap<(HostObjectId, &'static str), Rc<webapi_dom::dom_token_list::DOMTokenListNative>>>,
    /// Each SVG element's animated properties by attribute ([SameObject]
    /// className, href, viewBox, SVGAnimatedLengths; Blink's element-owned
    /// SVGAnimatedPropertyBase members, `webapi_dom::svg_types`).
    svg_properties: Option<RefCell<HashMap<(HostObjectId, &'static str), Rc<dyn std::any::Any>>>>,
    /// Each control's ValidityState (`webapi_html::validity_state`).
    validity_states: webapi_html::validity_state::ValidityStates,
    /// Each element's DOMStringMap ([SameObject] dataset;
    /// `webapi_dom::dataset`) and the ids whose named-property wrapper
    /// exists.
    datasets: RefCell<foundation::IdMap<HostObjectId, Rc<webapi_dom::dataset::DatasetDOMStringMap>>>,
    dataset_wrappers: RefCell<std::collections::HashSet<HostObjectId>>,
    // Each custom element's ElementInternals and CustomStateSet
    // (`element_internals`).
    element_internals: webapi_html::element_internals::ElementInternalsObjects,
    /// Each Document's DOMImplementation ([SameObject] implementation).
    dom_implementations: RefCell<foundation::IdMap<HostObjectId, Rc<dyn std::any::Any>>>,
    /// HTMLMedia's element tracks and their live list wrappers.
    text_tracks: Option<RefCell<text_tracks::TrackWrappers>>,
    /// The document's DOMSelection ([SameObject] getSelection).
    selection_object: Rc<dyn std::any::Any>,
    /// The generated MutationObserver's delivery host; the observers owner
    /// holds it weakly.
    _mutation_observer_host: Rc<dyn webapi_dom::mutation_observers::ScriptMutationObserverHost>,
    task_attribution_tracker:
        Rc<std::cell::OnceCell<Rc<dom_values::task_attribution::TaskAttributionTracker>>>,
    host_graph: Rc<DOMHostGraph>,
    next_collection_id: Rc<Cell<HostObjectId>>,
    native_store: Rc<window_store::WindowWrapperStore>,
    window_store: Rc<window_store::WindowWrapperStore>,
    listeners: ListenerTargets,
    /// LocalFrame::GetEventHandlerRegistry: the local root's registry,
    /// shared by every frame of the local root.
    event_handler_registry: Rc<EventHandlerRegistryTargets>,
    /// This Document's own node, the Document its listener targets belong
    /// to in the shared registry (Node::GetDocument).
    event_handler_document: dom::Node,
    next_listener_slot: Rc<Cell<u64>>,
    /// The Document's event handler content attributes
    /// (`event_handler_attributes`).
    event_handler_attributes: Rc<event_handler_attributes::EventHandlerAttributes>,
    /// The backup element queue's microtask is queued
    /// (CustomElementReactionStack::EnqueueToBackupQueue); the microtask
    /// clears it.
    custom_element_backup_queued: Rc<Cell<bool>>,
    selector_service: Rc<RefCell<style::selector_document::SelectorDocumentState>>,
    // As with window_store, a reused initial Window keeps its supplements.
    supplements: Rc<[Rc<dyn crate::features::WindowSupplement>]>,
    canvas_contexts: Vec<Box<dyn crate::features::CanvasContexts>>,
    canvas_dirty: Option<CanvasDirtyHandler>,
    canvas_modules: webapi_bindings::bootstrap::CanvasModules,
    /// What another Document's bindings reach of these when a node moves
    /// between the two Documents (`cross_document`); the namespace's
    /// `NativeDocumentOwner`.
    cross_document: Rc<cross_document::CrossDocumentPort>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DOMHostMemoryDiagnostics {
    pub collections: usize,
    pub result_records: usize,
    pub record_fields: usize,
    pub listener_targets: usize,
    pub listener_entries: usize,
    pub events: usize,
    pub event_identities: usize,
}
impl DOMJavaScriptBindings {
    /// The Document these bindings serve (the Window's media elements read
    /// their element state from it).
    pub(crate) fn DocumentOwner(&self) -> Rc<RefCell<DOM>> {
        self.document.clone()
    }
    /// HTMLMediaElement::ScheduleNamedEvent's Event::CreateCancelable: a
    /// trusted, cancelable, non-bubbling Event on the embedding clock.
    pub(crate) fn CreateMediaElementEvent(&self, event_type: &str) -> interaction::events::EventRef {
        use interaction::events::{Bubbles, Cancelable, ComposedMode, Event as NativeEvent, EventClock, EventRef};
        let clock = self
            .services
            .host
            .event_clock
            .as_ref()
            .expect("DOM bindings retain their embedding event clock");
        let mut native = NativeEvent::new(event_type, Bubbles::kNo, Cancelable::kYes, ComposedMode::kScoped, clock.Now());
        native.SetTrusted(true);
        EventRef::new(native)
    }
    /// The frame's user activation (LocalFrame::HasStickyUserActivation,
    /// HasTransientUserActivation) for the media elements' autoplay policy.
    pub(crate) fn MediaUserActivation(&self) -> webapi_html::html_media_element::UserActivation {
        match self.native_store.FrameInteraction() {
            Some(frame) => {
                let query = frame.engine.Query();
                webapi_html::html_media_element::UserActivation {
                    has_been_active: query.HasStickyUserActivation(),
                    is_active: query.HasTransientUserActivation(),
                }
            }
            None => Default::default(),
        }
    }

    pub(crate) fn BindAbortTaskScheduler(&self, scheduler: window_store::AbortTaskScheduler) {
        self.native_store.BindScheduler(scheduler);
    }
    /// The Window's posted-message task source (MessagePort's accept
    /// tasks).
    pub(crate) fn BindPostedMessageTaskRunner(&self, runner: window_store::PostedMessageTaskRunner) {
        self.window_store.BindPostedMessageTaskRunner(runner);
    }
    /// The Window's web scheduling task queues (scheduler.postTask / yield).
    pub(crate) fn BindWebSchedulingTaskRunner(&self, runner: webapi_fetch::doors::WebSchedulingTaskRunner) {
        self.window_store.BindWebSchedulingTaskRunner(runner);
    }
    pub(crate) fn BindWindowTaskRunner(&self, runner: webapi_fetch::window_fetch::WindowTaskRunner) {
        self.window_store.BindStorageTaskRunner(runner.clone());
        self.window_store.BindWindowTaskRunner(runner);
    }

    pub(crate) fn SupplementsNeedBeginFrame(&self) -> bool {
        self.supplements.iter().any(|s| s.needs_begin_frame())
    }

    pub(crate) fn BeginFrameForSupplements(&self, time: std::time::Instant) {
        for supplement in &*self.supplements {
            supplement.begin_frame(time);
        }
    }

    pub(crate) fn BindWorkerThreadHost(&self, environment: webapi_fetch::doors::WorkerEnvironment) {
        let _ = self.window_store.worker_environment.set(environment);
    }

    pub fn EventListenerInterest(&self) -> DOMEventListenerInterest {
        DOMEventListenerInterest::new(
            self.document.borrow().GetDocument().RootHandle(),
            self.listeners.clone(),
            self.event_handler_registry.clone(),
        )
        .WithAttributeListeners(self.event_handler_attributes.ApplyCallback())
    }

    /// Document's original SelectorQuery cache, shared with native consumers.
    pub fn SelectorQueryOwner(
        &self,
    ) -> Rc<RefCell<style::selector_document::SelectorDocumentState>> {
        self.selector_service.clone()
    }
}

// The bindings' remaining modules: the embedder API, the generated
// registry and constructors, the host tables, the DOMException records, the
// prototype selection, the host-intercepted properties, the host calls
// (the generated member functions' typed calls) and the invocation.
mod collection_table;
mod named_collections;
mod dom_exception_records;
mod embedder;
mod generated;
pub use generated::set_binding_table_allocator;
mod host_properties;
mod invocation;
mod member_calls;
mod prototypes;
use generated::{
    DispatchGeneratedGetter, DispatchGeneratedMember, GeneratedBindings, GeneratedInterfaces,
    GeneratedOperation, GetterPlan, IDLArea, NodeImplements, NodeImplementsIn,
};
/// The realm's registration entry of an interface (the entry a generated
/// member function names).
pub(crate) use generated::RealmInterface;
use host_properties::{
    CollectionDispatchInterface, CollectionInterfaceName, is_event_handler, is_method,
};

impl Drop for DOMJavaScriptBindings {
    fn drop(&mut self) {
        (self.operations.destroy_context)(self);
    }
}

impl DOMJavaScriptBindings {
    fn DestroyContext(&self) {
        let modules = if Rc::ptr_eq(&self.native_store, &self.window_store) {
            &*self.supplements
        } else {
            &[]
        };
        self.native_store.ContextDestroyed(modules);
    }
}

impl JavaScriptHostBindings for DOMJavaScriptBindings {
    fn ExceptionHandler(&self) -> Option<javascript::javascript_runtime::HostExceptionHandler> {
        self.event_handler_attributes.Apply();
        let target = self.listeners.borrow().get(&0)?.clone();
        let store = self.window_store.clone();
        Some(Box::new(move |runtime, value, diagnostic| {
            store.DispatchErrorEvent(runtime, &target, value, diagnostic)
        }))
    }

    fn NativeObject(&self, id: HostObjectId) -> Option<Rc<dyn std::any::Any>> {
        self.native_store.NativeObject(id).or_else(|| {
            self.services
                .events
                .borrow()
                .NativeEvent(id)
                .map(|event| Rc::new(event) as Rc<dyn std::any::Any>)
        })
    }
    /// The Window's platform objects in structured serialization
    /// (`script_value_serializer`).
    fn ScriptValueSerializerDelegate(
        &self,
    ) -> Option<
        Rc<dyn javascript::serialized_script_value::script_value_serializer::ScriptValueSerializerDelegate>,
    > {
        Some(Rc::new(script_value_serializer::WindowScriptValueSerializer::new(self)))
    }
    fn NativeObjectOwnerIdentity(
        &self,
    ) -> Option<javascript::javascript_runtime::HostObjectOwnerIdentity> {
        Some(javascript::javascript_runtime::HostObjectOwnerIdentity(
            self.document.borrow().GetDocument().RootHandle().Identity(),
        ))
    }
    /// The Document this namespace's node wrappers name nodes of, as the
    /// port another Document's bindings use (`cross_document`).
    fn NativeDocumentOwner(&self) -> Option<Rc<dyn std::any::Any>> {
        Some(self.cross_document.clone())
    }
    fn DocumentHostObjectId(&self) -> Option<HostObjectId> {
        let owner = self.document.borrow();
        Some(owner.GetDocument().Node(owner.GetDocument().Root()).Id())
    }
    fn ObserveDocumentProperties(
        &self,
        id: HostObjectId,
        observer: &Rc<dyn Fn(&str, bool)>,
    ) -> Option<&'static str> {
        let owner = self.document.borrow();
        let doc = owner.GetDocument();
        (id == doc.Node(doc.Root()).Id() && doc.ObserveNamedItems(observer))
            .then_some(document_properties::GET_NAMED_PROPERTY)
    }
    fn BindTaskAttributionTracker(
        &mut self,
        tracker: Rc<dom_values::task_attribution::TaskAttributionTracker>,
    ) {
        if let Some(old) = self.task_attribution_tracker.get() {
            assert!(Rc::ptr_eq(old, &tracker), "same Window/VM task tracker");
        } else {
            assert!(self.task_attribution_tracker.set(tracker).is_ok());
        }
    }
    fn ArgumentPolicy(
        &self,
        _receiver: HostObjectId,
        member: &str,
    ) -> javascript::javascript_runtime::HostArgumentPolicy {
        use javascript::javascript_runtime::HostArgumentPolicy as P;
        match member {
            "execCommand" => P::NativeIdentity,
            member if member.starts_with("__trustedTypes") => P::NativeIdentity,
            "__navigationCreateNavigateEvent" => P::NativeIdentity,
            member if member.starts_with("__navigation") => P::Identity,
            // Window / MessagePort postMessage: the transfer list names the
            // ArrayBuffers themselves (PostMessageHelper::
            // SerializeMessageByMove detaches them).
            "postMessage" => P::ValuesKeepingBuffers,
            // structuredClone(value, {transfer}): the value and the
            // transfer list's ArrayBuffers keep their identity (the
            // transferred buffers are detached).
            "structuredClone" => P::ValuesKeepingBuffers,
            _ => P::Values,
        }
    }
    /// A generated member function's arguments: its host member's policy
    /// (Document.execCommand's value keeps its native identity).
    fn BindingArgumentPolicy(
        &self,
        receiver: HostObjectId,
        member: HostBindingMember,
    ) -> javascript::javascript_runtime::HostArgumentPolicy {
        webapi_bindings::binding_member::BindingMemberRef::From(member).map_or(
            javascript::javascript_runtime::HostArgumentPolicy::Values,
            |binding| self.ArgumentPolicy(receiver, binding.HostMember()),
        )
    }
    /// The generated bootstrap's member function of `interface`'s member
    /// at `member` (javascript's `__idlMember`): the realm's registration
    /// entry of the interface (`generated::RealmInterface`), validated
    /// against the member's kind.
    fn BindingMember(
        &self,
        interface: &str,
        member: u32,
        kind: HostBindingKind,
    ) -> Option<HostBindingMember> {
        let entry = self.services.host.web_api.interface(interface)?;
        webapi_bindings::binding_member::BindingMemberOf(entry, member, kind)
    }
    fn ObjectTraceSource(
        &self,
    ) -> Option<Rc<dyn javascript::javascript_runtime::HostObjectTraceSource>> {
        Some(self.host_graph.clone())
    }

    /// The generated bootstrap's `install(name, prototype)`
    /// (javascript's `__idlInstall`): the realm's interface prototype
    /// objects by interface name, which `PrototypeFor` answers.
    fn InstallInterfacePrototype(&mut self, name: &str, prototype: JavaScriptValue) {
        self.prototypes.insert(name.to_owned(), prototype);
    }
    /// The generated bootstrap's `wrap(name, function)` (javascript's
    /// `__idlRegister`): the realm-original functions the host and its
    /// areas call where Blink calls the C++ method directly.
    fn RegisterBindingFunction(&mut self, name: &str, value: JavaScriptFunction) {
        if name == "__callEventHandler" {
            self.native_store.BindHandlerWrapper(&value);
        }
        if name == "__compileEventHandler" {
            self.event_handler_attributes.BindCompiler(&value);
        }
        if name == "__jsonParse"
            || name == "__jsonStringify"
            || name == "__streamsArrayBuffer"
            || (crate::modules::URLPattern::AVAILABLE && name == "__urlPatternRegExp")
        {
            self.native_store.BindScriptJSON(name, &value);
            if !Rc::ptr_eq(&self.native_store, &self.window_store) {
                self.window_store.BindScriptJSON(name, &value);
            }
        }
        if name == "__fetchRequest" {
            self.window_store.BindFetchRequestConstructor(&value);
        }
        if name == "__eventTargetAddListener" || name == "__eventTargetRemoveListener" {
            self.window_store
                .BindEventTargetListenerOperation(name, &value);
        }
        if name == "__deliverMutationObserver" {
            self.native_mutation_observers.BindScriptDelivery(&value);
        }
        if name == "__eventState" {
            *self.services.event_state.borrow_mut() = Some(value.clone());
        }
        self.method_wrappers.insert(name.to_owned(), value);
    }
    // cpp: webapi/dom_bindings.cc:243-264
    fn GlobalNames(&self) -> Vec<String> {
        GLOBAL_NAMES.iter().map(|name| (*name).into()).collect()
    }

    // The invocation (`invocation`): a generated member function's typed
    // call (`member_calls`) or a host-intercepted property
    // (`host_properties`), each remaining hand-written arm listed in
    // crates/script/webapi/README.md with what replaces it.
    fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        self.PrepareHostInvocation(call)
    }

    fn InvokeWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        self.InvokeHostWithRuntime(call, runtime)
    }

    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
        self.InvokeHost(call)
    }

    fn IsHTMLDDA(&self, id: HostObjectId) -> bool {
        self.collections.borrow().get(&id).is_some_and(|collection| collection.kind == "all")
    }

    fn IndexedAndNamedProperties(
        &self, id: HostObjectId,
    ) -> Option<javascript::javascript_runtime::HostIndexedAndNamedProperties> {
        self.CollectionHandlers(id)
    }

    fn UsesOrdinaryProperties(&self, id: HostObjectId) -> bool {
        self.UsesOrdinaryHostProperties(id)
    }

    /// The wrapper's per-context interface prototype (`prototypes`).
    fn PrototypeFor(&mut self, id: HostObjectId) -> HostResult {
        self.WrapperInterface(id)
            .and_then(|name| self.prototypes.get::<str>(&name).cloned())
            .map_or_else(Self::unhandled, |value| {
                Self::value(HostValue::JavaScriptValue(value))
            })
    }
}

#[cfg(test)]
mod tests;
