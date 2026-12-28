//! The Window's script invocations over the executing VM (moved from the
//! facade's `dom_bindings/window_store.rs` and `window_store/navigation.rs`):
//! the event invocation that runs listeners and AbortSignal algorithms
//! ([`EventInvocation`], bindings/core/v8 JSBasedEventListener over the
//! current host runtime) and the ScriptState invocation of Promise-based
//! and serializing bindings ([`ScriptStateInvocation`], Blink ScriptState /
//! ScriptPromise / SerializedScriptValue over the same runtime), plus
//! EventTarget::dispatchEventForBindings of a native Event and
//! EventTarget::Create.
//!
//! The per-Window state (listener-target table, bound Events, the current
//! event slot, the handler wrapper, the realm and the current Document's
//! store) is [`WindowEventContext`], held by the Window's wrapper store and
//! lent as [`InvocationStore`]. The Window's script value representation
//! (the fetch area's native script values) arrives through
//! [`WindowScriptValues`].

use crate::bound_events::BoundEvents;
use crate::event_listener_invocation;
use crate::event_listeners::{
    CreateAbortTarget, CreateGenericTarget, Listener, ListenerBindingGraph, ListenerTargets,
    NativeEventContext,
};
use interaction::abort::{AbortSignal, AbortSignalInvocation};
use interaction::navigation::NavigateEventOwner;
use interaction::script::{
    NativeMicrotask, PromiseReaction, ScriptExceptionMessage, ScriptInvocation,
    ScriptNativeObject, ScriptPromise, ScriptPromiseCapability, ScriptSourceLocation, Value,
};
use interaction::events::{
    EventClock, EventListenerRef, EventRef, EventTarget, ExecutionContext,
    ScopedEventListenerInvoker,
};
use javascript::javascript_runtime::{
    HostContinuation, HostObjectId, HostObjectRef, HostObjectTraceChange as C, HostResult,
    HostValue, JavaScriptException, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostRuntime,
    JavaScriptNativeFunction, JavaScriptNull, JavaScriptRealm, WeakJavaScriptRealm,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use webapi_bindings::wrapper_store::NativeObjectStore;

/// The Window's script value representation (a native field's rooted or
/// traced script value), which the fetch area owns.
pub trait WindowScriptValues {
    /// Wrap a host value as a native script value.
    fn ScriptValue(&self, value: HostValue) -> Value;
    /// The live host value of a native script value.
    fn HostValueOf(&self, value: &Value) -> HostValue;
}

/// The Window's wrapper store as its invocations borrow it.
pub trait InvocationStore:
    NativeObjectStore<Native = dyn ScriptNativeObject> + WindowScriptValues + Sized
{
    /// The events area's state of this Window.
    fn EventContext(&self) -> &WindowEventContext<Self>;
    /// The end of one invocation: the fetch() aborts its abort steps queued
    /// settle now (the fetch area's FetchManager::Loader::Abort).
    fn InvocationEnded(&self, runtime: &mut dyn JavaScriptHostRuntime);
}

/// The events area's per-Window state in the Window's wrapper store.
pub struct WindowEventContext<S> {
    owner: Weak<S>,
    document: NativeEventContext,
    current_document: RefCell<Weak<S>>,
    graph: Weak<dyn ListenerBindingGraph>,
    listeners: ListenerTargets,
    events: Rc<RefCell<BoundEvents>>,
    current_event: RefCell<Rc<RefCell<Option<HostValue>>>>,
    event_state: Rc<RefCell<Option<JavaScriptFunction>>>,
    handler_wrapper: RefCell<Option<JavaScriptFunction>>,
    realm: RefCell<WeakJavaScriptRealm>,
    clock: Option<Rc<dyn EventClock>>,
}

impl<S: InvocationStore> WindowEventContext<S> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        owner: Weak<S>,
        document: NativeEventContext,
        graph: Weak<dyn ListenerBindingGraph>,
        listeners: ListenerTargets,
        events: Rc<RefCell<BoundEvents>>,
        current_event: Rc<RefCell<Option<HostValue>>>,
        event_state: Rc<RefCell<Option<JavaScriptFunction>>>,
        clock: Option<Rc<dyn EventClock>>,
    ) -> Self {
        Self {
            current_document: RefCell::new(owner.clone()),
            owner,
            document,
            graph,
            listeners,
            events,
            current_event: RefCell::new(current_event),
            event_state,
            handler_wrapper: Default::default(),
            realm: Default::default(),
            clock,
        }
    }
    /// The Window's document slot (listener contexts read it).
    pub fn Document(&self) -> NativeEventContext {
        self.document.clone()
    }
    pub fn Clock(&self) -> Option<Rc<dyn EventClock>> {
        self.clock.clone()
    }
    pub fn Listeners(&self) -> &ListenerTargets {
        &self.listeners
    }
    pub fn Events(&self) -> &Rc<RefCell<BoundEvents>> {
        &self.events
    }
    pub fn BindCurrentEvent(&self, slot: Rc<RefCell<Option<HostValue>>>) {
        *self.current_event.borrow_mut() = slot;
    }
    pub fn BindRuntime(&self, realm: &JavaScriptRealm) {
        *self.realm.borrow_mut() = realm.Downgrade();
    }
    pub fn BindHandlerWrapper(&self, callback: &JavaScriptFunction) {
        *self.handler_wrapper.borrow_mut() = Some(callback.clone());
    }
    /// ClearForReuse: the Window's current Document and its store.
    pub fn RebindForWindowReuse(&self, document: Weak<RefCell<dom::DOM>>, current: &Rc<S>) {
        *self.document.borrow_mut() = document;
        *self.current_document.borrow_mut() = Rc::downgrade(current);
    }
    /// A generic EventTarget of this realm for the native object bound at
    /// `id` (EventTarget::Create's target).
    pub fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        CreateGenericTarget(self.document.clone(), self.graph.clone(), id)
            .EventTarget()
            .expect("a generic EventTarget")
    }
    /// The EventTarget of the AbortSignal bound at `id`.
    pub fn CreateAbortTarget(&self, id: u64, signal: Weak<AbortSignal>) -> Rc<EventTarget> {
        CreateAbortTarget(id, self.document.clone(), self.graph.clone(), signal)
    }
    /// The Window's NavigationAPI event targets: a generic EventTarget in
    /// the listener table at a fresh id.
    pub fn CreateNavigationEventTarget(&self, store: &S) -> Rc<EventTarget> {
        let id = store.Allocate();
        let target = self.CreateEventTarget(id);
        self.listeners.borrow_mut().insert(id, target.clone());
        target
    }
}

