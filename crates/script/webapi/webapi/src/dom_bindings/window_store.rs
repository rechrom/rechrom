//! The Window's native wrapper store: one `webapi_bindings::wrapper_store::
//! WrapperStore` (Blink's DOMDataStore, the ScriptWrappable trace graph and
//! the ExecutionContext) plus each area's per-Window state. The areas own
//! their logic and state (`webapi_events::window_invocation` the script
//! invocations, `webapi_fetch::abort_context` the AbortSignal context,
//! `webapi_fetch::window_fetch` fetch / navigation / Trusted Types,
//! `webapi_window::window_members`,
//! `webapi_events::data_transfer`, `webapi_html::close_watcher`); what stays
//! here is each area's port onto the store (the store's own facts), the
//! members that hand one area's value to another, and the Page edges.
use super::*;
use interaction::abort::{AbortSignal, AbortSignalContext};
use interaction::close_watcher::NativeCloseWatcher;
use interaction::script::{ScriptInvocation, ScriptNativeObject, Value};
use interaction::events::{EventClock, EventRef};
use interaction::events::EventListenerRef;
use interaction::events::{EventTarget, ScopedEventListenerInvoker};
use interaction::fileapi::{EntryValue, File};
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
use webapi_window::window_members::{WindowAreaState, WindowAreaStore};
pub(super) use webapi_window::window_members::{PerformanceTimelineTaskRunner, WindowMembers};

// The Web Animations API's wiring (`webapi_animation`, group 9c).
mod animation_port;
// Web Storage's shared areas (`dom_storage`) under the Window area's
// localStorage / sessionStorage.
mod storage_port;

type Invocation<'a, 'r> = EventInvocation<'a, 'r, WindowWrapperStore>;
type ScriptState<'a, 'r> = ScriptStateInvocation<'a, 'r, WindowWrapperStore>;

/// LocalDOMWindow::GetFrame()'s Interaction (EventHandler, FrameSelection,
/// Editor, FocusController, the CloseWatcher stack, HTMLFormElement
/// submission) over the Window's Document, bound once per Window
/// (`DOMJavaScriptBindings::BindInteraction`). The areas call it directly,
/// each call lending its own runtime as the turn's script.
#[derive(Clone)]
pub(super) struct FrameInteraction {
    pub(super) engine: interaction::Interaction<'static>,
    pub(super) document: Rc<RefCell<DOM>>,
}

pub struct WindowWrapperStore {
    self_: Weak<Self>,
    wrappers: WrapperStore<dyn ScriptNativeObject>,
    graph: Weak<DOMHostGraph>,
    events: WindowEventContext<Self>,
    dispatching_error: Cell<bool>,
    window: WindowAreaState,
    fetch: WindowFetchState,
    pub(crate) worker_environment: std::cell::OnceCell<webapi_fetch::doors::WorkerEnvironment>,
    preferences: std::cell::Cell<crate::ExecutionContextPreferences>,
    pub(super) observers: webapi_dom::observers::WindowObservers,
    // LocalDOMWindow::GetFrame()'s Interaction, which the areas call
    // directly (form construction, the CloseWatcher stack, focus, click,
    // selection, editing, pointer capture), and the Window's
    // CustomElementRegistry.
    frame_interaction: RefCell<Option<FrameInteraction>>,
    custom_elements: Rc<webapi_html::custom_element_registry::NativeCustomElementRegistry>,
    pub(super) stream_pipes: bool,
    pub(super) xpath: bool,
    // The Window's Animation / KeyframeEffect / DocumentTimeline objects
    // (`webapi_animation::window_animations`, `animation_port`).
    animation: [Option<Box<webapi_animation::WindowAnimationState>>;
        crate::modules::WebAnimations::AVAILABLE as usize],
    // The Page's Web Storage owners (`storage_port`): the profile's
    // LocalStorageImpl and the Page's session storage namespace.
    storage_backends: storage_port::WindowStorageBackends,
}

