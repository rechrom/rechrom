//! The Window's native wrapper store (Blink's DOMDataStore plus the
//! ScriptWrappable trace graph and the ExecutionContext of one Window):
//! wrapper identities, trace publication, bound native events, the
//! AbortSignal context (Chromium core/dom/abort_signal.cc:45-443,
//! abort_signal_registry.cc:20-99) and the Window's script invocations.
//! The areas borrow it through their own store traits (each impl below
//! forwards to the store's own operations); the per-API state and logic
//! live in the areas.
use super::*;
use interaction::{
    default::core::dom::{
        abort_signal::{
            AbortSignal, AbortSignalContext, AbortSignalInvocation, AbortSignalTimeoutTask,
            AlgorithmHandle, CancellableAbortTask,
        },
        abort_signal_registry::{AbortSignalRegistry, AbortSignalRegistryObserver},
    },
    dispatch::{
        bindings::script_invocation::{ScriptNativeObject, Value},
        core::dom::events::{
            event::{EventClock, EventRef},
            event_listener::EventListenerRef,
            event_target::{EventTarget, ScopedEventListenerInvoker},
        },
    },
};
use javascript::javascript_runtime::{HostObjectTraceChange as C, WeakJavaScriptValue};
use std::{any::Any, collections::HashSet, rc::Weak};

// The Web Animations API's wiring (`webapi_animation`, group 9c).
mod animation_port;
mod close_watcher;
mod form_data;
mod navigation;
mod trusted_types;
// The Window area's members (`webapi_window::window_members`): History,
// Performance, Storage and MediaQueryList.
pub(super) use webapi_window::window_members::{
    PerformanceTimelineTaskRunner, WindowMembers, STORAGE_NAMED_MEMBERS,
};
use webapi_window::window_members::{WindowAreaState, WindowAreaStore};
// The Window's GPU (`webapi_webgpu::window_gpu`).
pub(super) use webapi_webgpu::window_gpu::WindowGPU;
use webapi_bindings::wrapper_store::NativeObjectStore;
// InputEvent's DataTransfer family (`webapi_events::data_transfer`).
pub(super) use webapi_events::data_transfer::WindowDataTransfer;
use webapi_events::data_transfer::DataTransferStore;
// The fetch area's Window members (`webapi_fetch::window_fetch`): fetch(),
// the body interfaces, XMLHttpRequest and messaging.
pub(super) use webapi_fetch::window_fetch::{
    PostedMessageTaskRunner, WindowFetch, XMLHttpRequestCompletion,
};
use webapi_fetch::window_fetch::{WindowEventInvocation, WindowFetchState, WindowFetchStore};

