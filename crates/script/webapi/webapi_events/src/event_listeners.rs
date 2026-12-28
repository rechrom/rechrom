//! Web IDL callback storage for the translated EventTarget listener owner
//! (moved from crates/script/webapi/webapi/src/dom_bindings/event_listeners.rs and
//! the listener records of dom_bindings.rs).
//!
//! Chromium: core/dom/events/event_target.cc:453-839,960-1096;
//! bindings/core/v8/js_event_listener.h:30-45. Registration flags, snapshots,
//! removal and dispatch ordering belong exclusively to EventTarget. This
//! adapter retains only callback identity and the existing binding trace edge.
//!
//! Listener invocation borrows the callback's original ScriptState and the live
//! runtime through `event_listener_invocation`; native AbortSignal owns its
//! algorithms and the registry's weak-key entries in the facade's abort
//! bindings, reached through `ListenerBindingGraph`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::{any::Any, rc::Weak};

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use interaction::events::{
    EventHandlerRegistryTarget, EventHandlerRegistryTargets, EventListener,
    EventListenerRef, EventRef, EventTarget, EventTargetHost, EventTargetKind, ExecutionContext,
    RegisteredEventListener, ScriptForbiddenScope, TaskAttributionState,
};
use javascript::javascript_runtime::{HostObjectId, JavaScriptFunction};

pub type ListenerTargets = Rc<RefCell<HashMap<HostObjectId, Rc<EventTarget>>>>;

/// The binding host graph's listener edges (the facade's DOMHostGraph and
/// its native abort bindings). Cross-area wiring owned by the facade: the
/// graph traces every binding area's objects, not only Event listeners.
pub trait ListenerBindingGraph {
    /// Roots the VM callback cells of these reference slots until the
    /// returned guard drops.
    fn KeepListenerCallbackCells(self: Rc<Self>, cells: Vec<u64>) -> Box<dyn Any>;
    /// Clears every listener callback reference owned by this target.
    fn ClearListenerCallbackReferences(&self, owner: HostObjectId);
    /// Releases the traced callback edge of one listener reference slot.
    fn ReleaseListenerCallbackReference(&self, owner: HostObjectId, slot: u64);
    /// AbortSignal::AddAlgorithm for an `addEventListener({signal})` entry.
    fn RegisterListenerAbortAlgorithm(
        &self,
        listener: &EventListenerRef,
        handle: Rc<dyn std::any::Any>,
    );
}

#[derive(Clone)]
pub enum ListenerCallback {
    // Window/global targets live for the realm. Native DOM targets instead
    // own their callback through the engine-traced owner cell.
    Rooted(JavaScriptFunction),
    Traced(javascript::javascript_runtime::WeakJavaScriptFunction),
    /// An event handler content attribute's handler
    /// (JSEventHandlerForContentAttribute): it resolves once compiled.
    ContentAttribute(Rc<crate::event_handler_attributes::ContentAttributeHandler>),
}
impl ListenerCallback {
    pub fn Resolve(&self) -> Option<JavaScriptFunction> {
        match self {
            Self::Rooted(callback) => Some(callback.clone()),
            Self::Traced(callback) => callback.Upgrade(),
            Self::ContentAttribute(handler) => handler.Compiled()?.Resolve(),
        }
    }
    /// Whether the callback is held through the bindings' traced owner cell
    /// (whose reference the listener's removal releases).
    pub fn IsTraced(&self) -> bool {
        match self {
            Self::Rooted(_) => false,
            Self::Traced(_) => true,
            Self::ContentAttribute(handler) => {
                handler.Compiled().is_some_and(|compiled| compiled.IsTraced())
            }
        }
    }
    pub fn ContentAttributeHandler(
        &self,
    ) -> Option<&Rc<crate::event_handler_attributes::ContentAttributeHandler>> {
        match self {
            Self::ContentAttribute(handler) => Some(handler),
            _ => None,
        }
    }
    pub fn Matches(&self, callback: &JavaScriptFunction) -> bool {
        self.Resolve().as_ref() == Some(callback)
    }
}

