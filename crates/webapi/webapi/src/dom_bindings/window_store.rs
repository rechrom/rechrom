//! The Window's native wrapper store: one `webapi_bindings::wrapper_store::
//! WrapperStore` (Blink's DOMDataStore, the ScriptWrappable trace graph and
//! the ExecutionContext) plus each area's per-Window state. The areas own
//! their logic and state (`webapi_events::window_invocation` the script
//! invocations, `webapi_fetch::abort_context` the AbortSignal context,
//! `webapi_fetch::window_fetch` fetch / navigation / Trusted Types,
//! `webapi_window::window_members`, `webapi_webgpu::window_gpu`,
//! `webapi_events::data_transfer`, `webapi_html::close_watcher`); what stays
//! here is each area's port onto the store (the store's own facts), the
//! members that hand one area's value to another, and the Page edges.
use super::*;
use interaction::default::core::dom::abort_signal::{AbortSignal, AbortSignalContext};
use interaction::default::core::html::closewatcher::close_watcher::NativeCloseWatcher;
use interaction::dispatch::bindings::script_invocation::{ScriptInvocation, ScriptNativeObject, Value};
use interaction::dispatch::core::dom::events::event::{EventClock, EventRef};
use interaction::dispatch::core::dom::events::event_listener::EventListenerRef;
use interaction::dispatch::core::dom::events::event_target::{EventTarget, ScopedEventListenerInvoker};
use interaction::dispatch::core::fileapi::{file::File, form_data::EntryValue};
use javascript::javascript_runtime::{HostObjectTraceChange as C, WeakJavaScriptValue};
use std::{any::Any, rc::Weak, sync::Arc};
use webapi_bindings::wrapper_store::{NativeObjectStore, WrapperHooks, WrapperStore};
use webapi_events::data_transfer::DataTransferStore;
use webapi_events::window_invocation::{
    self as invocation, EventInvocation, InvocationStore, ScriptStateInvocation, WindowEventContext,
    WindowScriptValues,
};
pub(super) use webapi_events::data_transfer::WindowDataTransfer;
pub(super) use webapi_fetch::doors::AbortTaskScheduler;
use webapi_fetch::script_value::{host, value};
pub(super) use webapi_fetch::window_fetch::{PostedMessageTaskRunner, WindowFetch, XMLHttpRequestCompletion};
use webapi_fetch::window_fetch::{WindowEventInvocation, WindowFetchState, WindowFetchStore};
pub(super) use webapi_webgpu::window_gpu::WindowGPU;
use webapi_window::window_members::{WindowAreaState, WindowAreaStore};
pub(super) use webapi_window::window_members::{PerformanceTimelineTaskRunner, WindowMembers, STORAGE_NAMED_MEMBERS};

// The Web Animations API's wiring (`webapi_animation`, group 9c).
mod animation_port;

type Invocation<'a, 'r> = EventInvocation<'a, 'r, WindowWrapperStore>;
type ScriptState<'a, 'r> = ScriptStateInvocation<'a, 'r, WindowWrapperStore>;

pub(super) struct WindowWrapperStore {
    self_: Weak<Self>,
    wrappers: WrapperStore<dyn ScriptNativeObject>,
    graph: Weak<DOMHostGraph>,
    events: WindowEventContext<Self>,
    window: WindowAreaState,
    fetch: WindowFetchState,
    gpu: webapi_webgpu::window_gpu::WindowGPUState,
    pub(super) observers: webapi_dom::observers::WindowObservers,
    // The Page's doors into the HTML area (form construction, the
    // CloseWatcher stack) and the Window's CustomElementRegistry.
    form_data_constructor: RefCell<Option<doors::FormDataConstructor>>,
    close_watcher_host: RefCell<Option<doors::CloseWatcherHost>>,
    custom_elements: Rc<webapi_html::custom_element_registry::NativeCustomElementRegistry>,
    // The Window's Animation / KeyframeEffect / DocumentTimeline objects
    // (`webapi_animation::window_animations`, `animation_port`).
    animation: webapi_animation::WindowAnimationState,
}