// Native script values and the Page timeout task door belong to the fetch
// area (`webapi_fetch`); the wrapper store below stays in the facade.
use webapi_fetch::script_value::{host, value};
pub(super) use webapi_fetch::doors::AbortTaskScheduler;
pub(super) struct WindowWrapperStore {
    self_: Weak<Self>,
    document: event_listeners::NativeEventContext,
    current_document_bindings: RefCell<Weak<WindowWrapperStore>>,
    graph: Weak<DOMHostGraph>,
    next_id: Rc<Cell<u64>>,
    classes: Rc<RefCell<HashMap<u64, &'static str>>>,
    listeners: ListenerTargets,
    events: Rc<RefCell<doors::BoundEvents>>,
    current_event: RefCell<Rc<RefCell<Option<HostValue>>>>,
    namespace: RefCell<WeakJavaScriptHostObjectNamespace>,
    realm: RefCell<WeakJavaScriptRealm>,
    clock: Option<Rc<dyn EventClock>>,
    scheduler: std::cell::OnceCell<AbortTaskScheduler>,
    exception: Rc<dyn Fn(&str, &str) -> HostValue>,
    objects: RefCell<HashMap<u64, Rc<dyn ScriptNativeObject>>>,
    identities: RefCell<HashMap<usize, u64>>,
    registry: std::cell::OnceCell<Rc<AbortSignalRegistry>>,
    handler_wrapper: RefCell<Option<JavaScriptFunction>>,
    foreign_bindings: RefCell<HashMap<usize, WeakJavaScriptValue>>,
    event_state: Rc<RefCell<Option<JavaScriptFunction>>>,
    destroyed: Cell<bool>,
    form_data_constructor: RefCell<Option<super::doors::FormDataConstructor>>,
    // The Window's Navigation owner and Trusted Types factories
    // (fetch area, `webapi_fetch`).
    navigation: webapi_fetch::navigation::NavigationState,
    // The Window area's state: History, Performance, Storage and the
    // MediaQueryLists (`webapi_window::window_members`).
    window: WindowAreaState,
    // The fetch area's state: fetch() loads, XMLHttpRequests, ports and the
    // realm's JSON (`webapi_fetch::window_fetch`).
    fetch: WindowFetchState,
    // The Window's GPU, created on the first navigator.gpu read (`gpu`).
    gpu: webapi_webgpu::window_gpu::WindowGPUState,
    // The DOM area's observers: the Page's targets door, the Window's
    // ResizeObserverController and the delivering step's runtime
    // (`webapi_dom::observers`).
    pub(super) observers: webapi_dom::observers::WindowObservers,
    trusted_types: webapi_fetch::trusted_types::TrustedTypesState,
    close_watcher_host: RefCell<Option<doors::CloseWatcherHost>>,
    // The Window's CustomElementRegistry (LocalDOMWindow::custom_elements_;
    // `webapi_html::custom_element_registry`).
    custom_elements: Rc<webapi_html::custom_element_registry::NativeCustomElementRegistry>,
    // The Window's Animation / KeyframeEffect / DocumentTimeline objects
    // (`webapi_animation::window_animations`, `animation_port`).
    animation: webapi_animation::WindowAnimationState,
}
impl WindowWrapperStore {
    pub(super) fn new(
        document: &Rc<RefCell<DOM>>,
        graph: &Rc<DOMHostGraph>,
        next_id: Rc<Cell<u64>>,
        classes: Rc<RefCell<HashMap<u64, &'static str>>>,
        listeners: ListenerTargets,
        events: Rc<RefCell<doors::BoundEvents>>,
        current_event: Rc<RefCell<Option<HostValue>>>,
        event_state: Rc<RefCell<Option<JavaScriptFunction>>>,
        clock: Option<Rc<dyn EventClock>>,
        exception: Rc<dyn Fn(&str, &str) -> HostValue>,
    ) -> Rc<Self> {
        let owner = Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            document: Rc::new(RefCell::new(Rc::downgrade(document))),
            current_document_bindings: RefCell::new(self_.clone()),
            graph: Rc::downgrade(graph),
            next_id,
            classes,
            listeners,
            events,
            current_event: RefCell::new(current_event),
            namespace: Default::default(),
            realm: Default::default(),
            clock,
            scheduler: Default::default(),
            exception,
            objects: Default::default(),
            identities: Default::default(),
            registry: Default::default(),
            handler_wrapper: Default::default(),
            foreign_bindings: Default::default(),
            event_state,
            destroyed: false.into(),
            form_data_constructor: Default::default(),
            navigation: Default::default(),
            window: Default::default(),
            fetch: Default::default(),
            gpu: Default::default(),
            observers: Default::default(),
            trusted_types: Default::default(),
            close_watcher_host: Default::default(),
            custom_elements: Default::default(),
            animation: Default::default(),
        });
        let observer: Rc<dyn AbortSignalRegistryObserver> = owner.clone();
        assert!(owner
            .registry
            .set(AbortSignalRegistry::new(Rc::downgrade(&observer)))
            .is_ok());
        owner
    }
    /// One task with the realm runtime on the Window's host task queue (the
    /// zero-delay task of the Page's timeout door); `false` before the door
    /// is bound.
    pub(super) fn PostWindowTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        let Some(schedule) = self.scheduler.get() else {
            return false;
        };
        schedule(0, false, task);
        true
    }
    pub(super) fn NativeFromValue<T: Any>(&self, v: &HostValue) -> Option<Rc<T>> {
        match v {
            HostValue::Object(v) => {
                let native: Rc<dyn Any> = self.objects.borrow().get(&v.id)?.clone();
                native.downcast().ok()
            }
            HostValue::Retained(..) => {
                webapi_bindings::native_reference::RetainedNativeOwner::<T>(v)
            }
            _ => None,
        }
    }
    fn Allocate(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id
            .set(id.checked_add(1).expect("native host identity"));
        id
    }
    fn Publish(&self, changes: impl IntoIterator<Item = C>) {
        if let Some(graph) = self.graph.upgrade() {
            graph.Publish(changes);
        }
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        self.identities
            .borrow_mut()
            .insert(object.ScriptIdentity(), id);
        if matches!(
            object.ScriptInterfaceName(),
            "AbortSignal"
                | "CloseWatcher"
                | "AbortController"
                | "EventTarget"
                | "History"
                | "Navigation"
                | "NavigationHistoryEntry"
                | "NavigationTransition"
                | "NavigationDestination"
                | "NavigationActivation"
                | "NavigationPrecommitController"
                | "NavigationDeferPageSwapController"
                | "NavigateEvent"
                | "FormData"
                | "Blob"
                | "File"
                | "URL"
                | "URLSearchParams"
                | "Request"
                | "Response"
                | "MediaQueryList"
                | "DataTransfer"
                | "DataTransferItemList"
                | "DataTransferItem"
                | "FileList"
                | "InputDeviceCapabilities"
                | "TrustedHTML"
                | "TrustedScript"
                | "TrustedScriptURL"
                | "TrustedTypePolicy"
                | "TrustedTypePolicyFactory"
                | "Headers"
                | "TextEncoder"
                | "TextDecoder"
                | "XMLHttpRequest"
                | "XMLHttpRequestUpload"
                | "Range"
                | "DOMRectReadOnly"
                | "DOMRect"
                | "DOMRectList"
                | "DOMTokenList"
                | "ValidityState"
                | "ElementInternals"
                | "CustomStateSet"
                | "TreeWalker"
                | "NodeIterator"
                | "MutationObserver"
                | "MutationRecord"
                | "XMLSerializer"
                | "DOMImplementation"
                | "StaticRange"
                | "Selection"
                | "IntersectionObserver"
                | "IntersectionObserverEntry"
                | "ResizeObserver"
                | "ResizeObserverEntry"
                | "ResizeObserverSize"
                | "MessageChannel"
                | "MessagePort"
                | "MessageEvent"
                | "Storage"
                | "IdleDeadline"
                | "Performance"
                | "PerformanceEntry"
                | "PerformanceMark"
                | "PerformanceMeasure"
                | "PerformanceEventTiming"
                | "PerformanceObserver"
                | "PerformanceObserverEntryList"
                | "GPU"
                | "CustomElementRegistry"
                | "NamedNodeMap"
                | "Attr"
                | "Animation"
                | "KeyframeEffect"
                | "DocumentTimeline"
        ) {
            self.classes
                .borrow_mut()
                .insert(id, object.ScriptInterfaceName());
        }
        if let Some(target) = object.EventTarget() {
            self.listeners.borrow_mut().insert(id, target);
        }
        self.objects.borrow_mut().insert(id, object);
        self.Publish([C::Object { id }]);
    }
    pub(super) fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 {
        if let Some(&id) = self.identities.borrow().get(&object.ScriptIdentity()) {
            return id;
        }
        let target_id = object.EventTarget().and_then(|target| {
            self.listeners
                .borrow()
                .iter()
                .find_map(|(id, stored)| Rc::ptr_eq(stored, &target).then_some(*id))
        });
        let id = target_id.unwrap_or_else(|| self.Allocate());
        self.StoreAt(id, object);
        id
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        self.TraceVisited(object, &mut HashSet::new());
    }
    fn TraceVisited(&self, object: Rc<dyn ScriptNativeObject>, visited: &mut HashSet<usize>) {
        if !visited.insert(object.ScriptIdentity()) {
            return;
        }
        let id = self.EnsureObject(object.clone());
        let mut slot = 0;
        object.VisitScriptValues(&mut |value| {
            let current = host(&value);
            match current {
                HostValue::JavaScriptValue(current) => {
                    self.Publish([C::ValueReference {
                        owner: id,
                        slot,
                        value: Some(current.clone()),
                    }]);
                    if let Some(weak) = current.Downgrade() {
                        webapi_fetch::script_value::SetTraced(&value, weak, "abort reason");
                    }
                }
                HostValue::Retained(..) => {
                    if let Some(reference) = webapi_bindings::native_reference::RetainedNativeReference(&current) {
                        let current = reference.BindingCell().clone();
                        self.Publish([C::ValueReference { owner: id, slot, value: Some(current.clone()) }]);
                        if let Some(weak) = current.Downgrade() {
                            webapi_fetch::script_value::SetTraced(&value, weak, "native script field");
                        }
                    }
                }
                HostValue::Object(target) => self.Publish([C::Reference {
                    owner: id,
                    slot,
                    target: Some(target.id),
                }]),
                _ => {}
            }
            slot += 1;
        });
        let mut natives = Vec::new();
        object.VisitNativeObjects(&mut |value| natives.push(value));
        self.FormDataNativeObjects(&object, &mut natives);
        self.InputDataTransferNativeObjects(&object, &mut natives);
        let mut targets = Vec::new();
        for native in natives {
            let foreign = self
                .foreign_bindings
                .borrow()
                .get(&native.ScriptIdentity())
                .cloned();
            if let Some(foreign) = foreign {
                self.Publish([C::ValueReference {
                    owner: id,
                    slot,
                    value: Some(
                        foreign.Upgrade().expect(
                            "foreign native source Member retains its original binding cell",
                        ),
                    ),
                }]);
                slot += 1;
            } else {
                targets.push(self.EnsureObject(native.clone()));
                self.TraceVisited(native, visited);
            }
        }
        self.Publish([C::ReferenceList {
            owner: id,
            targets: targets.into(),
        }]);
        object.VisitEphemerons(&mut |key, native| {
            let target = self.EnsureObject(native.clone());
            self.Publish([C::Ephemeron {
                owner: id,
                slot: key,
                entry: Some((key, target)),
            }]);
            self.TraceVisited(native, visited);
        });
    }
    pub(super) fn RebindForWindowReuse(
        &self,
        document: &Rc<RefCell<DOM>>,
        current: &Rc<WindowWrapperStore>,
    ) {
        assert!(
            !self.destroyed.get(),
            "reuse a live Window execution context"
        );
        *self.document.borrow_mut() = Rc::downgrade(document);
        *self.current_document_bindings.borrow_mut() = Rc::downgrade(current);
    }
    /// The Window's CustomElementRegistry.
    pub(super) fn CustomElementRegistry(
        &self,
    ) -> Rc<webapi_html::custom_element_registry::NativeCustomElementRegistry> {
        self.custom_elements.clone()
    }
    /// LocalDOMWindow::customElements: the registry's wrapper, which the
    /// Window keeps (its custom_elements_ member).
    pub(super) fn CustomElementRegistryValue(&self) -> HostResult {
        let id = self.EnsureObject(self.custom_elements.clone());
        self.Publish([C::Root {
            id,
            reason: webapi_window::window_members::WINDOW_OWNED_ROOT,
            rooted: !self.destroyed.get(),
        }]);
        HostResult {
            value: self.NativeValue(id),
            ..Default::default()
        }
    }
    pub(super) fn NativeContext(&self) -> event_listeners::NativeEventContext {
        self.document.clone()
    }
    pub(super) fn NativeValue(&self, id: u64) -> HostValue {
        self.NamespaceValue(HostValue::Object(HostObjectRef { id }))
    }
    /// `value`, whose object references are wrappers of this store, in the
    /// Window's namespace.
    pub(super) fn NamespaceValue(&self, value: HostValue) -> HostValue {
        self.namespace
            .borrow()
            .Upgrade()
            .expect("original native Window namespace")
            .Wrap(value)
    }
    pub(super) fn BindCurrentEvent(&self, slot: Rc<RefCell<Option<HostValue>>>) {
        *self.current_event.borrow_mut() = slot;
    }
    pub(super) fn BindRuntime(&self, realm: &JavaScriptRealm) {
        *self.realm.borrow_mut() = realm.Downgrade();
    }
    pub(super) fn BindNamespace(&self, namespace: &JavaScriptHostObjectNamespace) {
        *self.namespace.borrow_mut() = namespace.Downgrade();
    }
    pub(super) fn BindScheduler(&self, scheduler: AbortTaskScheduler) {
        assert!(self.scheduler.set(scheduler).is_ok());
    }
    pub(super) fn BindHandlerWrapper(&self, callback: &JavaScriptFunction) {
        *self.handler_wrapper.borrow_mut() = Some(callback.clone());
    }
    pub(super) fn RegisterAbortAlgorithm(
        &self,
        listener: &EventListenerRef,
        handle: Rc<dyn interaction::dispatch::core::dom::events::add_event_listener_options_resolved::AbortAlgorithmHandle>,
    ) {
        let handle: Rc<dyn Any> = handle;
        self.registry.get().unwrap().RegisterAbortAlgorithm(
            listener,
            Some(
                handle
                    .downcast::<AlgorithmHandle>()
                    .expect("native AbortSignal algorithm handle"),
            ),
        );
    }
    pub(super) fn Signal(&self, id: u64) -> Option<Rc<AbortSignal>> {
        let object = self.objects.borrow().get(&id)?.clone();
        let object: Rc<dyn Any> = object;
        object.downcast().ok()
    }
    /// The wrapper value of `object`, stored first when new.
    pub(super) fn WrapNative(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue {
        let id = self.EnsureObject(object);
        self.NativeValue(id)
    }
    pub(super) fn NativeObject(&self, id: u64) -> Option<Rc<dyn Any>> {
        let object = self.objects.borrow().get(&id)?.clone();
        Some(object)
    }
    pub(super) fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>> {
        if let HostValue::Object(value) = value {
            return self.Signal(value.id);
        }
        let reference = webapi_bindings::native_reference::RetainedNativeReference(value)?;
        reference.Namespace().Upgrade()?;
        let signal = reference.NativeOwner::<AbortSignal>()?;
        self.foreign_bindings
            .borrow_mut()
            .insert(signal.Identity(), reference.BindingCell().Downgrade()?);
        Some(signal)
    }
    /// EventTarget::Create (event_target.cc): a generic EventTargetImpl
    /// owned and traced by this realm; `None` once the context is
    /// destroyed.
    pub(super) fn CreateGenericEventTarget(&self) -> Option<u64> {
        if self.destroyed.get() {
            return None;
        }
        let id = self.Allocate();
        let target =
            event_listeners::CreateGenericTarget(self.document.clone(), self.graph.clone(), id);
        self.StoreAt(id, target.clone());
        self.Trace(target);
        Some(id)
    }
    pub(super) fn NativeTarget(&self, id: u64) -> Option<Rc<EventTarget>> {
        self.objects.borrow().get(&id)?.EventTarget()
    }
    fn Context(&self, id: u64) -> Rc<dyn AbortSignalContext> {
        Rc::new(SignalContext {
            owner: self.self_.clone(),
            id,
            clock: self
                .clock
                .as_ref()
                .expect("native AbortSignal requires the embedding EventClock")
                .clone(),
        })
    }
    pub(super) fn Prepare(
        self: &Rc<Self>,
        receiver: u64,
        member: &str,
        args: &[HostValue],
    ) -> Option<HostContinuation> {
        if !member.starts_with("__abort")
            && !member.starts_with("__navigation")
            && !member.starts_with("__trustedTypes")
            && !member.starts_with("__inputDataTransfer")
            && member != "__eventTargetCreate"
            && member != "__fetchStart"
        {
            return None;
        }
        let owner = self.clone();
        let member = member.to_owned();
        let args = args.to_vec();
        Some(Box::new(move |runtime| {
            if member == "__fetchStart" && receiver == 0 {
                owner.FetchStart(&args, runtime)
            } else if member.starts_with("__trustedTypes") {
                owner
                    .trusted_types
                    .Invoke(&*owner, receiver, &member, &args, runtime)
            } else if member.starts_with("__inputDataTransfer") {
                owner.InvokeInputDataTransfer(receiver, &member, &args, runtime)
            } else if member.starts_with("__navigation") {
                owner.InvokeNavigation(receiver, &member, &args, runtime)
            } else {
                owner.Invoke(receiver, &member, &args, runtime)
            }
        }))
    }
    fn Invoke(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if member == "__eventTargetCreate" && receiver == 0 {
            if let Some(id) = self.CreateGenericEventTarget() {
                return HostResult {
                    value: HostValue::Object(HostObjectRef { id }),
                    ..Default::default()
                };
            }
        }
        let _ = (args, runtime);
        HostResult::Failure(
            JavaScriptExceptionKind::kTypeError,
            "Illegal AbortSignal invocation",
        )
    }
    /// One generated member of the fetch area's interfaces
    /// (`webapi_fetch::bindings`) on wrapper `receiver`, with the current
    /// script invocation (`fetch_bindings`).
    pub(super) fn DispatchGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let result = if interface == "Headers" {
            webapi_fetch::bindings::DispatchHeaders(self, receiver, operation, member, args)
        } else if matches!(interface, "TextEncoder" | "TextDecoder") {
            // modules/encoding: wrappers of this store; encodeInto writes
            // into the caller's view through the realm runtime.
            webapi_fetch::encoding::DispatchEncoding(
                self,
                interface,
                receiver,
                operation,
                member,
                args,
                Some(&mut *runtime),
            )
        } else if interface == "FormDataEvent" {
            // core/html/forms: an Event wrapper of this store.
            webapi_fetch::form_data_event::DispatchFormDataEvent(
                self, receiver, operation, member, args,
            )
        } else if webapi_fetch::messaging::IsMessaging(interface) {
            // core/messaging: postMessage serializes and a MessageEvent's
            // data deserializes in the Window's script invocation.
            self.DispatchMessagingGenerated(interface, receiver, operation, member, args, runtime)
        } else if webapi_fetch::body_bindings::IsBody(interface) {
            self.DispatchBodyGenerated(interface, receiver, operation, member, args, runtime)
        } else if webapi_fetch::bindings::IsXMLHttpRequest(interface) {
            self.DispatchXMLHttpRequestGenerated(
                interface, receiver, operation, member, args, runtime,
            )
        } else if webapi_fetch::bindings::IsNavigation(interface) {
            // The Navigation API runs in the Window's navigation script
            // invocation ([CallWith=ScriptState]: promises, serialization,
            // intercept handlers).
            let i = self.NavigationInvocation(runtime);
            webapi_fetch::bindings::DispatchNavigation(
                &self.navigation,
                self,
                &i,
                interface,
                receiver,
                operation,
                member,
                args,
            )
        } else if webapi_fetch::bindings::IsNavigationEvent(interface) {
            // PopStateEvent / ErrorEvent / NavigationCurrentEntryChangeEvent
            // retain script values: the Window's navigation script
            // invocation, with the Window's History for PopStateEvent.state.
            let i = self.NavigationInvocation(runtime);
            let history = self.window.history.Current();
            webapi_fetch::bindings::DispatchNavigationEvent(
                &self.navigation,
                self,
                &i,
                history.as_ref(),
                interface,
                receiver,
                operation,
                member,
                args,
            )
        } else if webapi_fetch::bindings::IsTrustedTypes(interface) {
            webapi_fetch::bindings::DispatchTrustedTypes(
                &self.trusted_types,
                self,
                runtime,
                interface,
                receiver,
                operation,
                member,
                args,
            )
        } else {
            if self.destroyed.get() || self.clock.is_none() {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "native AbortSignal execution context is unavailable",
                );
            }
            let invoker = AbortInvocation {
                owner: self,
                runtime: RefCell::new(runtime),
                native_events: RefCell::new(Vec::new()),
                synthetic: None,
            };
            webapi_fetch::bindings::DispatchAbort(
                self, &invoker, interface, receiver, operation, member, args,
            )
        };
        result.filter(|result| result.handled).unwrap_or_else(|| {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
        })
    }
    pub(super) fn PrepareNativeDispatch(
        self: &Rc<Self>,
        receiver: u64,
        kind: String,
        bubbles: bool,
        cancelable: bool,
        composed: bool,
        argument: HostValue,
        native: Option<EventRef>,
        initialized: bool,
        constructed: bool,
    ) -> HostContinuation {
        let owner = self.clone();
        Box::new(move |runtime| {
            if !constructed && matches!(argument, HostValue::Retained(_, _)) {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "native Event wrapper belongs to another document namespace",
                );
            }
            let Some(target) = owner.NativeTarget(receiver) else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "Illegal EventTarget invocation",
                );
            };
            let Some(clock) = owner.clock.as_ref() else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "native EventTarget clock is unavailable",
                );
            };
            use interaction::dispatch::core::dom::events::{
                event::{Event, EventInit},
                event_target::ExceptionState,
            };
            let event = native.unwrap_or_else(|| {
                EventRef::new(if initialized {
                    Event::CreateWithInitializer(
                        &kind,
                        &EventInit {
                            bubbles,
                            cancelable,
                            composed,
                        },
                        clock.as_ref(),
                    )
                } else {
                    Event::Create(clock.as_ref())
                })
            });
            struct Exception(Option<&'static str>);
            impl ExceptionState for Exception {
                fn ThrowInvalidStateError(&mut self, message: &'static str) {
                    self.0 = Some(message);
                }
            }
            let invocation = AbortInvocation {
                owner: &owner,
                runtime: RefCell::new(runtime),
                native_events: Default::default(),
                synthetic: constructed.then_some((argument, receiver)),
            };
            let mut exception = Exception(None);
            let result =
                target.dispatchEventForBindingsWithInvoker(&event, &mut exception, &invocation);
            if let Some(message) = exception.0 {
                return HostResult {
                    thrown: Some(host(&invocation.DOMException("InvalidStateError", message))),
                    ..Default::default()
                };
            }
            // Native event construction/target assignment also occurs when the
            // target has no listeners; retain one wrapper for subsequent redispatch.
            let id = owner
                .events
                .borrow_mut()
                .BindNative(&event, receiver, || owner.Allocate());
            if !invocation.native_events.borrow().contains(&id) {
                invocation.native_events.borrow_mut().push(id);
            }
            HostResult {
                value: HostValue::Boolean(result),
                ..Default::default()
            }
        })
    }
    pub(super) fn Retire(&self, id: u64) {
        let object = self.objects.borrow_mut().remove(&id);
        if let Some(object) = object {
            self.identities
                .borrow_mut()
                .remove(&object.ScriptIdentity());
        }
    }
    pub(super) fn WeakKeysReleased(&self, ids: &[u64]) {
        let registry = self.registry.get().unwrap();
        let registry_id = self
            .identities
            .borrow()
            .get(&registry.ScriptIdentity())
            .copied();
        let Some(registry_id) = registry_id else {
            return;
        };
        registry.WeakKeysReleased(ids);
        for &key in ids {
            self.Publish([C::Ephemeron {
                owner: registry_id,
                slot: key,
                entry: None,
            }]);
        }
    }
    pub(super) fn ContextDestroyed(&self) {
        self.trusted_types.ContextDestroyed(self);
        // ExecutionContext teardown releases the History and Navigation
        // roots.
        self.HistoryContextDestroyed();
        self.navigation.ContextDestroyed(self);
        self.XMLHttpRequestContextDestroyed();
        self.FetchContextDestroyed();
        self.MediaQueryContextDestroyed();
        if self.destroyed.replace(true) {
            return;
        }
        self.PerformanceContextDestroyed();
        self.GPUContextDestroyed();
        // ExecutionContext teardown destroys registered watchers without
        // firing close, releasing their AbortSignal and traced wrapper roots.
        if let Some(host) = self.close_watcher_host.borrow_mut().take() {
            let watchers: Vec<_> = self.objects.borrow().values().filter_map(|object| {
                object.AsAny().downcast_ref::<interaction::default::core::html::closewatcher::close_watcher::NativeCloseWatcher>().map(|watcher| watcher.watcher)
            }).collect();
            for watcher in watchers {
                (host.destroy)(watcher);
            }
        }
        let signals: Vec<_> = self
            .objects
            .borrow()
            .values()
            .filter_map(|object| object.AsAny().downcast_ref::<AbortSignal>())
            .map(|signal| signal.Identity())
            .collect();
        for identity in signals {
            let id = self.identities.borrow().get(&identity).copied();
            if let Some(id) = id {
                if let Some(signal) = self.Signal(id) {
                    signal.ContextDestroyed();
                }
            }
        }
        self.registry.get().unwrap().ContextDestroyed();
    }
}
impl AbortSignalRegistryObserver for WindowWrapperStore {
    fn RegistryChanged(&self, registry: Rc<AbortSignalRegistry>) {
        let id = self.EnsureObject(registry.clone());
        self.Publish([C::Root {
            id,
            reason: 8,
            rooted: !self.destroyed.get(),
        }]);
        self.Trace(registry);
    }
}
// The wrapper store lent to the fetch area (`webapi_fetch::wrapper_store`).
// Each method forwards to the store's own inherent operation.
impl webapi_fetch::wrapper_store::NativeWrapperStore for WindowWrapperStore {
    fn Allocate(&self) -> u64 {
        WindowWrapperStore::Allocate(self)
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::StoreAt(self, id, object)
    }
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 {
        WindowWrapperStore::EnsureObject(self, object)
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::Trace(self, object)
    }
    fn PublishChange(&self, change: C) {
        self.Publish([change]);
    }
    fn NativeValue(&self, id: u64) -> HostValue {
        WindowWrapperStore::NativeValue(self, id)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        self.objects.borrow().get(&id).cloned()
    }
    fn WrapperId(&self, identity: usize) -> Option<u64> {
        self.identities.borrow().get(&identity).copied()
    }
}
impl webapi_fetch::wrapper_store::NativeEventWrappers for WindowWrapperStore {
    fn BindConstructedEvent(&self, event: &EventRef) -> u64 {
        self.events
            .borrow_mut()
            .BindConstructedNative(event, || self.Allocate())
    }
    fn BoundEvent(&self, id: u64) -> Option<EventRef> {
        self.events.borrow().NativeEvent(id)
    }
    fn FindEventTarget(
        &self,
        matches: &mut dyn FnMut(&Rc<EventTarget>) -> bool,
    ) -> Option<u64> {
        self.listeners
            .borrow()
            .iter()
            .find_map(|(id, target)| matches(target).then_some(*id))
    }
    /// A generic EventTarget of this realm for the native object bound at
    /// `id` (XMLHttpRequest, XMLHttpRequestUpload), as EventTarget::Create
    /// makes for `new EventTarget()`.
    fn CreateEventTarget(&self, id: u64) -> Option<Rc<EventTarget>> {
        if self.destroyed.get() {
            return None;
        }
        event_listeners::CreateGenericTarget(self.document.clone(), self.graph.clone(), id)
            .EventTarget()
    }
}
// The fetch area's Window members (`webapi_fetch::window_fetch`).
impl WindowFetchStore for WindowWrapperStore {
    fn FetchState(&self) -> &WindowFetchState {
        &self.fetch
    }
    fn WeakSelf(&self) -> Weak<Self> {
        self.self_.clone()
    }
    fn Exception(&self, name: &str, message: &str) -> HostValue {
        (self.exception)(name, message)
    }
    fn WithEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn WindowEventInvocation),
    ) {
        let invocation = AbortInvocation {
            owner: self,
            runtime: RefCell::new(runtime),
            native_events: RefCell::new(Vec::new()),
            synthetic: None,
        };
        callback(&invocation);
    }
    fn WithScriptInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn interaction::dispatch::bindings::script_invocation::ScriptInvocation),
    ) {
        let invocation = self.NavigationInvocation(runtime);
        callback(&invocation);
    }
    fn CreateProgressEvent(
        &self,
        clock: &dyn EventClock,
        event_type: &str,
        progress: webapi_fetch::doors::XMLHttpRequestProgress,
    ) -> EventRef {
        webapi_events::script_event_binding::CreateProgressEvent(
            clock,
            event_type,
            progress.length_computable,
            progress.loaded as f64,
            progress.total as f64,
        )
    }
    fn AddResourceTiming(&self, name: String, initiator_type: &str, start: f64, end: f64) {
        WindowMembers::AddResourceTiming(self, name, initiator_type, start, end)
    }
    /// FormData(optional HTMLFormElement form, optional HTMLElement?
    /// submitter) (form_data.cc:85-120): an empty entry list, or the form's
    /// constructed entry list through the Page's form construction door.
    /// The facade checked the brands of `form` and `submitter`
    /// (`PrepareFetchMember`); they arrive as node wrapper ids.
    fn ConstructFormData(
        &self,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        use interaction::dispatch::core::fileapi::{
            form_data::FormData,
            form_data_object::{FormDataConstructionError, FormDataObject},
        };
        let node = |value: Option<&HostValue>| match value {
            Some(HostValue::Object(object)) => Some(object.id),
            _ => None,
        };
        let data = match node(args.first()) {
            None => Ok(FormDataObject::new(FormData::default())),
            Some(form) => {
                let constructor = self.form_data_constructor.borrow().clone();
                match constructor {
                    Some(constructor) => constructor(form, node(args.get(1)), runtime),
                    None => Err(FormDataConstructionError::InvalidState(
                        "FormData construction service is unavailable.",
                    )),
                }
            }
        };
        match data {
            Ok(data) => {
                let id = self.EnsureObject(data.clone());
                self.Trace(data);
                HostResult {
                    value: self.NativeValue(id),
                    ..Default::default()
                }
            }
            Err(error) => webapi_html::form_data::ConstructionFailure(error, &*self.exception),
        }
    }
}
// The store as every area sees it (`webapi_bindings::wrapper_store`).
impl NativeObjectStore for WindowWrapperStore {
    type Native = dyn ScriptNativeObject;
    fn Allocate(&self) -> u64 {
        WindowWrapperStore::Allocate(self)
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::StoreAt(self, id, object)
    }
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 {
        WindowWrapperStore::EnsureObject(self, object)
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::Trace(self, object)
    }
    fn Publish(&self, changes: Vec<C>) {
        WindowWrapperStore::Publish(self, changes)
    }
    fn NativeValue(&self, id: u64) -> HostValue {
        WindowWrapperStore::NativeValue(self, id)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        self.objects.borrow().get(&id).cloned()
    }
    fn WrapperId(&self, identity: usize) -> Option<u64> {
        self.identities.borrow().get(&identity).copied()
    }
    fn IsContextDestroyed(&self) -> bool {
        self.destroyed.get()
    }
    fn HasNamespace(&self) -> bool {
        self.namespace.borrow().Upgrade().is_some()
    }
    fn Exception(&self, name: &str, message: &str) -> HostValue {
        (self.exception)(name, message)
    }
}
// InputEvent's DataTransfer family (`webapi_events::data_transfer`).
impl DataTransferStore for WindowWrapperStore {
    fn WeakSelf(&self) -> Weak<Self> {
        self.self_.clone()
    }
    fn ForeignBinding(&self, identity: usize) -> Option<WeakJavaScriptValue> {
        self.foreign_bindings.borrow().get(&identity).cloned()
    }
    fn RememberForeignBinding(&self, identity: usize, binding: WeakJavaScriptValue) {
        self.foreign_bindings.borrow_mut().insert(identity, binding);
    }
    fn FileValue(&self, file: std::sync::Arc<interaction::dispatch::core::fileapi::file::File>) -> HostValue {
        self.FormValue(interaction::dispatch::core::fileapi::form_data::EntryValue::File(file))
    }
    fn FileFromValue(
        &self,
        value: &HostValue,
    ) -> Option<std::sync::Arc<interaction::dispatch::core::fileapi::file::File>> {
        self.InputFileFromValue(value)
    }
    fn FileObject(
        &self,
        file: std::sync::Arc<interaction::dispatch::core::fileapi::file::File>,
    ) -> Rc<dyn ScriptNativeObject> {
        WindowWrapperStore::FileObject(self, file)
    }
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        self.PostWindowTask(task)
    }
    fn ScriptValue(&self, script: HostValue) -> Value {
        value(script)
    }
    fn HostValueOf(&self, script: &Value) -> HostValue {
        host(script)
    }
}
// The Window's GPU (`webapi_webgpu::window_gpu`).
impl webapi_webgpu::window_gpu::GPUStore for WindowWrapperStore {
    fn GPUState(&self) -> &webapi_webgpu::window_gpu::WindowGPUState {
        &self.gpu
    }
}
// The Window area's members (`webapi_window::window_members`).
impl WindowAreaStore for WindowWrapperStore {
    fn WindowState(&self) -> &WindowAreaState {
        &self.window
    }
    fn WeakSelf(&self) -> Weak<Self> {
        self.self_.clone()
    }
    fn Clock(&self) -> Option<Rc<dyn EventClock>> {
        self.clock.clone()
    }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        event_listeners::CreateGenericTarget(self.document.clone(), self.graph.clone(), id)
            .EventTarget()
            .expect("a generic EventTarget")
    }
    fn ScriptValues(&self) -> &dyn webapi_window::history::HistoryScriptValues {
        &ScriptValues
    }
    fn WithEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    ) {
        let invocation = AbortInvocation {
            owner: self,
            runtime: RefCell::new(runtime),
            native_events: RefCell::new(Vec::new()),
            synthetic: None,
        };
        callback(&invocation);
    }
    fn WithScriptInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn interaction::dispatch::bindings::script_invocation::ScriptInvocation),
    ) {
        let invocation = self.NavigationInvocation(runtime);
        callback(&invocation);
    }
    fn CreateMediaQueryListEvent(
        &self,
        clock: &dyn EventClock,
        media: String,
        matches: bool,
    ) -> EventRef {
        webapi_events::script_event_binding::CreateMediaQueryListEvent(clock, media, matches)
    }
}
/// The Window's script value conversion (`webapi_fetch::script_value`).
struct ScriptValues;
impl webapi_window::history::HistoryScriptValues for ScriptValues {
    fn Value(&self, argument: HostValue) -> Value {
        value(argument)
    }
    fn Host(&self, script: &Value) -> HostValue {
        host(script)
    }
}
impl WindowEventInvocation for AbortInvocation<'_, '_> {
    fn Signal(&self) -> &dyn AbortSignalInvocation {
        self
    }
    fn WithRuntime(&self, callback: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime)) {
        callback(&mut **self.runtime.borrow_mut());
    }
}
impl webapi_fetch::wrapper_store::FetchExecutionContext for WindowWrapperStore {
    fn IsContextDestroyed(&self) -> bool {
        self.destroyed.get()
    }
    fn Document(&self) -> Option<Rc<RefCell<DOM>>> {
        self.document.borrow().upgrade()
    }
    fn Clock(&self) -> Option<Rc<dyn EventClock>> {
        self.clock.clone()
    }
    fn AbortSignalContext(&self, id: u64) -> Rc<dyn AbortSignalContext> {
        self.Context(id)
    }
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>> {
        WindowWrapperStore::SignalFromValue(self, value)
    }
    fn HasTimeoutScheduler(&self) -> bool {
        self.scheduler.get().is_some()
    }
}
struct SignalContext {
    owner: Weak<WindowWrapperStore>,
    id: u64,
    clock: Rc<dyn EventClock>,
}
impl AbortSignalContext for SignalContext {
    fn IsContextDestroyed(&self) -> bool {
        self.owner
            .upgrade()
            .is_none_or(|owner| owner.destroyed.get())
    }
    fn Clock(&self) -> &dyn EventClock {
        self.clock.as_ref()
    }
    fn CreateEventTarget(&self, signal: Weak<AbortSignal>) -> Rc<EventTarget> {
        let owner = self.owner.upgrade().expect("live abort context");
        event_listeners::CreateAbortTarget(
            self.id,
            owner.document.clone(),
            owner.graph.clone(),
            signal,
        )
    }
    fn Registry(&self) -> Rc<AbortSignalRegistry> {
        self.owner
            .upgrade()
            .expect("live abort context")
            .registry
            .get()
            .unwrap()
            .clone()
    }
    fn TraceSignal(&self, signal: Rc<AbortSignal>) {
        if let Some(owner) = self.owner.upgrade() {
            owner.Trace(signal);
        }
    }
    fn PostTimeout(
        &self,
        ms: u64,
        high_nesting: bool,
        task: Rc<dyn AbortSignalTimeoutTask>,
    ) -> Rc<dyn CancellableAbortTask> {
        let owner = self.owner.upgrade().expect("live abort timeout context");
        let captures = task.Captures();
        for capture in &captures {
            if capture.AsAny().is::<AbortSignal>() {
                owner.StoreAt(self.id, capture.clone());
            }
        }
        let roots: Vec<_> = captures
            .into_iter()
            .map(|capture| owner.EnsureObject(capture))
            .collect();
        for &id in &roots {
            owner.Publish([C::Root {
                id,
                reason: 10,
                rooted: true,
            }]);
        }
        let lease = Rc::new(TaskRoots {
            owner: owner.self_.clone(),
            ids: roots,
            active: true.into(),
        });
        let captured_roots = lease.clone();
        let weak = owner.self_.clone();
        let token = owner.scheduler.get().expect("native timeout runner")(
            ms,
            high_nesting,
            Box::new(move |runtime| {
                let _roots = captured_roots;
                if let Some(owner) = weak.upgrade().filter(|owner| !owner.destroyed.get()) {
                    let namespace = owner.namespace.borrow().Upgrade();
                    let _namespace = namespace
                        .as_ref()
                        .map(|namespace| runtime.EnterHostObjectNamespace(namespace));
                    let invocation = AbortInvocation {
                        owner: &owner,
                        runtime: RefCell::new(runtime),
                        native_events: Default::default(),
                        synthetic: None,
                    };
                    task.Run(&invocation);
                }
                _roots.Release();
            }),
        );
        Rc::new(TimeoutToken {
            token,
            roots: lease,
        })
    }
}
struct TaskRoots {
    owner: Weak<WindowWrapperStore>,
    ids: Vec<u64>,
    active: Cell<bool>,
}
impl TaskRoots {
    fn Release(&self) {
        if self.active.replace(false) {
            if let Some(owner) = self.owner.upgrade() {
                for &id in &self.ids {
                    owner.Publish([C::Root {
                        id,
                        reason: 10,
                        rooted: false,
                    }]);
                }
            }
        }
    }
}
struct TimeoutToken {
    token: Rc<dyn CancellableAbortTask>,
    roots: Rc<TaskRoots>,
}
impl CancellableAbortTask for TimeoutToken {
    fn Cancel(&self) {
        self.token.Cancel();
        self.roots.Release();
    }
}