/// EventTarget::Create (event_target.cc): a generic EventTargetImpl owned
/// and traced by this realm; `None` once the context is destroyed.
pub fn CreateGenericEventTarget<S: InvocationStore>(store: &S) -> Option<u64> {
    if store.IsContextDestroyed() {
        return None;
    }
    let context = store.EventContext();
    let id = store.Allocate();
    let target = CreateGenericTarget(context.document.clone(), context.graph.clone(), id);
    store.StoreAt(id, target.clone());
    store.Trace(target);
    Some(id)
}

/// The native EventTarget of wrapper `id`.
pub fn NativeTarget<S: InvocationStore>(store: &S, id: u64) -> Option<Rc<EventTarget>> {
    store.ScriptObject(id)?.EventTarget()
}

/// Fire `invocation.event`'s listeners on the listener target of its
/// current target node with `script`'s invoker (Navigation's listeners in
/// Interaction's focus transaction).
pub fn DispatchDOMListeners(
    listeners: &ListenerTargets,
    invocation: &interaction::events::EventListenerInvocation<'_>,
    script: &dyn ScriptInvocation,
) -> interaction::events::EventListenerResult {
    let target = listeners
        .borrow()
        .get(&invocation.current_target_node_id)
        .cloned();
    let (Some(target), event) = (target, invocation.event) else {
        return Default::default();
    };
    target.FireEventListenersWithInvoker(event, Some(script.EventListenerInvoker()));
    let event = event.borrow();
    let event = event.BaseEvent();
    interaction::events::EventListenerResult {
        prevent_default: event.defaultPrevented(),
        stop_propagation: event.PropagationStopped(),
        stop_immediate_propagation: event.ImmediatePropagationStopped(),
    }
}

/// One event invocation of the Window over the current host runtime: the
/// AbortSignal algorithms' invocation and the listener invoker.
pub struct EventInvocation<'a, 'runtime, S: InvocationStore> {
    owner: &'a S,
    runtime: RefCell<&'runtime mut dyn JavaScriptHostRuntime>,
    native_events: RefCell<Vec<u64>>,
    synthetic: Option<(HostValue, u64)>,
}

impl<'a, 'runtime, S: InvocationStore> EventInvocation<'a, 'runtime, S> {
    pub fn new(
        owner: &'a S,
        runtime: &'runtime mut dyn JavaScriptHostRuntime,
        synthetic: Option<(HostValue, u64)>,
    ) -> Self {
        Self {
            owner,
            runtime: RefCell::new(runtime),
            native_events: Default::default(),
            synthetic,
        }
    }
    /// Run `callback` with the invocation's host runtime.
    pub fn WithRuntime(&self, callback: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime)) {
        callback(&mut **self.runtime.borrow_mut());
    }
    fn Value(&self, value: HostValue) -> Value {
        self.owner.ScriptValue(value)
    }
    fn Host(&self, value: &Value) -> HostValue {
        self.owner.HostValueOf(value)
    }
}