/// The facade's facts of the generic store: `interaction`'s native objects,
/// the realm's listener-target table, the host graph, and the trace
/// children one area's object has in another (FormData / DataTransfer
/// Files).
struct Hooks(Weak<WindowWrapperStore>, Weak<DOMHostGraph>, ListenerTargets);
impl WrapperHooks<dyn ScriptNativeObject> for Hooks {
    fn Identity(&self, object: &dyn ScriptNativeObject) -> usize {
        object.ScriptIdentity()
    }
    fn InterfaceName(&self, object: &dyn ScriptNativeObject) -> &'static str {
        object.ScriptInterfaceName()
    }
    fn EventTargetWrapper(&self, object: &dyn ScriptNativeObject) -> Option<u64> {
        let target = object.EventTarget()?;
        let listeners = self.2.borrow();
        listeners.iter().find_map(|(id, stored)| Rc::ptr_eq(stored, &target).then_some(*id))
    }
    fn DidStore(&self, id: u64, object: &dyn ScriptNativeObject) {
        if let Some(target) = object.EventTarget() {
            self.2.borrow_mut().insert(id, target);
        }
    }
    fn Publish(&self, changes: Vec<C>) {
        if let Some(graph) = self.1.upgrade() {
            graph.Publish(changes);
        }
    }
    fn VisitScriptValues(&self, object: &dyn ScriptNativeObject, visit: &mut dyn FnMut(HostValue, &dyn Fn(WeakJavaScriptValue, &str))) {
        object.VisitScriptValues(&mut |script| {
            visit(host(&script), &|weak, expectation| webapi_fetch::script_value::SetTraced(&script, weak, expectation))
        });
    }
    fn VisitNativeObjects(&self, object: &Rc<dyn ScriptNativeObject>, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        let mut natives = Vec::new();
        object.VisitNativeObjects(&mut |native| natives.push(native));
        webapi_fetch::form_data::EntryFileObjects(object.as_ref(), &mut natives);
        if let Some(store) = self.0.upgrade() {
            store.InputDataTransferNativeObjects(object, &mut natives);
        }
        natives.into_iter().for_each(visit);
    }
    fn VisitEphemerons(&self, object: &dyn ScriptNativeObject, visit: &mut dyn FnMut(u64, Rc<dyn ScriptNativeObject>)) {
        object.VisitEphemerons(visit);
    }
}