/// The facade's facts of the generic store: `interaction`'s native objects,
/// the realm's listener-target table, the host graph, and the trace
/// children one area's object has in another (FormData / DataTransfer
/// Files).
struct Hooks(Weak<WindowWrapperStore>, Weak<DOMHostGraph>, ListenerTargets, crate::WebApiFeatures);
impl WrapperHooks<dyn ScriptNativeObject> for Hooks {
    fn IsExtension(&self, interface: &str) -> bool { self.3.modules().interfaces.contains_key(interface) }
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
        // [ActiveScriptWrappable]: the graph asks this object
        // HasPendingActivity at the next synchronization, and again after
        // each PendingActivityMayHaveChanged.
        if object.IsActiveScriptWrappable() {
            if let Some(graph) = self.1.upgrade() {
                graph.RegisterActiveScriptWrappable(id);
            }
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
        features: crate::WebApiFeatures,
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
        let performance_timeline = crate::modules::PerformanceTimeline::installed(&features);
        let stream_pipes = crate::modules::StreamPipes::installed(&features);
        let xpath = crate::modules::XPath::installed(&features);
        let animation = std::array::from_fn(|_| {
            crate::modules::WebAnimations::installed(&features).then(Box::default)
        });
        let owner = Rc::new_cyclic(|self_: &Weak<Self>| Self {
            self_: self_.clone(),
            wrappers: WrapperStore::new(Box::new(Hooks(self_.clone(), Rc::downgrade(graph), listeners.clone(), features)), next_id, classes, exception),
            graph: Rc::downgrade(graph),
            dispatching_error: Cell::new(false),
            events: WindowEventContext::new(self_.clone(), Rc::new(RefCell::new(Rc::downgrade(document))), Rc::downgrade(graph) as Weak<dyn webapi_events::event_listeners::ListenerBindingGraph>, listeners, events, current_event, event_state, clock),
            window: WindowAreaState::new(performance_timeline),
            fetch: Default::default(),
            worker_environment: Default::default(),
            preferences: Default::default(),
            observers: Default::default(),
            frame_interaction: Default::default(),
            custom_elements: Default::default(),
            stream_pipes,
            xpath,
            animation,
            storage_backends: Default::default(),
        });
        webapi_fetch::abort_context::AbortContextState::Install(&owner);
        owner
    }