pub struct Listener {
    pub target: HostObjectId,
    pub callback: ListenerCallback,
    pub reference_slot: u64,
    pub attribute: bool,
    pub context: Option<javascript::javascript_runtime::JavaScriptCallbackContext>,
    /// The registering Window's native binding owner (the facade's abort
    /// bindings), read back through `Bindings`.
    bindings: Weak<dyn Any>,
    current_context: Rc<RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>>,
}

impl Listener {
    pub fn new(
        target: HostObjectId,
        callback: ListenerCallback,
        reference_slot: u64,
        attribute: bool,
        context: Option<javascript::javascript_runtime::JavaScriptCallbackContext>,
        current_context: Rc<
            RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>,
        >,
        bindings: Weak<dyn Any>,
    ) -> Self {
        Self {
            target,
            callback,
            reference_slot,
            attribute,
            context,
            current_context,
            bindings,
        }
    }

    pub fn From(listener: &dyn EventListener) -> &Self {
        (listener as &dyn Any)
            .downcast_ref()
            .expect("DOM callback binding")
    }

    /// The registering Window's native binding owner, if it is alive.
    pub fn Bindings<T: Any>(&self) -> Option<Rc<T>> {
        self.bindings.upgrade()?.downcast::<T>().ok()
    }

    /// JSEventHandlerForContentAttribute::GetListenerObject
    /// (js_event_handler_for_content_attribute.cc:55-66): compile a content
    /// attribute handler that has never tried to compile, in the invoking
    /// runtime. Other listeners are already their callback.
    pub fn EnsureCompiled(
        &self,
        runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
        report: &mut dyn FnMut(
            &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
            &javascript::javascript_runtime::HostValue,
        ),
    ) {
        if let Some(handler) = self.callback.ContentAttributeHandler() {
            if handler.NeedsCompile() {
                handler.GetCompiledHandler(self.target, self.reference_slot, runtime, report);
            }
        }
    }

    /// JSEventHandler::IsOnBeforeUnloadEventHandler: a content attribute
    /// handler carries its type; an IDL-set handler of a `beforeunload`
    /// listener is the Window's OnBeforeUnloadEventHandler attribute
    /// (window_event_handlers.idl), the only one of that type.
    pub fn IsOnBeforeUnloadEventHandler(&self, event_type: &str) -> bool {
        use crate::event_handler_attributes::HandlerType;
        self.attribute
            && self.callback.ContentAttributeHandler().map_or(
                event_type == "beforeunload",
                |handler| handler.Type() == HandlerType::kOnBeforeUnloadEventHandler,
            )
    }
}

impl EventListener for Listener {
    fn ScriptBindingIdentity(&self) -> Option<u64> {
        // An uncompiled (or uncompilable) content attribute handler has no
        // traced callback cell yet.
        if self.callback.ContentAttributeHandler().is_some() && !self.callback.IsTraced() {
            return None;
        }
        Some(self.reference_slot)
    }
    fn Invoke(&self, _: Option<&dyn ExecutionContext>, _: &EventRef) {
        panic!("DOM JavaScript callbacks require the live scoped runtime invoker")
    }

    fn Matches(&self, other: &dyn EventListener) -> bool {
        let Some(other) = (other as &dyn Any).downcast_ref::<Self>() else {
            return false;
        };
        // EventListener::Matches' identity (an uncompiled content attribute
        // handler has no callback to compare yet).
        if std::ptr::eq(self, other) {
            return true;
        }
        // JSEventListener and JSEventHandler are distinct native classes even
        // when they reference the same callback object.
        self.attribute == other.attribute
            && self
                .callback
                .Resolve()
                .is_some_and(|callback| other.callback.Matches(&callback))
    }