impl WindowWrapperStore {
    #[allow(clippy::too_many_arguments)]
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
        let owner = Rc::new_cyclic(|self_: &Weak<Self>| Self {
            self_: self_.clone(),
            wrappers: WrapperStore::new(Box::new(Hooks(self_.clone(), Rc::downgrade(graph), listeners.clone())), next_id, classes, exception),
            graph: Rc::downgrade(graph),
            events: WindowEventContext::new(self_.clone(), Rc::new(RefCell::new(Rc::downgrade(document))), Rc::downgrade(graph) as Weak<dyn webapi_events::event_listeners::ListenerBindingGraph>, listeners, events, current_event, event_state, clock),
            window: Default::default(),
            fetch: Default::default(),
            gpu: Default::default(),
            observers: Default::default(),
            form_data_constructor: Default::default(),
            close_watcher_host: Default::default(),
            custom_elements: Default::default(),
            animation: Default::default(),
        });
        webapi_fetch::abort_context::AbortContextState::Install(&owner);
        owner
    }

    // ---- the store's own operations (inherent, so facade code names no area trait) ----
    fn Allocate(&self) -> u64 { self.wrappers.Allocate() }
    pub(super) fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 { self.wrappers.EnsureObject(object) }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) { self.wrappers.Trace(object) }
    pub(super) fn NativeValue(&self, id: u64) -> HostValue { self.wrappers.NativeValue(id) }
    pub(super) fn NamespaceValue(&self, value: HostValue) -> HostValue { self.wrappers.NamespaceValue(value) }
    pub(super) fn NativeObject(&self, id: u64) -> Option<Rc<dyn Any>> { self.wrappers.ScriptObject(id).map(|object| object as Rc<dyn Any>) }
    pub(super) fn NativeFromValue<T: Any>(&self, v: &HostValue) -> Option<Rc<T>> { webapi_fetch::wrapper_store::NativeFromValue(self, v) }
    pub(super) fn Retire(&self, id: u64) { self.wrappers.Retire(id) }
    /// The wrapper value of `object`, stored first when new.
    pub(super) fn WrapNative(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue { self.NativeValue(self.EnsureObject(object)) }
    pub(super) fn NativeContext(&self) -> event_listeners::NativeEventContext { self.events.Document() }
    pub(super) fn BindNamespace(&self, namespace: &JavaScriptHostObjectNamespace) { self.wrappers.BindNamespace(namespace) }
    pub(super) fn BindCurrentEvent(&self, slot: Rc<RefCell<Option<HostValue>>>) { self.events.BindCurrentEvent(slot) }
    pub(super) fn BindRuntime(&self, realm: &JavaScriptRealm) { self.events.BindRuntime(realm) }
    pub(super) fn BindHandlerWrapper(&self, callback: &JavaScriptFunction) { self.events.BindHandlerWrapper(callback) }
    pub(super) fn RebindForWindowReuse(&self, document: &Rc<RefCell<DOM>>, current: &Rc<WindowWrapperStore>) {
        assert!(!self.wrappers.IsContextDestroyed(), "reuse a live Window execution context");
        self.events.RebindForWindowReuse(Rc::downgrade(document), current);
    }

    // ---- Page edges (doors bound by the Page) ----
    pub(super) fn BindScheduler(&self, scheduler: AbortTaskScheduler) { self.fetch.abort.BindScheduler(scheduler) }
    pub(super) fn BindCloseWatcherHost(&self, host: doors::CloseWatcherHost) { *self.close_watcher_host.borrow_mut() = Some(host) }
    pub(super) fn BindFormDataConstructor(&self, constructor: Option<doors::FormDataConstructor>) { *self.form_data_constructor.borrow_mut() = constructor }
    /// One task with the realm runtime on the Window's host task queue (the
    /// Page's timeout door); `false` before the door is bound.
    pub(super) fn PostWindowTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool { self.fetch.abort.PostTask(task) }

    // ---- one-line entries the facade's routers call (event_listeners.rs,
    // css_wrappers.rs, host_graph.rs): events area (core/dom/events) ----
    pub(super) fn CreateGenericEventTarget(&self) -> Option<u64> { invocation::CreateGenericEventTarget(self) }
    pub(super) fn NativeTarget(&self, id: u64) -> Option<Rc<EventTarget>> { invocation::NativeTarget(self, id) }
    pub(super) fn NavigationInvocation<'a, 'r>(&'a self, runtime: &'r mut dyn JavaScriptHostRuntime) -> ScriptState<'a, 'r> { ScriptStateInvocation::new(self, runtime, None) }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn PrepareNativeDispatch(self: &Rc<Self>, receiver: u64, kind: String, bubbles: bool, cancelable: bool, composed: bool, argument: HostValue, native: Option<EventRef>, initialized: bool, constructed: bool) -> HostContinuation {
        invocation::PrepareNativeDispatch(self, receiver, kind, bubbles, cancelable, composed, argument, native, initialized, constructed)
    }

    // ---- ... and fetch area (AbortSignal: core/dom; navigation, Trusted Types) ----
    pub(super) fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>> { webapi_fetch::abort_context::SignalFromValue(self, value) }
    pub(super) fn RegisterAbortAlgorithm(&self, listener: &EventListenerRef, handle: Rc<dyn interaction::dispatch::core::dom::events::add_event_listener_options_resolved::AbortAlgorithmHandle>) {
        self.fetch.abort.RegisterAbortAlgorithm(listener, handle)
    }
    pub(super) fn WeakKeysReleased(&self, ids: &[u64]) { webapi_fetch::abort_context::WeakKeysReleased(self, ids) }
    /// Two areas: Document.execCommand (html / editing) checks its value
    /// through the fetch area's Trusted Types.
    pub(in crate::dom_bindings) fn CheckExecCommandValue(&self, input: &HostValue, html_sink: bool, runtime: &mut dyn JavaScriptHostRuntime) -> Result<String, HostResult> {
        self.fetch.trusted_types.CheckExecCommandValue(self, input, html_sink, runtime)
    }

    /// The Window store's host members: `__eventTargetCreate` (events) and
    /// `__inputDataTransfer*` (events), the rest the fetch area's.
    pub(super) fn Prepare(self: &Rc<Self>, receiver: u64, member: &str, args: &[HostValue]) -> Option<HostContinuation> {
        let routed = ["__abort", "__navigation", "__trustedTypes", "__inputDataTransfer"].iter().any(|prefix| member.starts_with(prefix));
        if !routed && member != "__eventTargetCreate" && member != "__fetchStart" {
            return None;
        }
        let (owner, member, args) = (self.clone(), member.to_owned(), args.to_vec());
        Some(Box::new(move |runtime| {
            if member.starts_with("__inputDataTransfer") {
                return owner.InvokeInputDataTransfer(receiver, &member, &args, runtime);
            }
            if member == "__eventTargetCreate" && receiver == 0 {
                if let Some(id) = owner.CreateGenericEventTarget() {
                    return HostResult { value: HostValue::Object(HostObjectRef { id }), ..Default::default() };
                }
            }
            owner.InvokeHostMember(receiver, &member, &args, runtime)
        }))
    }

    // ---- two areas: html's ElementInternals values over the fetch area's File / FormData ----
    pub(in crate::dom_bindings) fn ElementInternalsStateValue(&self, value: dom::element_internals::ElementInternalsValue) -> HostValue {
        use dom::element_internals::ElementInternalsValue as V;
        match value {
            V::String(value) => HostValue::String(value),
            V::File(file) => self.FormValue(EntryValue::File(file)),
            V::FormData(data) => self.WrapTraced(interaction::dispatch::core::fileapi::form_data_object::FormDataObject::new(Rc::unwrap_or_clone(data))),
        }
    }
    pub(in crate::dom_bindings) fn ElementInternalsValue(&self, value: &HostValue) -> Option<Option<dom::element_internals::ElementInternalsValue>> {
        use dom::element_internals::ElementInternalsValue as V;
        use interaction::dispatch::core::fileapi::form_data_object::FormDataObject;
        match value {
            HostValue::Null(_) => Some(None),
            HostValue::String(text) => Some(Some(V::String(text.clone()))),
            HostValue::String16(text) => Some(Some(V::String(String::from_utf16_lossy(text)))),
            value => self.InputFileFromValue(value).map(|file| Some(V::File(file))).or_else(|| {
                self.NativeFromValue::<FormDataObject>(value).map(|data| Some(V::FormData(Rc::new(data.Read(Clone::clone)))))
            }),
        }
    }
    fn WrapTraced(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue {
        let id = self.EnsureObject(object.clone());
        self.Trace(object);
        self.NativeValue(id)
    }
    /// The script value of an entry value: its string, or its File's wrapper.
    fn FormValue(&self, entry: EntryValue) -> HostValue { webapi_fetch::form_data::EntryScriptValue(self, entry) }
    /// The File a script value wraps (V8File::ToWrappable).
    fn InputFileFromValue(&self, value: &HostValue) -> Option<Arc<File>> {
        webapi_fetch::blob::FromValue(self, value).filter(|blob| blob.IsFile()).map(|blob| blob.Data().clone())
    }

    // ---- two areas: LocalDOMWindow::customElements (html's registry, a Window-owned root) ----
    pub(super) fn CustomElementRegistry(&self) -> Rc<webapi_html::custom_element_registry::NativeCustomElementRegistry> { self.custom_elements.clone() }
    pub(super) fn CustomElementRegistryValue(&self) -> HostResult {
        let id = self.EnsureObject(self.custom_elements.clone());
        self.wrappers.Publish(vec![C::Root { id, reason: webapi_window::window_members::WINDOW_OWNED_ROOT, rooted: !self.wrappers.IsContextDestroyed() }]);
        HostResult { value: self.NativeValue(id), ..Default::default() }
    }

    /// ExecutionContext teardown, in the areas' order (the order the
    /// original store ran).
    pub(super) fn ContextDestroyed(&self) {
        self.TrustedTypesContextDestroyed();
        self.HistoryContextDestroyed();
        self.NavigationContextDestroyed();
        self.XMLHttpRequestContextDestroyed();
        self.FetchContextDestroyed();
        self.MediaQueryContextDestroyed();
        if self.wrappers.MarkContextDestroyed() {
            return;
        }
        self.PerformanceContextDestroyed();
        self.GPUContextDestroyed();
        if let Some(host) = self.close_watcher_host.borrow_mut().take() {
            webapi_html::close_watcher::ContextDestroyed(&host, &self.wrappers.Objects());
        }
        webapi_fetch::abort_context::ContextDestroyed(self, &self.wrappers.Objects());
    }
}

// ---- each area's port onto the store ----
impl NativeObjectStore for WindowWrapperStore {
    type Native = dyn ScriptNativeObject;
    fn Wrappers(&self) -> &WrapperStore<dyn ScriptNativeObject> { &self.wrappers }
}
impl WindowScriptValues for WindowWrapperStore {
    fn ScriptValue(&self, script: HostValue) -> Value { value(script) }
    fn HostValueOf(&self, script: &Value) -> HostValue { host(script) }
}
impl InvocationStore for WindowWrapperStore {
    fn EventContext(&self) -> &WindowEventContext<Self> { &self.events }
    /// Two areas: an event invocation's end settles the fetch() aborts it queued.
    fn InvocationEnded(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        if self.fetch.HasFetchAborts() {
            self.RunFetchAborts(runtime);
        }
    }
}
impl webapi_fetch::wrapper_store::NativeEventWrappers for WindowWrapperStore {
    // The events area's bound Events and listener table, lent to the fetch area.
    fn BindConstructedEvent(&self, event: &EventRef) -> u64 { self.events.Events().borrow_mut().BindConstructedNative(event, || self.Allocate()) }
    fn BoundEvent(&self, id: u64) -> Option<EventRef> { self.events.Events().borrow().NativeEvent(id) }
    fn FindEventTarget(&self, matches: &mut dyn FnMut(&Rc<EventTarget>) -> bool) -> Option<u64> {
        self.events.Listeners().borrow().iter().find_map(|(id, target)| matches(target).then_some(*id))
    }
    fn CreateEventTarget(&self, id: u64) -> Option<Rc<EventTarget>> { (!self.wrappers.IsContextDestroyed()).then(|| self.events.CreateEventTarget(id)) }
}
impl webapi_fetch::wrapper_store::FetchExecutionContext for WindowWrapperStore {
    fn IsContextDestroyed(&self) -> bool { self.wrappers.IsContextDestroyed() }
    fn Document(&self) -> Option<Rc<RefCell<DOM>>> { self.events.Document().borrow().upgrade() }
    fn Clock(&self) -> Option<Rc<dyn EventClock>> { self.events.Clock() }
    fn AbortSignalContext(&self, id: u64) -> Rc<dyn AbortSignalContext> { webapi_fetch::abort_context::Context(self, id) }
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>> { WindowWrapperStore::SignalFromValue(self, value) }
    fn HasTimeoutScheduler(&self) -> bool { self.fetch.abort.HasTimeoutScheduler() }
}
/// The events area's invocation as the fetch area runs it.
struct FetchInvocation<'x, 'a, 'r>(&'x Invocation<'a, 'r>);
impl WindowEventInvocation for FetchInvocation<'_, '_, '_> {
    fn Signal(&self) -> &dyn interaction::default::core::dom::abort_signal::AbortSignalInvocation { self.0 }
    fn WithRuntime(&self, callback: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime)) { self.0.WithRuntime(callback) }
}
impl WindowFetchStore for WindowWrapperStore {
    fn FetchState(&self) -> &WindowFetchState { &self.fetch }
    fn WeakSelf(&self) -> Weak<Self> { self.self_.clone() }
    fn Exception(&self, name: &str, message: &str) -> HostValue { self.wrappers.Exception(name, message) }
    // Two areas: the fetch area runs in the events area's invocations.
    fn WithEventInvocation(&self, runtime: &mut dyn JavaScriptHostRuntime, callback: &mut dyn FnMut(&dyn WindowEventInvocation)) {
        callback(&FetchInvocation(&Invocation::new(self, runtime, None)));
    }
    fn WithScriptInvocation(&self, runtime: &mut dyn JavaScriptHostRuntime, callback: &mut dyn FnMut(&dyn ScriptInvocation)) {
        callback(&self.NavigationInvocation(runtime));
    }
    // Two areas: XMLHttpRequest's ProgressEvent is the events area's.
    fn CreateProgressEvent(&self, clock: &dyn EventClock, event_type: &str, progress: webapi_fetch::doors::XMLHttpRequestProgress) -> EventRef {
        webapi_events::script_event_binding::CreateProgressEvent(clock, event_type, progress.length_computable, progress.loaded as f64, progress.total as f64)
    }
    // Two areas: a finished load's resource timing goes to the Window area's Performance.
    fn AddResourceTiming(&self, name: String, initiator_type: &str, start: f64, end: f64) { WindowMembers::AddResourceTiming(self, name, initiator_type, start, end) }
    // Two areas (and a Page door): FormData over html's form construction.
    fn ConstructFormData(&self, args: &[HostValue], runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let constructor = self.form_data_constructor.borrow().clone();
        webapi_html::form_data::ConstructFormData(self, constructor, args, runtime)
    }
    // Two areas: an AbortSignal's EventTarget is the events area's listener target.
    fn CreateAbortTarget(&self, id: u64, signal: Weak<AbortSignal>) -> Rc<EventTarget> { self.events.CreateAbortTarget(id, signal) }
    fn WindowNamespace(&self) -> Option<JavaScriptHostObjectNamespace> { self.wrappers.Namespace() }
    // Two areas: PopStateEvent.state and window.history read the Window area's History.
    fn CurrentHistory(&self) -> Option<Rc<interaction::default::core::frame::history::History>> { self.window.history.Current() }
}
impl DataTransferStore for WindowWrapperStore {
    fn WeakSelf(&self) -> Weak<Self> { self.self_.clone() }
    // Two areas: DataTransfer's Files are the fetch area's File wrappers.
    fn FileValue(&self, file: Arc<File>) -> HostValue { self.FormValue(EntryValue::File(file)) }
    fn FileFromValue(&self, value: &HostValue) -> Option<Arc<File>> { self.InputFileFromValue(value) }
    fn FileObject(&self, file: Arc<File>) -> Rc<dyn ScriptNativeObject> { webapi_fetch::blob::Blob::FromFile(file) }
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool { self.PostWindowTask(task) }
}
impl webapi_webgpu::window_gpu::GPUStore for WindowWrapperStore {
    fn GPUState(&self) -> &webapi_webgpu::window_gpu::WindowGPUState { &self.gpu }
}
impl WindowAreaStore for WindowWrapperStore {
    fn WindowState(&self) -> &WindowAreaState { &self.window }
    fn WeakSelf(&self) -> Weak<Self> { self.self_.clone() }
    fn Clock(&self) -> Option<Rc<dyn EventClock>> { self.events.Clock() }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> { self.events.CreateEventTarget(id) }
    fn ScriptValues(&self) -> &dyn webapi_window::history::HistoryScriptValues { &ScriptValues }
    // Two areas: the Window area runs in the events area's invocations.
    fn WithEventInvocation(&self, runtime: &mut dyn JavaScriptHostRuntime, callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker)) {
        callback(&Invocation::new(self, runtime, None));
    }
    fn WithScriptInvocation(&self, runtime: &mut dyn JavaScriptHostRuntime, callback: &mut dyn FnMut(&dyn ScriptInvocation)) {
        callback(&self.NavigationInvocation(runtime));
    }
    // Two areas: MediaQueryListEvent is the events area's.
    fn CreateMediaQueryListEvent(&self, clock: &dyn EventClock, media: String, matches: bool) -> EventRef {
        webapi_events::script_event_binding::CreateMediaQueryListEvent(clock, media, matches)
    }
}
/// The fetch area's script values, for the Window area.
struct ScriptValues;
impl webapi_window::history::HistoryScriptValues for ScriptValues {
    fn Value(&self, argument: HostValue) -> Value { value(argument) }
    fn Host(&self, script: &Value) -> HostValue { host(script) }
}
impl webapi_html::close_watcher::CloseWatcherBindings for WindowWrapperStore {
    // Two areas: the fetch area's AbortSignal, the events area's EventTarget.
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>> { WindowWrapperStore::SignalFromValue(self, value) }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> { self.events.CreateEventTarget(id) }
    fn UnrootOnDestroy(&self, id: u64, native: Weak<NativeCloseWatcher>) -> Rc<dyn Fn()> {
        let (graph, store) = (self.graph.clone(), self.self_.clone());
        Rc::new(move || {
            if let Some(graph) = graph.upgrade() {
                graph.Publish([webapi_html::close_watcher::UnrootChange(id)]);
            }
            if let (Some(store), Some(native)) = (store.upgrade(), native.upgrade()) {
                store.Trace(native);
            }
        })
    }
    // A Page door.
    fn Host(&self) -> Option<doors::CloseWatcherHost> { self.close_watcher_host.borrow().clone() }
}