    // ExecutionContext::DispatchErrorEvent (execution_context.cc:283-321).
    // An exception from an error handler goes only to the diagnostic sink.
    pub(super) fn DispatchErrorEvent(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        target: &Rc<EventTarget>,
        value: &HostValue,
        diagnostic: Option<&javascript::javascript_runtime::JavaScriptException>,
    ) -> bool {
        use interaction::events::ErrorEvent;
        use interaction::script::ScriptSourceLocation;
        let Some(clock) = self.events.Clock() else { return false };
        if self.dispatching_error.replace(true) {
            return false;
        }
        struct Reset<'a>(&'a Cell<bool>);
        impl Drop for Reset<'_> {
            fn drop(&mut self) { self.0.set(false); }
        }
        let _reset = Reset(&self.dispatching_error);
        let invocation = self.NavigationInvocation(runtime);
        let error = self.ScriptValue(value.clone());
        let message = invocation.ExceptionMessage(&error);
        let empty = || ScriptSourceLocation { url: String::new(), line: 0, column: 0 };
        let location = match diagnostic {
            Some(d) if !d.source_name.is_empty() => ScriptSourceLocation {
                url: d.source_name.clone(),
                line: d.line as u32,
                column: u32::try_from(d.column).ok().and_then(|c| c.checked_add(1)).unwrap_or(0),
            },
            _ => message.location.unwrap_or_else(empty),
        };
        // Never expose the exception object or source of a foreign script.
        let Some(document) = self.events.Document().borrow().upgrade() else { return false };
        let sanitize = {
            let document = document.borrow();
            let document = document.GetDocument();
            let origin = document.SecurityContext().Origin();
            !location.url.is_empty() && location.url != document.DocumentURL()
                && !origin.IsSameOriginWith(&dom::persistent_document::SecurityOrigin::CreateForNavigation(
                    &location.url, None, Rc::new(origin.SchemeRegistryForRequests()),
                ))
        };
        let event = EventRef::new(if sanitize {
            ErrorEvent::Create("Script error.".into(), empty(), clock.as_ref())
        } else {
            ErrorEvent::CreateForScript(
                String::from_utf16_lossy(&message.message).into(), location, error,
                invocation.WorldId(), clock.as_ref(),
            )
        });
        target.DispatchWindowEventWithTarget(
            &event,
            target.AsEventTargetRef(),
            target.AsEventTargetRef(),
            Some(invocation.EventListenerInvoker()),
        );
        let canceled = event.borrow().BaseEvent().defaultPrevented();
        canceled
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
    /// The native object bound to wrapper `id` (the host graph's
    /// ActiveScriptWrappable poll).
    pub(super) fn BoundNativeObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> { self.wrappers.ScriptObject(id) }
    /// ExecutionContext::IsContextDestroyed of this Window.
    pub(super) fn ExecutionContextDestroyed(&self) -> bool { self.wrappers.IsContextDestroyed() }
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
    pub(super) fn BindFrameInteraction(&self, frame: FrameInteraction) { *self.frame_interaction.borrow_mut() = Some(frame) }
    /// The frame's Interaction, while the Window has one.
    pub(super) fn FrameInteraction(&self) -> Option<FrameInteraction> { self.frame_interaction.borrow().clone() }
    /// One binding call on the frame's Interaction with `runtime` lent as
    /// the turn's script (the Window's ScriptState; `synthetic` is the
    /// script-dispatched Event in flight): the frame's listeners run in it,
    /// each entering its own ScriptState (JSBasedEventListener::Invoke), and
    /// the form submissions the call prepared complete before it returns.
    /// None when the Window has no frame Interaction.
    pub(super) fn WithFrameInteraction<T>(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        synthetic: Option<(HostValue, HostObjectId)>,
        run: impl FnOnce(&interaction::Interaction<'_>, &Rc<RefCell<DOM>>) -> T,
    ) -> Option<T> {
        let frame = self.FrameInteraction()?;
        let invocation = ScriptStateInvocation::new(self, runtime, synthetic);
        let scoped = frame.engine.WithScriptInvocation(&invocation);
        let result = run(&scoped, &frame.document);
        scoped.CompleteFormSubmissions(&frame.document);
        Some(result)
    }
    /// Document.execCommand (editor_command.cc) on the frame's Editor: the
    /// command is prepared in this call's ScriptState, the value checked by
    /// Trusted Types in the same runtime, then executed.
    pub(super) fn ExecuteEditorCommand(
        &self,
        name: &str,
        check_value: &mut webapi_dom::doors::DocumentEditorCommandValueCheck<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        use javascript::javascript_runtime::JavaScriptExceptionKind;
        let Some(frame) = self.FrameInteraction() else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Editing command service required");
        };
        let invocation = ScriptStateInvocation::new(self, runtime, None);
        let scoped = frame.engine.WithScriptInvocation(&invocation);
        let result = (|| {
            let prepared = match scoped.PrepareDocumentEditorCommand(&frame.document, name) {
                Ok(Some(prepared)) => prepared,
                Ok(None) => {
                    return HostResult { value: HostValue::Boolean(false), ..Default::default() };
                }
                Err(error) => {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        &format!("Editing command service required: {error:?}"),
                    );
                }
            };
            let html = prepared.IsValueInterpretedAsHtml();
            let value = match invocation.WithRuntime(|runtime| check_value(html, runtime)) {
                Ok(value) => value,
                Err(error) => return error,
            };
            match prepared.Execute(&value) {
                Ok(value) => HostResult { value: HostValue::Boolean(value), ..Default::default() },
                Err(error) => HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    &format!("Editing command service required: {error:?}"),
                ),
            }
        })();
        scoped.CompleteFormSubmissions(&frame.document);
        result
    }
    /// The CloseWatcher stack of the frame's Document (Interaction's
    /// popup lifecycle), its invocation run in the calling ScriptState.
    fn CloseWatcherHost(&self) -> Option<doors::CloseWatcherHost> {
        let frame = self.FrameInteraction()?;
        let (create, destroy) = (frame.clone(), frame);
        let store = self.self_.clone();
        Some(doors::CloseWatcherHost {
            create: Rc::new(move |host_id, target, aborted| {
                create
                    .engine
                    .CreateScriptCloseWatcher(&create.document, host_id, target, aborted)
                    .map_err(|error| error.to_string())
            }),
            invoke: Rc::new(move |watcher, request, runtime| {
                let store = store
                    .upgrade()
                    .ok_or_else(|| String::from("the CloseWatcher's Window is gone"))?;
                store
                    .WithFrameInteraction(runtime, None, |engine, document| {
                        engine
                            .InvokeScriptCloseWatcher(document, watcher, request)
                            .map_err(|error| error.to_string())
                    })
                    .unwrap_or_else(|| Err(String::from("the CloseWatcher's frame is gone")))
            }),
            destroy: Rc::new(move |watcher| {
                destroy.engine.DestroyScriptCloseWatcher(&destroy.document, watcher)
            }),
        })
    }
    /// One task with the realm runtime on the Window's host task queue (the
    /// Page's timeout door); `false` before the door is bound.
    pub(super) fn PostWindowTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool { self.fetch.abort.PostTask(task) }
    /// PostWindowTask after `delay_ms`.
    pub(super) fn PostDelayedWindowTask(&self, delay_ms: u64, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool { self.fetch.abort.PostDelayedTask(delay_ms, task) }
    /// An owned PostWindowTask over this Window's store (none once the
    /// Window is gone).
    pub(super) fn WindowTaskPoster(&self) -> Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool> {
        let store = self.self_.clone();
        Rc::new(move |task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>| {
            store.upgrade().is_some_and(|store| store.PostWindowTask(task))
        })
    }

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
    pub(super) fn RegisterAbortAlgorithm(&self, listener: &EventListenerRef, handle: Rc<dyn std::any::Any>) {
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
            V::FormData(data) => self.WrapTraced(interaction::fileapi::FormDataObject::new(Rc::unwrap_or_clone(data))),
        }
    }
    pub(in crate::dom_bindings) fn ElementInternalsValue(&self, value: &HostValue) -> Option<Option<dom::element_internals::ElementInternalsValue>> {
        use dom::element_internals::ElementInternalsValue as V;
        use interaction::fileapi::FormDataObject;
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
    pub(super) fn ContextDestroyed(&self, modules: &[Rc<dyn crate::features::WindowSupplement>]) {
        self.TrustedTypesContextDestroyed();
        self.HistoryContextDestroyed();
        self.NavigationContextDestroyed();
        self.XMLHttpRequestContextDestroyed();
        self.FetchContextDestroyed();
        self.MediaQueryContextDestroyed();
        // The Window's StorageAreas leave their areas' sources.
        self.StorageEventsContextDestroyed();
        if self.wrappers.MarkContextDestroyed() {
            return;
        }
        self.PerformanceContextDestroyed();
        for module in modules { module.context_destroyed(); }
        webapi_window::window_supplements::ContextDestroyed(self);
        let host = self.CloseWatcherHost();
        *self.frame_interaction.borrow_mut() = None;
        if let Some(host) = host {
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
    fn FetchSettings(&self) -> Option<loader::fetch::FetchClientSettings> {
        self.fetch.Settings(self.Document()?.borrow().GetDocument())
    }
    fn Preferences(&self) -> crate::ExecutionContextPreferences { self.preferences.get() }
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
    fn Signal(&self) -> &dyn interaction::abort::AbortSignalInvocation { self.0 }
    fn WithRuntime(&self, callback: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime)) { self.0.WithRuntime(callback) }
}
impl WindowFetchStore for WindowWrapperStore {
    fn CrossThreadWake(&self) -> Option<webapi_fetch::broadcast_channel::BroadcastWake> {
        self.worker_environment.get().map(|env| env.host.DocumentThreadWake())
    }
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
    fn AddResourceTiming(&self, name: String, initiator_type: &str, start: f64, end: f64, response_status: u16, content_type: &str, body_size: u64) {
        WindowMembers::AddResourceTiming(self, name, initiator_type, start, end, response_status, content_type, body_size)
    }
    // Two areas (and a Page door): FormData over html's form construction.
    fn ConstructFormData(&self, args: &[HostValue], runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        // FormData::Create(form, submitter) on the frame's HTMLFormElement
        // submission owner, in this call's ScriptState.
        let store = self.self_.clone();
        let constructor: Option<doors::FormDataConstructor> = self.FrameInteraction().map(|_| {
            Rc::new(move |form, submitter, runtime: &mut dyn JavaScriptHostRuntime| {
                let store = store.upgrade().ok_or(
                    interaction::fileapi::FormDataConstructionError::InvalidState(
                        "The form's Window is no longer active.",
                    ),
                )?;
                store
                    .WithFrameInteraction(runtime, None, |engine, document| {
                        engine.ConstructFormData(document, form, submitter)
                    })
                    .unwrap_or(Err(interaction::fileapi::FormDataConstructionError::InvalidState(
                        "The form's Frame is no longer active.",
                    )))
            }) as doors::FormDataConstructor
        });
        webapi_html::form_data::ConstructFormData(self, constructor, args, runtime)
    }
    // Two areas: an AbortSignal's EventTarget is the events area's listener target.
    fn CreateAbortTarget(&self, id: u64, signal: Weak<AbortSignal>) -> Rc<EventTarget> { self.events.CreateAbortTarget(id, signal) }
    fn WindowNamespace(&self) -> Option<JavaScriptHostObjectNamespace> { self.wrappers.Namespace() }
    // Two areas: PopStateEvent.state and window.history read the Window area's History.
    fn CurrentHistory(&self) -> Option<Rc<interaction::navigation::History>> { self.window.history.Current() }
}
impl DataTransferStore for WindowWrapperStore {
    fn WeakSelf(&self) -> Weak<Self> { self.self_.clone() }
    // Two areas: DataTransfer's Files are the fetch area's File wrappers.
    fn FileValue(&self, file: Arc<File>) -> HostValue { self.FormValue(EntryValue::File(file)) }
    fn FileFromValue(&self, value: &HostValue) -> Option<Arc<File>> { self.InputFileFromValue(value) }
    fn FileObject(&self, file: Arc<File>) -> Rc<dyn ScriptNativeObject> { webapi_fetch::blob::Blob::FromFile(file) }
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool { self.PostWindowTask(task) }
}
impl webapi_canvas::CanvasStore for WindowWrapperStore {
    // Two areas: OffscreenCanvas's EventTarget is the events area's.
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> { self.events.CreateEventTarget(id) }
    // Two areas: createImageBitmap(Blob) reads the fetch area's Blob.
    fn BlobBytes(&self, value: &HostValue) -> Option<webapi_bindings::idl::IDLResult<Arc<[u8]>>> {
        self.NativeFromValue::<webapi_fetch::blob::Blob>(value).map(|blob| blob.Bytes())
    }
    // Two areas: OffscreenCanvas.convertToBlob resolves with the fetch area's Blob.
    fn CreateBlob(&self, bytes: Arc<[u8]>, content_type: &str) -> HostValue {
        let blob = webapi_fetch::blob::Blob::FromBytes(bytes, webapi_fetch::blob::Blob::NormalizeType(content_type));
        self.NativeValue(webapi_fetch::blob::Wrap(self, blob).id)
    }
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
    // Two areas: a timing entry's DOMRectReadOnly is the DOM area's geometry object.
    fn CreateDOMRectReadOnly(&self, x: f64, y: f64, width: f64, height: f64) -> Rc<dyn ScriptNativeObject> {
        use webapi_dom::geometry::{DOMRectNative, GeometryObject};
        Rc::new(webapi_dom::script_wrappers::NativeGeometry(GeometryObject::Rect(Rc::new(
            DOMRectNative::new(x, y, width, height, false),
        ))))
    }
    // The Window's StorageArea over the Page's shared Web Storage area of
    // the Window's storage key, registered as a source of its storage
    // events (`storage_port`).
    fn CreateStorageArea(
        &self,
        storage_type: webapi_window::storage::StorageType,
    ) -> Rc<webapi_window::storage::StorageArea> {
        self.CreateStorageAreaFor(storage_type)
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
    // The frame's Interaction.
    fn Host(&self) -> Option<doors::CloseWatcherHost> { self.CloseWatcherHost() }
}

// ---- Page edges: the Window's Navigation and History owners and invocations ----
impl DOMJavaScriptBindings {
    pub(crate) fn SetExecutionContextPreferences(&self, preferences: crate::ExecutionContextPreferences) {
        // Each document has a native store. A reused Window also retains
        // the store of its initial empty Document.
        self.native_store.preferences.set(preferences);
        self.window_store.preferences.set(preferences);
    }
    pub(crate) fn ExecutionContextPreferences(&self) -> crate::ExecutionContextPreferences {
        self.window_store.preferences.get()
    }
    /// ClearForReuse changes only this Window's current Document. Its native
    /// namespace, tracing graph, object IDs and EventTarget owners stay live.
    pub fn RebindForWindowReuse(&self) {
        self.window_store.RebindForWindowReuse(&self.document, &self.native_store);
    }
    pub fn NavigationWindowEventTarget(&self) -> Rc<EventTarget> {
        self.ListenerTarget(0)
    }
    /// The Window's Event::timeStamp context bound by the Page.
    pub(in crate::dom_bindings) fn EventTimeStampContext(&self) -> Option<Rc<dyn interaction::events::EventTimeStampContext>> {
        self.window_store.fetch.navigation.TimeStampContext()
    }
    pub fn BindNavigationTimeStampContext(&self, context: Rc<dyn interaction::events::EventTimeStampContext>) {
        self.window_store.fetch.navigation.BindTimeStampContext(context);
    }
    /// Assemble the native Window owner before exposing its Web IDL getter.
    pub fn InstallNavigationApi(&mut self, api: Rc<interaction::navigation::NavigationApi>) {
        let owner = &*self.window_store;
        owner.fetch.navigation.InstallNavigationApi(owner, api);
    }
    /// The Window's History wrapper is rooted for the context's lifetime.
    pub fn InstallHistory(&mut self, history: Rc<interaction::navigation::History>) {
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
    pub fn DispatchNavigationDOMListeners(bindings: &Rc<RefCell<Self>>, invocation: &interaction::events::EventListenerInvocation<'_>, script: &dyn ScriptInvocation) -> interaction::events::EventListenerResult {
        let (listeners, attributes) = {
            let this = bindings.borrow();
            (this.listeners.clone(), this.event_handler_attributes.clone())
        };
        attributes.Apply();
        invocation::DispatchDOMListeners(&listeners, invocation, script)
    }
}

// Services shared by optional Window supplements. Ownership stays in this Window.
impl WindowWrapperStore {
    pub fn PreferRgba8Canvas(&self) -> bool { self.preferences.get().prefer_rgba8_canvas }
    pub fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        self.events.CreateEventTarget(id)
    }
    pub fn EventClock(&self) -> Option<Rc<dyn EventClock>> {
        self.events.Clock()
    }
    pub fn WithEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    ) {
        callback(&Invocation::new(self, runtime, None));
    }
    /// The Window's host task queue (the Page's
    /// timeout door).
    pub fn ScheduleTask(&self, delay_ms: u64, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        if delay_ms == 0 {
            self.PostWindowTask(task)
        } else {
            self.PostDelayedWindowTask(delay_ms, task)
        }
    }
    pub fn BoundEvent(&self, id: u64) -> Option<EventRef> {
        self.events.Events().borrow().NativeEvent(id)
    }
    pub fn BindConstructedEvent(&self, event: &EventRef) -> u64 {
        self.events.Events().borrow_mut().BindConstructedNative(event, || self.Allocate())
    }
    pub fn ScriptValue(&self, value_: HostValue) -> Value {
        value(value_)
    }
    pub fn HostValue(&self, script: &Value) -> HostValue {
        host(script)
    }
}