    fn IsEventHandler(&self) -> bool {
        self.attribute
    }
    fn IsJSBasedEventListener(&self) -> bool {
        true
    }
    fn BelongsToTheCurrentWorld(&self, context: Option<&dyn ExecutionContext>) -> bool {
        let Some(listener) = self.context.as_ref() else {
            return false;
        };
        if let Some(current) = self.current_context.borrow().as_ref() {
            return listener.ContextIsValid()
                && current.Identity() == listener.Identity()
                && current.WorldId() == listener.WorldId();
        }
        context.is_some_and(|context| context.IsWindow() && context.IsParsingDocument())
            && listener.WorldId() == 0
    }
}

pub type NativeEventContext = Rc<RefCell<Weak<RefCell<DOM>>>>;
struct ListenerContext {
    document: Weak<RefCell<DOM>>,
    window: Option<NativeEventContext>,
}
impl ListenerContext {
    fn Document(&self) -> Option<Rc<RefCell<DOM>>> {
        self.window.as_ref().map_or_else(
            || self.document.upgrade(),
            |window| window.borrow().upgrade(),
        )
    }
}
impl ExecutionContext for ListenerContext {
    fn IsParsingDocument(&self) -> bool {
        self.Document().is_some_and(|owner| {
            owner
                .borrow()
                .GetDocument()
                .GetDocumentParser()
                .is_some_and(|parser| parser.IsParsing())
        })
    }
    fn IsContextDestroyed(&self) -> bool {
        self.Document()
            .is_none_or(|owner| owner.borrow().GetDocument().IsContextDestroyed())
    }
    fn IsWindow(&self) -> bool {
        true
    }
    fn IsInFencedFrameTree(&self) -> bool {
        false
    }
    fn DeprecateUnloadOptOutEnabled(&self) -> bool {
        false
    }
    fn UnloadFeatureEnabled(&self) -> bool {
        true
    }
}

struct ListenerTargetHost {
    context: Rc<ListenerContext>,
    graph: Option<Weak<dyn ListenerBindingGraph>>,
    id: HostObjectId,
    registry: std::cell::OnceCell<EventHandlerRegistryTarget>,
    signal: Option<Weak<interaction::abort::AbortSignal>>,
    native_other: bool,
}
struct NoScriptScope;
impl ScriptForbiddenScope for NoScriptScope {}