impl<S: InvocationStore> AbortSignalInvocation for EventInvocation<'_, '_, S> {
    fn IsUndefined(&self, value: &Value) -> bool {
        let value = self.Host(value);
        self.runtime.borrow_mut().IsUndefined(&value)
    }
    fn Undefined(&self) -> Value {
        self.Value(HostValue::default())
    }
    fn DOMException(&self, name: &'static str, message: &str) -> Value {
        let error = self.owner.Exception(name, message);
        let captured = self.runtime.borrow_mut().CaptureExceptionStack(
            &error,
            &HostValue::String(name.into()),
            &HostValue::String(message.into()),
        );
        assert!(
            captured.thrown.is_none() && captured.exception.is_none(),
            "native AbortSignal DOMException stack capture"
        );
        self.Value(captured.value)
    }
    fn KeepAlive(&self, values: &[Value]) -> Box<dyn Any> {
        Box::new(values.iter().map(|v| self.Host(v)).collect::<Vec<_>>())
    }
    fn EventListenerInvoker(&self) -> &dyn ScopedEventListenerInvoker {
        self
    }
}

impl<S: InvocationStore> ScopedEventListenerInvoker for EventInvocation<'_, '_, S> {
    fn Invoke(&self, selected: &EventListenerRef, _: Option<&dyn ExecutionContext>, event: &EventRef) {
        let listener = Listener::From(selected.as_ref());
        // JSEventHandler::InvokeInternal step 1 (js_event_handler.cc:62-65):
        // a content attribute handler compiles on first use.
        listener.EnsureCompiled(
            &mut **self.runtime.borrow_mut(),
            &mut |runtime: &mut dyn JavaScriptHostRuntime, error: &HostValue| {
                runtime.ReportException(error);
            },
        );
        let Some(callback) = listener.callback.Resolve() else {
            return;
        };
        let context = self.owner.EventContext();
        let id = context
            .events
            .borrow_mut()
            .BindNative(event, listener.target, || self.owner.Allocate());
        if !self.native_events.borrow().contains(&id) {
            self.native_events.borrow_mut().push(id);
        }
        use interaction::events::PassiveMode;
        let passive = !matches!(
            event.borrow().BaseEvent().HandlingPassive(),
            PassiveMode::kNotPassive | PassiveMode::kNotPassiveDefault
        );
        context.events.borrow_mut().SetNativePassive(id, passive);
        if let (Some((argument, target)), Some(update)) =
            (self.synthetic.as_ref(), context.event_state.borrow().clone())
        {
            use interaction::events::{EventTargetKind, PhaseType};
            let (target, phase) = {
                let owner = event.borrow();
                let base = owner.BaseEvent();
                let target = base
                    .target()
                    .and_then(|event_target| match event_target.Kind() {
                        EventTargetKind::Window => Some(0),
                        EventTargetKind::Node => event_target.ToNode().map(|node| node.Id()),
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
                    HostValue::Object(HostObjectRef { id: listener.target }),
                    HostValue::Number(phase as f64),
                    HostValue::Boolean(passive),
                    HostValue::Object(HostObjectRef { id }),
                ],
            );
        }
        let wrapper = if listener.attribute {
            context.handler_wrapper.borrow().clone()
        } else {
            None
        };
        let mut report = |runtime: &mut dyn JavaScriptHostRuntime, error: &HostValue, site: Option<&JavaScriptException>| {
            runtime.ReportExceptionAt(error, site);
        };
        let event_type = event.borrow().BaseEvent().r#type().to_owned();
        let special_error_event = listener.attribute
            && listener.target == 0
            && event_type == "error"
            && event.Typed::<interaction::events::ErrorEvent>().is_some();
        event_listener_invocation::Invocation {
            listener,
            callback: &callback,
            runtime: &self.runtime,
            receiver: HostValue::Object(HostObjectRef { id: listener.target }),
            argument: self
                .synthetic
                .as_ref()
                .map(|(argument, _)| argument.clone())
                .unwrap_or(HostValue::Object(HostObjectRef { id })),
            handler_wrapper: wrapper,
            special_error_event,
            before_unload_handler: listener.IsOnBeforeUnloadEventHandler(&event_type),
            current_event: context.current_event.borrow().clone(),
            report_error: RefCell::new(&mut report),
        }
        .Invoke(event);
    }
}

impl<S: InvocationStore> Drop for EventInvocation<'_, '_, S> {
    fn drop(&mut self) {
        self.owner.InvocationEnded(&mut **self.runtime.borrow_mut());
        let context = self.owner.EventContext();
        for &id in self.native_events.borrow().iter() {
            context.events.borrow_mut().EndNative(id);
            if let (Some((argument, target)), Some(update)) =
                (self.synthetic.as_ref(), context.event_state.borrow().clone())
            {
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

/// EventTarget::dispatchEventForBindings of wrapper `receiver` with the
/// native Event `native` (or one created from the arguments), in the
/// Window's event invocation.
#[allow(clippy::too_many_arguments)]
pub fn PrepareNativeDispatch<S: InvocationStore>(
    owner: &Rc<S>,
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
    let owner = owner.clone();
    Box::new(move |runtime| {
        if !constructed && matches!(argument, HostValue::Retained(_, _)) {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "native Event wrapper belongs to another document namespace",
            );
        }
        let Some(target) = NativeTarget(&*owner, receiver) else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "Illegal EventTarget invocation",
            );
        };
        let Some(clock) = owner.EventContext().clock.clone() else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "native EventTarget clock is unavailable",
            );
        };
        use interaction::events::{Event, EventInit, ExceptionState};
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
        let invocation = EventInvocation::new(
            &*owner,
            runtime,
            constructed.then_some((argument, receiver)),
        );
        let mut exception = Exception(None);
        let result =
            target.dispatchEventForBindingsWithInvoker(&event, &mut exception, &invocation);
        if let Some(message) = exception.0 {
            return HostResult {
                thrown: Some(invocation.Host(&invocation.DOMException("InvalidStateError", message))),
                ..Default::default()
            };
        }
        // Native event construction/target assignment also occurs when the
        // target has no listeners; retain one wrapper for subsequent redispatch.
        let id = owner
            .EventContext()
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

/// The Window's ScriptState invocation (Promise-based, serializing and
/// intercepting bindings) over the event invocation's runtime.
pub struct ScriptStateInvocation<'a, 'runtime, S: InvocationStore>(EventInvocation<'a, 'runtime, S>);

impl<'a, 'runtime, S: InvocationStore> ScriptStateInvocation<'a, 'runtime, S> {
    pub fn new(
        owner: &'a S,
        runtime: &'runtime mut dyn JavaScriptHostRuntime,
        synthetic: Option<(HostValue, HostObjectId)>,
    ) -> Self {
        Self(EventInvocation::new(owner, runtime, synthetic))
    }
    /// The runtime this ScriptState lends, for a binding step that runs
    /// script between two native steps of the same call (Document.execCommand's
    /// Trusted Types check between preparing and executing the command).
    pub fn WithRuntime<T>(&self, run: impl FnOnce(&mut dyn JavaScriptHostRuntime) -> T) -> T {
        run(&mut **self.0.runtime.borrow_mut())
    }
    fn Result(&self, result: HostResult) -> Result<Value, Value> {
        if let Some(thrown) = result.thrown {
            return Err(self.0.Value(thrown));
        }
        if let Some(error) = result.exception {
            let error = self
                .0
                .runtime
                .borrow_mut()
                .NewError(error.kind, &error.message);
            return Err(self.0.Value(error));
        }
        Ok(self.0.Value(result.value))
    }
    fn Function(&self, callback: Rc<dyn JavaScriptNativeFunction>) -> Result<JavaScriptFunction, Value> {
        let result = self.0.runtime.borrow_mut().CreateNativeFunction(callback);
        let function = self.Result(result)?;
        match self.0.Host(&function) {
            HostValue::JavaScriptFunction(function) => Ok(function),
            _ => unreachable!("CreateNativeFunction returns a native function"),
        }
    }
    fn Callback(&self, action: Action) -> Result<JavaScriptFunction, Value> {
        let captures = match &action {
            Action::Reaction(reaction) => reaction.Captures(),
            Action::Microtask(task) => task.Captures(),
        };
        let captures = captures
            .into_iter()
            .map(|owner| self.0.Host(&self.NativeObjectValue(owner)))
            .collect();
        self.Function(Rc::new(ScriptCallback {
            owner: self.0.owner.EventContext().owner.clone(),
            action,
            captures,
        }))
    }
    fn SerializationError(&self, error: javascript::JavaScriptSerializationError) -> Value {
        match error {
            javascript::JavaScriptSerializationError::Exception { value: thrown, .. } => {
                self.0.Value(thrown)
            }
            javascript::JavaScriptSerializationError::DataCloneError(message) => {
                self.DOMException("DataCloneError", &message)
            }
        }
    }
}

impl<S: InvocationStore> ScriptInvocation for ScriptStateInvocation<'_, '_, S> {
    fn ExceptionMessage(&self, v: &Value) -> ScriptExceptionMessage {
        let v = self.0.Host(v);
        let message = self.0.runtime.borrow_mut().ExceptionMessage(&v);
        ScriptExceptionMessage {
            message: message.message,
            location: message.location.map(location),
        }
    }
    fn TaskAttributionTracker(&self) -> Option<Rc<dom_values::task_attribution::TaskAttributionTracker>> {
        Some(self.0.runtime.borrow().TaskAttributionTracker())
    }
    fn IsInContext(&self) -> bool {
        self.0.runtime.borrow().IsInContext()
    }
    fn EventListenerInvoker(&self) -> &dyn ScopedEventListenerInvoker {
        self
    }
    fn ContextIsValid(&self) -> bool {
        !self.0.owner.IsContextDestroyed() && self.0.runtime.borrow().CallbackContext().ContextIsValid()
    }
    fn WorldIdentity(&self) -> u64 {
        self.0.runtime.borrow().CallbackContext().Identity()
    }
    fn WorldId(&self) -> i32 {
        self.0.runtime.borrow().CallbackContext().WorldId()
    }
    fn CaptureStackSourceLocation(&self) -> Option<ScriptSourceLocation> {
        self.0.runtime.borrow().CaptureSourceLocation(0).map(location)
    }
    fn ScriptToolInvocationId(&self) -> Option<[u64; 2]> {
        self.0.runtime.borrow().ScriptToolInvocationId()
    }
    fn WithWorld(&self, world: u64, callback: &mut dyn FnMut(&dyn ScriptInvocation)) {
        // Navigation's bindings are invoked in their originating ScriptState.
        // Another realm must be lent by its own Window before reaching here.
        if self.WorldIdentity() == world && self.ContextIsValid() {
            callback(self);
        }
    }
    fn WithRunMicrotasksScope(&self, callback: &mut dyn FnMut()) {
        let scope = self.0.runtime.borrow_mut().DeferMicrotaskCheckpoint();
        let outermost = scope.IsOutermost();
        callback();
        drop(scope);
        if outermost {
            self.0.runtime.borrow_mut().PerformMicrotaskCheckpoint();
        }
    }
    fn Undefined(&self) -> Value {
        self.0.Value(HostValue::default())
    }
    fn Null(&self) -> Value {
        self.0.Value(HostValue::Null(JavaScriptNull))
    }
    fn IsUndefined(&self, v: &Value) -> bool {
        let v = self.0.Host(v);
        self.0.runtime.borrow_mut().IsUndefined(&v)
    }
    fn IsNull(&self, v: &Value) -> bool {
        let v = self.0.Host(v);
        self.0.runtime.borrow_mut().IsNull(&v)
    }
    fn IsCallable(&self, v: &Value) -> bool {
        let v = self.0.Host(v);
        self.0.runtime.borrow_mut().IsCallable(&v)
    }
    fn IsObject(&self, v: &Value) -> bool {
        let v = self.0.Host(v);
        self.0.runtime.borrow_mut().IsObject(&v)
    }
    fn String(&self, v: &[u16]) -> Value {
        self.0.Value(HostValue::String16(v.into()))
    }
    fn ToString(&self, v: &Value) -> Result<Vec<u16>, Value> {
        let v = self.0.Host(v);
        let result = self.0.runtime.borrow_mut().ToString(&v);
        let result = self.Result(result)?;
        Ok(self
            .PrimitiveString(&result)
            .expect("ToString returns string"))
    }
    fn ToInt32(&self, v: &Value) -> Result<i32, Value> {
        let v = self.0.Host(v);
        let result = self.0.runtime.borrow_mut().ToInt32(&v);
        match self.0.Host(&self.Result(result)?) {
            HostValue::Number(v) => Ok(v as i32),
            _ => unreachable!(),
        }
    }
    fn ToNumber(&self, v: &Value) -> Result<f64, Value> {
        let v = self.0.Host(v);
        let result = self.0.runtime.borrow_mut().ToNumber(&v);
        match self.0.Host(&self.Result(result)?) {
            HostValue::Number(v) => Ok(v),
            _ => unreachable!("ToNumber returns a number"),
        }
    }
    fn Get(&self, v: &Value, property: &str) -> Result<Value, Value> {
        let v = self.0.Host(v);
        let result = self.0.runtime.borrow_mut().GetProperty(&v, property);
        self.Result(result)
    }
    fn TypeError(&self, message: &[u16]) -> Value {
        let result = self.0.runtime.borrow_mut().NewTypeError(message);
        self.0.Value(result.thrown.unwrap_or(result.value))
    }
    fn RangeError(&self, message: &[u16]) -> Value {
        let error = self.0.runtime.borrow_mut().NewError(
            javascript::javascript_runtime::JavaScriptExceptionKind::kRangeError,
            &String::from_utf16_lossy(message),
        );
        self.0.Value(error)
    }
    fn EvaluateClassicScript(&self, source: &[u16], base_url: &str) -> Result<Value, Value> {
        let result = self
            .0
            .runtime
            .borrow_mut()
            .EvaluateClassicScript(source, base_url);
        self.Result(result)
    }
    fn PrimitiveString(&self, v: &Value) -> Option<Vec<u16>> {
        let v = self.0.Host(v);
        self.0
            .runtime
            .borrow_mut()
            .PrimitiveString(&v)
            .map(|s| s.to_vec())
    }
    fn DOMException(&self, name: &'static str, message: &str) -> Value {
        AbortSignalInvocation::DOMException(&self.0, name, message)
    }
    fn Call(&self, function: &Value, receiver: &Value, args: &[Value]) -> Result<Value, Value> {
        let args = args.iter().map(|v| self.0.Host(v)).collect::<Vec<_>>();
        let (function, receiver) = (self.0.Host(function), self.0.Host(receiver));
        let result = self
            .0
            .runtime
            .borrow_mut()
            .CallValue(&function, &receiver, &args);
        self.Result(result)
    }
    fn ReportException(&self, v: &Value) {
        let v = self.0.Host(v);
        self.0.runtime.borrow_mut().ReportException(&v);
    }
    fn NewPromiseCapability(&self) -> Result<ScriptPromiseCapability, Value> {
        let result = self.0.runtime.borrow_mut().NewPromiseCapability();
        let capability = result.map_err(|error| {
            let error = self
                .0
                .runtime
                .borrow_mut()
                .NewError(error.kind, &error.message);
            self.0.Value(error)
        })?;
        Ok(ScriptPromiseCapability {
            promise: ScriptPromise(self.0.Value(capability.promise)),
            resolve: self.0.Value(HostValue::JavaScriptFunction(capability.resolve)),
            reject: self.0.Value(HostValue::JavaScriptFunction(capability.reject)),
        })
    }
    fn PromiseResolve(&self, v: Value) -> Result<ScriptPromise, Value> {
        let v = self.0.Host(&v);
        let result = self.0.runtime.borrow_mut().PromiseResolve(&v);
        self.Result(result).map(ScriptPromise)
    }
    fn PerformPromiseThen(
        &self,
        promise: &ScriptPromise,
        fulfilled: Rc<dyn PromiseReaction>,
        rejected: Rc<dyn PromiseReaction>,
    ) -> Result<(), Value> {
        let fulfilled = self.Callback(Action::Reaction(fulfilled))?;
        let rejected = self.Callback(Action::Reaction(rejected))?;
        let promise = self.0.Host(&promise.0);
        let result = self
            .0
            .runtime
            .borrow_mut()
            .PerformPromiseThen(&promise, &fulfilled, &rejected);
        self.Result(result).map(|_| ())
    }
    fn MarkPromiseHandled(&self, promise: &ScriptPromise) {
        let promise = self.0.Host(&promise.0);
        let result = self.0.runtime.borrow_mut().MarkPromiseHandled(&promise);
        assert!(self.Result(result).is_ok(), "native navigation Promise");
    }
    fn EnqueueMicrotask(&self, task: Rc<dyn NativeMicrotask>) -> Result<(), Value> {
        let callback = self.Callback(Action::Microtask(task))?;
        let result = self.0.runtime.borrow_mut().EnqueueMicrotask(&callback);
        self.Result(result).map(|_| ())
    }
    fn NativeObjectValue(&self, object: Rc<dyn ScriptNativeObject>) -> Value {
        let id = self.0.owner.EnsureObject(object.clone());
        self.0.owner.Trace(object);
        self.0.Value(self.0.owner.NativeValue(id))
    }
    fn TraceNativeObject(&self, object: Rc<dyn ScriptNativeObject>) {
        self.0.owner.Trace(object);
    }
    fn KeepAlive(&self, values: &[Value]) -> Box<dyn Any> {
        Box::new(values.iter().map(|v| self.0.Host(v)).collect::<Vec<_>>())
    }
    fn SerializeForStorage(
        &self,
        v: &Value,
    ) -> Result<Rc<dyn navigation_history::SerializedScriptValue>, Value> {
        let v = self.0.Host(v);
        let result = self.0.runtime.borrow_mut().SerializeForStorage(&v);
        result
            .map(|v| {
                Rc::new(SerializedValue(v)) as Rc<dyn navigation_history::SerializedScriptValue>
            })
            .map_err(|e| self.SerializationError(e))
    }
    fn SerializeWithTransfer(
        &self,
        v: &Value,
        buffers: &[Value],
    ) -> Result<Rc<dyn navigation_history::SerializedScriptValue>, Value> {
        let v = self.0.Host(v);
        let buffers = buffers.iter().map(|b| self.0.Host(b)).collect::<Vec<_>>();
        let result = self.0.runtime.borrow_mut().SerializeWithTransfer(&v, &buffers);
        result
            .map(|v| {
                Rc::new(SerializedValue(v)) as Rc<dyn navigation_history::SerializedScriptValue>
            })
            .map_err(|e| self.SerializationError(e))
    }
    fn Deserialize(
        &self,
        v: &Rc<dyn navigation_history::SerializedScriptValue>,
    ) -> Result<Value, Value> {
        let storage = javascript::SerializedScriptValue::FromStorageBytes(v.StorageBytes());
        let result = self.0.runtime.borrow_mut().Deserialize(&storage);
        result
            .map(|v| self.0.Value(v))
            .map_err(|e| self.SerializationError(e))
    }
    fn DeserializeWithMessagePorts(
        &self,
        v: &Rc<dyn navigation_history::SerializedScriptValue>,
        message_ports: &[Value],
    ) -> Result<Value, Value> {
        let storage = javascript::SerializedScriptValue::FromStorageBytes(v.StorageBytes());
        let ports = message_ports.iter().map(|port| self.0.Host(port)).collect::<Vec<_>>();
        let result = self
            .0
            .runtime
            .borrow_mut()
            .DeserializeWithMessagePorts(&storage, &ports);
        result
            .map(|v| self.0.Value(v))
            .map_err(|e| self.SerializationError(e))
    }
    fn ToBoolean(&self, v: &Value) -> bool {
        let v = self.0.Host(v);
        self.0.runtime.borrow_mut().ToBoolean(&v)
    }
    /// V8BufferSource::Create + DOMArrayPiece: a TypedArray's byte range, an
    /// ArrayBuffer's (or SharedArrayBuffer's) whole contents, or a
    /// DataView's byte range. The ArrayBuffer and DataView cases read through
    /// a Uint8Array over the same bytes (the realm's %Uint8Array%).
    fn BufferSourceBytes(&self, v: &Value) -> Option<Vec<u8>> {
        let v = self.0.Host(v);
        if let HostValue::Bytes(bytes) = &v {
            return Some(bytes.to_vec());
        }
        let mut guard = self.0.runtime.borrow_mut();
        let runtime: &mut dyn JavaScriptHostRuntime = &mut **guard;
        if let Some(bytes) = runtime.ReadTypedArray(&v) {
            return Some(bytes);
        }
        if !runtime.IsObject(&v) {
            return None;
        }
        let global = runtime.GlobalObject();
        let object = runtime.GetProperty(&global, "Object").value;
        let prototype = runtime.GetProperty(&object, "prototype").value;
        let to_string = runtime.GetProperty(&prototype, "toString").value;
        let tag = runtime.CallValue(&to_string, &v, &[]);
        if tag.thrown.is_some() || tag.exception.is_some() {
            return None;
        }
        let tag = runtime.PrimitiveString(&tag.value).map(|units| String::from_utf16_lossy(&units))?;
        let uint8_array = runtime.GetProperty(&global, "Uint8Array").value;
        let arguments = match tag.as_str() {
            "[object ArrayBuffer]" | "[object SharedArrayBuffer]" => vec![v.clone()],
            "[object DataView]" => {
                let buffer = runtime.GetProperty(&v, "buffer").value;
                let offset = runtime.GetProperty(&v, "byteOffset").value;
                let length = runtime.GetProperty(&v, "byteLength").value;
                vec![buffer, offset, length]
            }
            _ => return None,
        };
        let view = runtime.Construct(&uint8_array, &arguments, &uint8_array);
        if view.thrown.is_some() || view.exception.is_some() {
            return None;
        }
        runtime.ReadTypedArray(&view.value)
    }
    fn CreateUint8Array(&self, bytes: &[u8]) -> Result<Value, Value> {
        let result = self.0.runtime.borrow_mut().CreateTypedArray("Uint8Array", bytes);
        self.Result(result)
    }
}

fn location(v: javascript::javascript_runtime::JavaScriptSourceLocation) -> ScriptSourceLocation {
    ScriptSourceLocation {
        url: v.source_name,
        line: v.line as u32,
        column: v.column as u32,
    }
}

struct SerializedValue(javascript::SerializedScriptValue);
impl navigation_history::SerializedScriptValue for SerializedValue {
    fn StorageBytes(&self) -> std::sync::Arc<[u8]> {
        self.0.StorageBytes()
    }
}

enum Action {
    Reaction(Rc<dyn PromiseReaction>),
    Microtask(Rc<dyn NativeMicrotask>),
}

/// A Promise reaction or microtask run in the Window's ScriptState.
struct ScriptCallback<S> {
    owner: Weak<S>,
    action: Action,
    captures: Vec<HostValue>,
}
impl<S: InvocationStore> JavaScriptNativeFunction for ScriptCallback<S> {
    fn CapturedValues(&self) -> Vec<HostValue> {
        self.captures.clone()
    }
    fn Call(&self, runtime: &mut dyn JavaScriptHostRuntime, _: &HostValue, args: &[HostValue]) -> HostResult {
        let Some(owner) = self.owner.upgrade().filter(|o| !o.IsContextDestroyed()) else {
            return HostResult::default();
        };
        let i = ScriptStateInvocation::new(&*owner, runtime, None);
        match &self.action {
            Action::Reaction(reaction) => {
                reaction.React(&i, i.0.Value(args.first().cloned().unwrap_or_default()))
            }
            Action::Microtask(task) => task.Run(&i),
        }
        HostResult::default()
    }
}

impl<S: InvocationStore> ScopedEventListenerInvoker for ScriptStateInvocation<'_, '_, S> {
    fn ScriptInvocation(&self) -> Option<&dyn ScriptInvocation> {
        Some(self)
    }
    fn Invoke(&self, listener: &EventListenerRef, context: Option<&dyn ExecutionContext>, event: &EventRef) {
        let owner = self.0.owner;
        let state = owner.EventContext();
        let selected = Listener::From(listener.as_ref());
        // JSBasedEventListener::Invoke (js_based_event_listener.cc) enters
        // the listener's own ScriptState, whichever frame's dispatch reached
        // it (an iframe's events run from the root EventHandler's turn).
        // A Window listener (target 0) belongs to the Window that
        // registered it and runs with that Window's current Document
        // store (ClearForReuse keeps the Window); never the invoking
        // Window's, which would run a child Window's listener in the
        // parent's realm. A listener registered in the invoking realm keeps
        // the invoking Window's current Document store.
        let foreign_realm = selected
            .context
            .as_ref()
            .is_some_and(|context| context.Identity() != self.WorldIdentity());
        let binding = if selected.target == 0 && foreign_realm {
            selected
                .Bindings::<S>()
                .and_then(|registering| {
                    let current = registering.EventContext().current_document.borrow().upgrade();
                    current.or(Some(registering))
                })
                .or_else(|| state.current_document.borrow().upgrade())
        } else if selected.target == 0 {
            state.current_document.borrow().upgrade()
        } else {
            selected.Bindings::<S>()
        };
        if let Some(binding) = binding.filter(|binding| !std::ptr::eq(binding.as_ref(), owner)) {
            // The listener keeps its source Window's native owner. Borrow the
            // same current invoker's host runtime while selecting that owner's
            // original realm and namespace; never borrow ScriptEngine again.
            let Some(realm) = binding.EventContext().realm.borrow().Upgrade() else {
                return;
            };
            let namespace = binding.Namespace();
            let mut runtime = self.0.runtime.borrow_mut();
            if let Err(error) = runtime.WithRealm(&realm, &mut |runtime| {
                let _namespace = namespace
                    .as_ref()
                    .map(|namespace| runtime.EnterHostObjectNamespace(namespace));
                let invocation = ScriptStateInvocation::new(&*binding, runtime, None);
                invocation.Invoke(listener, context, event);
            }) {
                let exception = runtime.NewError(error.kind, &error.message);
                runtime.ReportException(&exception);
            }
            return;
        }
        if let Some(native) = event.ClassOwner::<NavigateEventOwner>() {
            let existing = owner.WrapperId(native.ScriptIdentity());
            let id = state.events.borrow_mut().BindNative(
                event,
                Listener::From(listener.as_ref()).target,
                || existing.unwrap_or_else(|| owner.Allocate()),
            );
            owner.StoreAt(id, native.clone());
            owner.Trace(native);
        }
        if let Some(typed) = event.Typed::<interaction::navigation::NavigationCurrentEntryChangeEvent>() {
            let from = typed.borrow().from.clone();
            let id = state.events.borrow_mut().BindNative(event, Listener::From(listener.as_ref()).target, || owner.Allocate());
            let from = from.map(|from| {
                let id = owner.EnsureObject(from.clone());
                owner.Trace(from);
                id
            });
            owner.Publish(vec![C::Reference { owner: id, slot: 0, target: from }]);
        }
        if let Some(error) = event.Typed::<interaction::events::ErrorEvent>() {
            let existing = owner.WrapperId(error.ScriptIdentity());
            let id = state.events.borrow_mut().BindNative(
                event,
                Listener::From(listener.as_ref()).target,
                || existing.unwrap_or_else(|| owner.Allocate()),
            );
            owner.StoreAt(id, error.clone());
            owner.Trace(error);
        }
        self.0.Invoke(listener, context, event);
    }
}