// ---- Page edges: the Window's Navigation and History owners and invocations ----
impl DOMJavaScriptBindings {
    /// ClearForReuse changes only this Window's current Document. Its native
    /// namespace, tracing graph, object IDs and EventTarget owners stay live.
    pub fn RebindForWindowReuse(&self) {
        self.window_store.RebindForWindowReuse(&self.document, &self.native_store);
    }
    pub fn NavigationWindowEventTarget(&self) -> Rc<EventTarget> {
        self.ListenerTarget(0)
    }
    /// The Window's Event::timeStamp context bound by the Page.
    pub(in crate::dom_bindings) fn EventTimeStampContext(&self) -> Option<Rc<dyn interaction::dispatch::core::dom::events::event::EventTimeStampContext>> {
        self.window_store.fetch.navigation.TimeStampContext()
    }
    pub fn BindNavigationTimeStampContext(&self, context: Rc<dyn interaction::dispatch::core::dom::events::event::EventTimeStampContext>) {
        self.window_store.fetch.navigation.BindTimeStampContext(context);
    }
    /// Assemble the native Window owner before exposing its Web IDL getter.
    pub fn InstallNavigationApi(&mut self, api: Rc<interaction::default::core::navigation_api::navigation_api::NavigationApi>) {
        let owner = &*self.window_store;
        owner.fetch.navigation.InstallNavigationApi(owner, api);
    }
    /// The Window's History wrapper is rooted for the context's lifetime.
    pub fn InstallHistory(&mut self, history: Rc<interaction::default::core::frame::history::History>) {
        self.window_store.InstallHistory(history);
    }
    pub fn RunNavigationInvocation(bindings: &Rc<RefCell<Self>>, runtime: &mut dyn JavaScriptHostRuntime, callback: &mut dyn FnMut(&dyn ScriptInvocation)) {
        let (owner, synthetic) = {
            let bindings = bindings.borrow();
            (bindings.window_store.clone(), bindings.services.ActiveSyntheticDispatch())
        };
        callback(&ScriptStateInvocation::new(&*owner, runtime, synthetic));
    }
    pub fn WithNavigationInvocation(&self, runtime: &mut dyn JavaScriptHostRuntime, callback: &mut dyn FnMut(&dyn ScriptInvocation)) {
        callback(&self.window_store.NavigationInvocation(runtime));
    }
    pub fn CreateNavigationEventTarget(&self) -> Rc<EventTarget> {
        self.window_store.events.CreateNavigationEventTarget(&self.window_store)
    }
    pub fn NavigationAbortContext(&self) -> Rc<dyn AbortSignalContext> {
        webapi_fetch::abort_context::Context(&*self.window_store, self.window_store.Allocate())
    }
    /// Lend Navigation's native listener invoker to the existing synchronous
    /// Interaction focus transaction. No runtime or DOM borrow crosses a call.
    pub fn DispatchNavigationDOMListeners(bindings: &Rc<RefCell<Self>>, invocation: &interaction::event::EventListenerInvocation<'_>, script: &dyn ScriptInvocation) -> interaction::event::EventListenerResult {
        let listeners = bindings.borrow().listeners.clone();
        invocation::DispatchDOMListeners(&listeners, invocation, script)
    }
}