impl EventTargetHost for ListenerTargetHost {
    fn BeginNavigationEventTiming(&self, _: &EventRef) -> Box<dyn Any> {
        Box::new(())
    }
    fn InterfaceName(&self) -> &str {
        if self.signal.is_some() {
            return "AbortSignal";
        }
        if self.native_other {
            return "EventTarget";
        }
        if self.id == 0 {
            "Window"
        } else {
            "Node"
        }
    }
    fn GetExecutionContext(&self) -> Option<Rc<dyn ExecutionContext>> {
        (!self.context.IsContextDestroyed())
            .then(|| self.context.clone() as Rc<dyn ExecutionContext>)
    }
    fn Kind(&self) -> EventTargetKind {
        if self.signal.is_some() || self.native_other {
            return EventTargetKind::Other;
        }
        if self.id == 0 {
            EventTargetKind::Window
        } else {
            EventTargetKind::Node
        }
    }
    fn IsMainSequence(&self) -> bool {
        true
    }
    fn ClearCurrentTargetAfterDispatchEnabled(&self) -> bool {
        true
    }
    fn IsLocalDOMWindow(&self) -> bool {
        self.id == 0
    }
    fn IsDocumentNode(&self) -> bool {
        let Some(owner) = self.context.Document() else {
            return false;
        };
        let owner = owner.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(self.id)
            .is_some_and(|node| document.Node(node).Type() == DOMNodeType::kDocument)
    }
    fn IsDocumentElement(&self) -> bool {
        self.IsTopLevelElement(false)
    }
    fn IsDocumentBody(&self) -> bool {
        self.IsTopLevelElement(true)
    }
    fn KeepAliveListeners(&self, listeners: &[EventListenerRef]) -> Box<dyn Any> {
        // Root the actual VM callbacks, including once/removed entries, before
        // EventTarget can revoke traced native edges and enter author script.
        let cells = self.graph.as_ref().and_then(Weak::upgrade).map(|graph| {
            graph.KeepListenerCallbackCells(
                listeners
                    .iter()
                    .filter_map(|listener| listener.ScriptBindingIdentity())
                    .collect(),
            )
        });
        Box::new((
            cells,
            listeners
                .iter()
                .filter(|listener| listener.IsJSBasedEventListener())
                .filter_map(|listener| Listener::From(listener.as_ref()).callback.Resolve())
                .collect::<Vec<_>>(),
        ))
    }
    fn AddedEventListener(&self, event_type: &str, registered: &RegisteredEventListener) {
        if let Some(signal) = self.signal.as_ref() {
            if let Some(signal) = signal.upgrade() {
                signal.ListenerChanged(event_type, true);
            }
            return;
        }
        if self.native_other {
            return;
        }
        self.registry
            .get()
            .expect("retained target registry")
            .DidAddEventHandler(event_type, &registered.Options());
    }
    fn WillRemoveAllEventListeners(&self) {
        if self.id != 0 {
            if let Some(graph) = self.graph.as_ref().and_then(Weak::upgrade) {
                graph.ClearListenerCallbackReferences(self.id);
            }
        }
        if self.id != 0 && self.signal.is_none() && !self.native_other {
            self.registry
                .get()
                .expect("retained target registry")
                .DidRemoveAllEventHandlers();
        }
    }
    fn DidRemoveAllEventListeners(&self) {
        if self.id == 0 {
            if let Some(graph) = self.graph.as_ref().and_then(Weak::upgrade) {
                graph.ClearListenerCallbackReferences(self.id);
            }
        }
        if let Some(signal) = self.signal.as_ref() {
            if let Some(signal) = signal.upgrade() {
                signal.ListenerChanged("abort", false);
            }
            return;
        }
        if self.native_other {
            return;
        }
        if self.id == 0 {
            self.registry
                .get()
                .expect("retained target registry")
                .DidRemoveAllEventHandlers();
        }
    }
    fn RemovedEventListener(&self, event_type: &str, registered: &RegisteredEventListener) {
        if let Some(signal) = self.signal.as_ref() {
            if let Some(signal) = signal.upgrade() {
                signal.ListenerChanged(event_type, false);
            }
        } else if !self.native_other {
            self.registry
                .get()
                .expect("retained target registry")
                .DidRemoveEventHandler(event_type, &registered.Options());
        }
        if let (Some(graph), Some(listener)) = (self.graph.as_ref().and_then(Weak::upgrade), registered.Callback()) {
            if listener.IsNativeEventListener() {
                return;
            }
            let listener = Listener::From(listener.as_ref());
            if listener.callback.IsTraced() {
                graph.ReleaseListenerCallbackReference(listener.target, listener.reference_slot);
            }
        }
    }
    fn RegisterAbortAlgorithm(
        &self,
        listener: EventListenerRef,
        handle: Rc<dyn std::any::Any>,
    ) {
        let graph = self.graph.as_ref().and_then(Weak::upgrade).expect("live binding graph");
        graph.RegisterListenerAbortAlgorithm(&listener, handle);
    }
    fn EnterScriptForbiddenScope(&self) -> Box<dyn ScriptForbiddenScope> {
        // These Web IDL bindings cannot register native animation-trigger
        // callbacks; EventTarget's script-forbidden pass has no such entries.
        Box::new(NoScriptScope)
    }
    fn PostEventTask(&self, _: u32, _: Box<dyn FnOnce()>) {
        panic!("queued DOM events require the Document task-runner port")
    }
    fn CaptureCurrentTaskState(&self) -> Option<Rc<TaskAttributionState>> {
        None
    }
}