struct AbortInvocation<'a, 'runtime> {
    owner: &'a WindowWrapperStore,
    runtime: RefCell<&'runtime mut dyn JavaScriptHostRuntime>,
    native_events: RefCell<Vec<u64>>,
    synthetic: Option<(HostValue, u64)>,
}
impl AbortSignalInvocation for AbortInvocation<'_, '_> {
    fn IsUndefined(&self, value: &Value) -> bool {
        self.runtime.borrow_mut().IsUndefined(&host(value))
    }
    fn Undefined(&self) -> Value {
        value(HostValue::default())
    }
    fn DOMException(&self, name: &'static str, message: &str) -> Value {
        let error = (self.owner.exception)(name, message);
        let captured = self.runtime.borrow_mut().CaptureExceptionStack(
            &error,
            &HostValue::String(name.into()),
            &HostValue::String(message.into()),
        );
        assert!(
            captured.thrown.is_none() && captured.exception.is_none(),
            "native AbortSignal DOMException stack capture"
        );
        value(captured.value)
    }
    fn KeepAlive(&self, values: &[Value]) -> Box<dyn Any> {
        Box::new(values.iter().map(host).collect::<Vec<_>>())
    }
    fn EventListenerInvoker(&self) -> &dyn ScopedEventListenerInvoker {
        self
    }
}
impl ScopedEventListenerInvoker for AbortInvocation<'_, '_> {
    fn Invoke(
        &self,
        selected: &EventListenerRef,
        _: Option<&dyn interaction::dispatch::core::dom::events::event_listener::ExecutionContext>,
        event: &EventRef,
    ) {
        let listener = Listener::From(selected.as_ref());
        let Some(callback) = listener.callback.Resolve() else {
            return;
        };
        let id = self
            .owner
            .events
            .borrow_mut()
            .BindNative(event, listener.target, || self.owner.Allocate());
        if !self.native_events.borrow().contains(&id) {
            self.native_events.borrow_mut().push(id);
        }
        use interaction::dispatch::core::dom::events::event::PassiveMode;
        let passive = !matches!(
            event.borrow().BaseEvent().HandlingPassive(),
            PassiveMode::kNotPassive | PassiveMode::kNotPassiveDefault
        );
        self.owner.events.borrow_mut().SetNativePassive(id, passive);
        if let (Some((argument, target)), Some(update)) = (
            self.synthetic.as_ref(),
            self.owner.event_state.borrow().clone(),
        ) {
            use interaction::dispatch::core::dom::events::event::{EventTargetKind, PhaseType};
            let (target, phase) = {
                let owner = event.borrow();
                let base = owner.BaseEvent();
                let target = base
                    .target()
                    .and_then(|event_target| match event_target.Kind() {
                        EventTargetKind::Window => Some(0),
                        EventTargetKind::Node => event_target.NodeId(),
                        EventTargetKind::Other => None,
                    })
                    .unwrap_or(*target);
                let phase = match base.eventPhase() {
                    PhaseType::kNone => 0,
                    PhaseType::kCapturingPhase => 1,
                    PhaseType::kAtTarget => 2,
                    PhaseType::kBubblingPhase => 3,
                };
                (target, phase)
            };
            self.runtime.borrow_mut().CallValue(
                &HostValue::JavaScriptFunction(update),
                &HostValue::Object(HostObjectRef { id: 0 }),
                &[
                    argument.clone(),
                    HostValue::Object(HostObjectRef { id: target }),
                    HostValue::Object(HostObjectRef {
                        id: listener.target,
                    }),
                    HostValue::Number(phase as f64),
                    HostValue::Boolean(passive),
                    HostValue::Object(HostObjectRef { id }),
                ],
            );
        }
        let wrapper = if listener.attribute {
            self.owner.handler_wrapper.borrow().clone()
        } else {
            None
        };
        let mut report = |runtime: &mut dyn JavaScriptHostRuntime, error: &HostValue| {
            runtime.ReportException(error);
        };
        event_listener_invocation::Invocation {
            listener,
            callback: &callback,
            runtime: &self.runtime,
            receiver: HostValue::Object(HostObjectRef {
                id: listener.target,
            }),
            argument: self
                .synthetic
                .as_ref()
                .map(|(argument, _)| argument.clone())
                .unwrap_or(HostValue::Object(HostObjectRef { id })),
            handler_wrapper: wrapper,
            current_event: self.owner.current_event.borrow().clone(),
            report_error: RefCell::new(&mut report),
        }
        .Invoke(event);
    }
}
impl Drop for AbortInvocation<'_, '_> {
    fn drop(&mut self) {
        // fetch() loads whose signal aborted in this invocation
        // (FetchManager::Loader::Abort).
        if self.owner.fetch.HasFetchAborts() {
            self.owner.RunFetchAborts(&mut **self.runtime.borrow_mut());
        }
        for &id in self.native_events.borrow().iter() {
            self.owner.events.borrow_mut().EndNative(id);
            if let (Some((argument, target)), Some(update)) = (
                self.synthetic.as_ref(),
                self.owner.event_state.borrow().clone(),
            ) {
                self.runtime.borrow_mut().CallValue(
                    &HostValue::JavaScriptFunction(update),
                    &HostValue::Object(HostObjectRef { id: 0 }),
                    &[
                        argument.clone(),
                        HostValue::Object(HostObjectRef { id: *target }),
                        HostValue::Null(JavaScriptNull),
                        HostValue::Number(0.0),
                        HostValue::Boolean(false),
                        HostValue::Object(HostObjectRef { id }),
                    ],
                );
            }
        }
    }
}