impl ListenerTargetHost {
    fn IsTopLevelElement(&self, body: bool) -> bool {
        let Some(owner) = self.context.Document() else {
            return false;
        };
        let owner = owner.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(self.id) else {
            return false;
        };
        let root = document
            .Node(index)
            .OwnerDocumentNode()
            .and_then(|owner| document.FindNodeById(owner.Id()))
            .and_then(|doc| {
                document
                    .Node(doc)
                    .Children()
                    .iter()
                    .copied()
                    .find(|&child| document.Node(child).Type() == DOMNodeType::kElement)
            });
        root.is_some_and(|root| {
            if !body {
                root == index
            } else {
                document
                    .Node(root)
                    .Children()
                    .iter()
                    .copied()
                    .find(|&child| {
                        document.Node(child).IsHTMLElement("body")
                            || document.Node(child).IsHTMLElement("frameset")
                    })
                    == Some(index)
            }
        })
    }
}

/// The resolved options of addEventListener (event_target.cc:575-600
/// AddEventListenerInternal): capture, once, passive and
/// AddEventListenerOptions.signal (add_event_listener_options.idl), an
/// AbortSignal `signal_from_value` reads, possibly lent from another host
/// namespace.
pub fn ResolveListenerOptions(
    options: crate::bindings::ListenerOptions,
    signal_from_value: &dyn Fn(
        &javascript::javascript_runtime::HostValue,
    ) -> Option<Rc<interaction::abort::AbortSignal>>,
) -> webapi_bindings::idl::IDLResult<
    interaction::events::AddEventListenerOptionsResolved,
> {
    use interaction::events::AddEventListenerOptionsResolved;
    use javascript::javascript_runtime::HostValue;
    let mut resolved = AddEventListenerOptionsResolved::new();
    resolved.setCapture(options.capture);
    if let Some(once) = options.once {
        resolved.setOnce(once);
    }
    if let Some(passive) = options.passive {
        resolved.setPassive(passive);
    }
    if let Some(signal) = options
        .signal
        .filter(|signal| !matches!(signal, HostValue::Undefined(_) | HostValue::Null(_)))
    {
        let Some(signal) = signal_from_value(&signal) else {
            return Err(webapi_bindings::idl::IDLException::TypeError(
                "Failed to execute 'addEventListener' on 'EventTarget': Failed to read the 'signal' property from 'AddEventListenerOptions': Failed to convert value to 'AbortSignal'.".into(),
            ));
        };
        resolved.setSignal(signal);
    }
    Ok(resolved)
}

pub fn HasBlockingListener(target: &EventTarget, kind: &str) -> bool {
    target.GetEventListeners(kind).is_some_and(|listeners| {
        listeners
            .borrow()
            .iter()
            .any(|listener| !listener.Removed() && !listener.Passive())
    })
}

pub fn CreateGenericTarget(
    document: NativeEventContext,
    graph: Weak<dyn ListenerBindingGraph>,
    id: u64,
) -> Rc<interaction::events::EventTargetImpl> {
    interaction::events::EventTargetImpl::new(Rc::new(
        ListenerTargetHost {
            context: Rc::new(ListenerContext {
                document: Weak::new(),
                window: Some(document),
            }),
            graph: Some(graph),
            id,
            registry: Default::default(),
            signal: None,
            native_other: true,
        },
    ))
}

pub fn CreateAbortTarget(
    id: u64,
    document: NativeEventContext,
    graph: Weak<dyn ListenerBindingGraph>,
    signal: Weak<interaction::abort::AbortSignal>,
) -> Rc<EventTarget> {
    EventTarget::new(Rc::new(ListenerTargetHost {
        context: Rc::new(ListenerContext {
            document: Weak::new(),
            window: Some(document),
        }),
        graph: Some(graph),
        id,
        registry: Default::default(),
        signal: Some(signal),
        native_other: false,
    }))
}

/// The EventTarget of a Node (or, for id 0, the Window) of this Document,
/// bound to the frame's EventHandlerRegistry (LocalFrame::
/// GetEventHandlerRegistry: the local root's, shared by its frames) as a
/// target of `document_node`, the Document's own node. `window` is the
/// Window's native event context (id 0 only).
pub fn CreateListenerTarget(
    id: HostObjectId,
    document: &Rc<RefCell<DOM>>,
    document_node: dom::Node,
    window: Option<NativeEventContext>,
    graph: impl Into<Option<Weak<dyn ListenerBindingGraph>>>,
    registry: &Rc<EventHandlerRegistryTargets>,
) -> Rc<EventTarget> {
    let host = Rc::new(ListenerTargetHost {
        context: Rc::new(ListenerContext {
            document: Rc::downgrade(document),
            window,
        }),
        graph: graph.into(),
        id,
        registry: std::cell::OnceCell::new(),
        signal: None,
        native_other: false,
    });
    let target = EventTarget::new(host.clone());
    assert!(host
        .registry
        .set(registry.BindTargetWithNodeId(
            &target.AsEventTargetRef(),
            document_node,
            (id != 0).then_some(id),
        ))
        .is_ok());
    target
}

/// core/dom/events/native_event_listener.h:15-26. No ScriptState or
/// JavaScript callback is needed. EventTarget owns the callback and applies
/// the same ordering, capture and cancellation rules as for JS listeners.
pub struct NativeEventListener<F>(pub F);

impl<F: Fn(&EventRef) + 'static> EventListener for NativeEventListener<F> {
    fn Matches(&self, other: &dyn EventListener) -> bool {
        self.Identity() == other.Identity()
    }
    fn IsNativeEventListener(&self) -> bool {
        true
    }
    fn Invoke(&self, _: Option<&dyn ExecutionContext>, event: &EventRef) {
        (self.0)(event);
    }
}

/// The WebAPI EventTarget table for a Document without a script realm.
/// Scripted Documents already have this table in their Window bindings.
pub struct NativeEventListeners(DOMEventListenerInterest);

impl NativeEventListeners {
    pub fn Bind(
        document: &Rc<RefCell<DOM>>,
        registry: Rc<EventHandlerRegistryTargets>,
        interaction: &interaction::Interaction<'_>,
    ) -> Self {
        let root = document.borrow().GetDocument().RootHandle();
        let targets = ListenerTargets::default();
        let interest = DOMEventListenerInterest::new(root, targets.clone(), registry);
        interaction.Bind(interaction::mutation::InteractionBinding::NativeEventListeners {
            interest: Rc::new(interest.clone()),
            dispatch: Rc::new(move |step, _, _| {
                let target = targets.borrow().get(&step.current_target_node_id).cloned();
                if let Some(target) = target {
                    target.FireEventListeners(step.event);
                }
                Default::default()
            }),
        });
        Self(interest)
    }

    pub fn Target(&self, document: &Rc<RefCell<DOM>>, id: HostObjectId) -> Rc<EventTarget> {
        self.0.listeners.borrow_mut().entry(id).or_insert_with(|| {
            CreateListenerTarget(id, document, self.0.document, None, None, &self.0.registry)
        }).clone()
    }
}

/// Read-only access to the original Document's live listener registrations.
/// Retaining this port does not borrow the JavaScript bindings across dispatch
/// or freeze registrations before synchronous listener reentry.
#[derive(Clone)]
pub struct DOMEventListenerInterest {
    document: dom::Node,
    listeners: ListenerTargets,
    registry: Rc<EventHandlerRegistryTargets>,
    /// Applies the Document's pending event handler content attribute
    /// changes (ParseAttribute's SetAttributeEventListener) before a
    /// listener query reads the targets.
    attribute_listeners: Option<Rc<dyn Fn()>>,
}

impl DOMEventListenerInterest {
    pub fn new(
        document: dom::Node,
        listeners: ListenerTargets,
        registry: Rc<EventHandlerRegistryTargets>,
    ) -> Self {
        Self {
            document,
            listeners,
            registry,
            attribute_listeners: None,
        }
    }
    /// `attribute_listeners` runs before each target query.
    pub fn WithAttributeListeners(mut self, attribute_listeners: Rc<dyn Fn()>) -> Self {
        self.attribute_listeners = Some(attribute_listeners);
        self
    }
    fn SyncAttributeListeners(&self) {
        if let Some(sync) = self.attribute_listeners.as_ref() {
            sync();
        }
    }
    /// Frame-wide source EventHandlerRegistry fact, updated by registration.
    /// This query is constant time and never inspects DOM or listener vectors.
    pub fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.registry.HasPointerRawUpdateEventHandlers()
    }
    pub fn DocumentIdentity(&self) -> dom::Node {
        self.document
    }

    // Chromium: core/dom/events/event_target.h:414-419;
    // core/dom/events/event_listener_map.cc:56-62.
    pub fn HasEventListeners(
        &self,
        document: dom::Node,
        target: HostObjectId,
        event_type: &str,
    ) -> bool {
        if document != self.document {
            return false;
        }
        self.SyncAttributeListeners();
        self.listeners
            .borrow()
            .get(&target)
            .is_some_and(|target| target.HasEventListenersForType(event_type))
    }

    // Chromium: core/dom/events/event_target.h:432-438;
    // core/dom/events/event_listener_map.cc:64-76.
    pub fn HasCapturingEventListeners(
        &self,
        document: dom::Node,
        target: HostObjectId,
        event_type: &str,
    ) -> bool {
        if document != self.document {
            return false;
        }
        self.SyncAttributeListeners();
        self.listeners
            .borrow()
            .get(&target)
            .is_some_and(|target| target.HasCapturingEventListeners(event_type))
    }
}

impl interaction::events::EventListenerInterest for DOMEventListenerInterest {
    fn HasPointerEventHandlers(&self) -> bool {
        self.SyncAttributeListeners();
        self.registry.HasPointerEventHandlers()
    }
    fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.SyncAttributeListeners();
        self.registry.HasPointerRawUpdateEventHandlers()
    }
    fn HasTouchEventHandlers(&self) -> bool {
        self.SyncAttributeListeners();
        self.registry.HasTouchEventHandlers()
    }
    fn HasBlockingTouchHandler(
        &self,
        document: dom::Node,
        target_node_id: u64,
    ) -> bool {
        self.SyncAttributeListeners();
        document == self.document
            && self
                .listeners
                .borrow()
                .get(&target_node_id)
                .is_some_and(|target| {
                    self.registry
                        .HasBlockingTouchHandler(&target.AsEventTargetRef())
                })
    }
    fn HasAttributeEventListener(
        &self,
        document: dom::Node,
        target_node_id: u64,
        event_type: &str,
    ) -> bool {
        if document != self.document {
            return false;
        }
        self.SyncAttributeListeners();
        self.listeners
            .borrow()
            .get(&target_node_id)
            .is_some_and(|target| target.GetAttributeEventListener(event_type).is_some())
    }
    fn HasEventListeners(
        &self,
        document: dom::Node,
        target_node_id: u64,
        event_type: &str,
    ) -> bool {
        DOMEventListenerInterest::HasEventListeners(self, document, target_node_id, event_type)
    }

    fn HasCapturingEventListeners(
        &self,
        document: dom::Node,
        target_node_id: u64,
        event_type: &str,
    ) -> bool {
        DOMEventListenerInterest::HasCapturingEventListeners(
            self,
            document,
            target_node_id,
            event_type,
        )
    }
}
