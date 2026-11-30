//! The Window's script invocation for the Navigation API (Blink
//! ScriptState over the executing VM) and the facade's Navigation entry
//! points. The Navigation / History Web IDL projection lives in the fetch
//! area (`webapi_fetch::navigation`); algorithms and retained event state
//! stay in interaction.
use super::*;
use interaction::default::core::navigation_api::{
    navigate_event::NavigateEventOwner, navigation_api::NavigationApi,
};
use interaction::dispatch::bindings::script_invocation::{
    NativeMicrotask, PromiseReaction, ScriptExceptionMessage, ScriptInvocation, ScriptPromise,
    ScriptPromiseCapability, ScriptSourceLocation,
};
use javascript::javascript_runtime::JavaScriptNativeFunction;

pub(super) struct NavigationInvocation<'a, 'runtime>(pub(super) AbortInvocation<'a, 'runtime>);
impl NavigationInvocation<'_, '_> {
    fn Result(&self, result: HostResult) -> Result<Value, Value> {
        if let Some(thrown) = result.thrown {
            return Err(value(thrown));
        }
        if let Some(error) = result.exception {
            return Err(value(
                self.0
                    .runtime
                    .borrow_mut()
                    .NewError(error.kind, &error.message),
            ));
        }
        Ok(value(result.value))
    }
    fn Function(
        &self,
        callback: Rc<dyn JavaScriptNativeFunction>,
    ) -> Result<JavaScriptFunction, Value> {
        let result = self.0.runtime.borrow_mut().CreateNativeFunction(callback);
        let function = self.Result(result)?;
        match host(&function) {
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
            .map(|owner| host(&self.NativeObjectValue(owner)))
            .collect();
        self.Function(Rc::new(NavigationCallback {
            owner: self.0.owner.self_.clone(),
            action,
            captures,
        }))
    }
    fn SerializationError(&self, error: javascript::JavaScriptSerializationError) -> Value {
        match error {
            javascript::JavaScriptSerializationError::Exception { value: thrown, .. } => {
                value(thrown)
            }
            javascript::JavaScriptSerializationError::DataCloneError(message) => {
                self.DOMException("DataCloneError", &message)
            }
        }
    }
}
impl ScriptInvocation for NavigationInvocation<'_, '_> {
    fn ExceptionMessage(&self, v: &Value) -> ScriptExceptionMessage {
        let message = self.0.runtime.borrow_mut().ExceptionMessage(&host(v));
        ScriptExceptionMessage {
            message: message.message,
            location: message.location.map(location),
        }
    }
    fn TaskAttributionTracker(
        &self,
    ) -> Option<Rc<foundation::task_attribution::TaskAttributionTracker>> {
        Some(self.0.runtime.borrow().TaskAttributionTracker())
    }
    fn IsInContext(&self) -> bool {
        self.0.runtime.borrow().IsInContext()
    }
    fn EventListenerInvoker(&self) -> &dyn ScopedEventListenerInvoker {
        self
    }
    fn ContextIsValid(&self) -> bool {
        !self.0.owner.destroyed.get() && self.0.runtime.borrow().CallbackContext().ContextIsValid()
    }
    fn WorldIdentity(&self) -> u64 {
        self.0.runtime.borrow().CallbackContext().Identity()
    }
    fn WorldId(&self) -> i32 {
        self.0.runtime.borrow().CallbackContext().WorldId()
    }
    fn CaptureStackSourceLocation(&self) -> Option<ScriptSourceLocation> {
        self.0
            .runtime
            .borrow()
            .CaptureSourceLocation(0)
            .map(location)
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
        value(HostValue::default())
    }
    fn Null(&self) -> Value {
        value(HostValue::Null(JavaScriptNull))
    }
    fn IsUndefined(&self, v: &Value) -> bool {
        self.0.runtime.borrow_mut().IsUndefined(&host(v))
    }
    fn IsNull(&self, v: &Value) -> bool {
        self.0.runtime.borrow_mut().IsNull(&host(v))
    }
    fn IsCallable(&self, v: &Value) -> bool {
        self.0.runtime.borrow_mut().IsCallable(&host(v))
    }
    fn IsObject(&self, v: &Value) -> bool {
        self.0.runtime.borrow_mut().IsObject(&host(v))
    }
    fn String(&self, v: &[u16]) -> Value {
        value(HostValue::String16(v.into()))
    }
    fn ToString(&self, v: &Value) -> Result<Vec<u16>, Value> {
        let result = self.0.runtime.borrow_mut().ToString(&host(v));
        let result = self.Result(result)?;
        Ok(self
            .PrimitiveString(&result)
            .expect("ToString returns string"))
    }
    fn ToInt32(&self, v: &Value) -> Result<i32, Value> {
        let result = self.0.runtime.borrow_mut().ToInt32(&host(v));
        match host(&self.Result(result)?) {
            HostValue::Number(v) => Ok(v as i32),
            _ => unreachable!(),
        }
    }
    fn Get(&self, v: &Value, property: &str) -> Result<Value, Value> {
        let result = self.0.runtime.borrow_mut().GetProperty(&host(v), property);
        self.Result(result)
    }
    fn TypeError(&self, message: &[u16]) -> Value {
        let result = self.0.runtime.borrow_mut().NewTypeError(message);
        value(result.thrown.unwrap_or(result.value))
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
        self.0
            .runtime
            .borrow_mut()
            .PrimitiveString(&host(v))
            .map(|s| s.to_vec())
    }
    fn DOMException(&self, name: &'static str, message: &str) -> Value {
        AbortSignalInvocation::DOMException(&self.0, name, message)
    }
    fn Call(&self, function: &Value, receiver: &Value, args: &[Value]) -> Result<Value, Value> {
        let args = args.iter().map(host).collect::<Vec<_>>();
        let result = self
            .0
            .runtime
            .borrow_mut()
            .CallValue(&host(function), &host(receiver), &args);
        self.Result(result)
    }
    fn ReportException(&self, v: &Value) {
        self.0.runtime.borrow_mut().ReportException(&host(v));
    }
    fn NewPromiseCapability(&self) -> Result<ScriptPromiseCapability, Value> {
        let result = self.0.runtime.borrow_mut().NewPromiseCapability();
        let capability = result.map_err(|error| {
            value(
                self.0
                    .runtime
                    .borrow_mut()
                    .NewError(error.kind, &error.message),
            )
        })?;
        Ok(ScriptPromiseCapability {
            promise: ScriptPromise(value(capability.promise)),
            resolve: value(HostValue::JavaScriptFunction(capability.resolve)),
            reject: value(HostValue::JavaScriptFunction(capability.reject)),
        })
    }
    fn PromiseResolve(&self, v: Value) -> Result<ScriptPromise, Value> {
        let result = self.0.runtime.borrow_mut().PromiseResolve(&host(&v));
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
        let result = self.0.runtime.borrow_mut().PerformPromiseThen(
            &host(&promise.0),
            &fulfilled,
            &rejected,
        );
        self.Result(result).map(|_| ())
    }
    fn MarkPromiseHandled(&self, promise: &ScriptPromise) {
        let result = self
            .0
            .runtime
            .borrow_mut()
            .MarkPromiseHandled(&host(&promise.0));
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
        value(self.0.owner.NativeValue(id))
    }
    fn TraceNativeObject(&self, object: Rc<dyn ScriptNativeObject>) {
        self.0.owner.Trace(object);
    }
    fn KeepAlive(&self, values: &[Value]) -> Box<dyn Any> {
        Box::new(values.iter().map(host).collect::<Vec<_>>())
    }
    fn SerializeForStorage(
        &self,
        v: &Value,
    ) -> Result<Rc<dyn navigation_history::SerializedScriptValue>, Value> {
        let result = self.0.runtime.borrow_mut().SerializeForStorage(&host(v));
        result
            .map(|v| {
                Rc::new(NavigationSerializedValue(v))
                    as Rc<dyn navigation_history::SerializedScriptValue>
            })
            .map_err(|e| self.SerializationError(e))
    }
    fn Deserialize(
        &self,
        v: &Rc<dyn navigation_history::SerializedScriptValue>,
    ) -> Result<Value, Value> {
        let storage = javascript::SerializedScriptValue::FromStorageBytes(v.StorageBytes());
        let result = self.0.runtime.borrow_mut().Deserialize(&storage);
        result.map(value).map_err(|e| self.SerializationError(e))
    }
}
fn location(v: javascript::javascript_runtime::JavaScriptSourceLocation) -> ScriptSourceLocation {
    ScriptSourceLocation {
        url: v.source_name,
        line: v.line as u32,
        column: v.column as u32,
    }
}
struct NavigationSerializedValue(javascript::SerializedScriptValue);
impl navigation_history::SerializedScriptValue for NavigationSerializedValue {
    fn StorageBytes(&self) -> std::sync::Arc<[u8]> {
        self.0.StorageBytes()
    }
}
enum Action {
    Reaction(Rc<dyn PromiseReaction>),
    Microtask(Rc<dyn NativeMicrotask>),
}
struct NavigationCallback {
    owner: Weak<AbortBindings>,
    action: Action,
    captures: Vec<HostValue>,
}
impl JavaScriptNativeFunction for NavigationCallback {
    fn CapturedValues(&self) -> Vec<HostValue> {
        self.captures.clone()
    }
    fn Call(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        _: &HostValue,
        args: &[HostValue],
    ) -> HostResult {
        let Some(owner) = self.owner.upgrade().filter(|o| !o.destroyed.get()) else {
            return HostResult::default();
        };
        let i = owner.NavigationInvocation(runtime);
        match &self.action {
            Action::Reaction(reaction) => {
                reaction.React(&i, value(args.first().cloned().unwrap_or_default()))
            }
            Action::Microtask(task) => task.Run(&i),
        }
        HostResult::default()
    }
}
impl ScopedEventListenerInvoker for NavigationInvocation<'_, '_> {
    fn ScriptInvocation(&self) -> Option<&dyn ScriptInvocation> {
        Some(self)
    }
    fn Invoke(
        &self,
        listener: &EventListenerRef,
        context: Option<
            &dyn interaction::dispatch::core::dom::events::event_listener::ExecutionContext,
        >,
        event: &EventRef,
    ) {
        let selected = Listener::From(listener.as_ref());
        let binding = if selected.target == 0 {
            self.0.owner.current_document_bindings.borrow().upgrade()
        } else {
            selected.Bindings::<AbortBindings>()
        };
        if let Some(binding) =
            binding.filter(|binding| !std::ptr::eq(binding.as_ref(), self.0.owner))
        {
            // The listener keeps its source Window's native owner. Borrow the
            // same current invoker's host runtime while selecting that owner's
            // original realm and namespace; never borrow ScriptEngine again.
            let Some(realm) = binding.realm.borrow().Upgrade() else {
                return;
            };
            let namespace = binding.namespace.borrow().Upgrade();
            let mut runtime = self.0.runtime.borrow_mut();
            if let Err(error) = runtime.WithRealm(&realm, &mut |runtime| {
                let _namespace = namespace
                    .as_ref()
                    .map(|namespace| runtime.EnterHostObjectNamespace(namespace));
                let invocation = binding.NavigationInvocation(runtime);
                invocation.Invoke(listener, context, event);
            }) {
                let exception = runtime.NewError(error.kind, &error.message);
                runtime.ReportException(&exception);
            }
            return;
        }
        if let Some(native) = event.ClassOwner::<NavigateEventOwner>() {
            let existing = self
                .0
                .owner
                .identities
                .borrow()
                .get(&native.ScriptIdentity())
                .copied();
            let id = self.0.owner.events.borrow_mut().BindNative(
                event,
                Listener::From(listener.as_ref()).target,
                || existing.unwrap_or_else(|| self.0.owner.Allocate()),
            );
            self.0.owner.StoreAt(id, native.clone());
            self.0.owner.Trace(native);
        }
        if let Some(typed) = event.Typed::<interaction::default::core::navigation_api::navigation_current_entry_change_event::NavigationCurrentEntryChangeEvent>() {
            let from = typed.borrow().from.clone();
            let id = self.0.owner.events.borrow_mut().BindNative(event, Listener::From(listener.as_ref()).target, || self.0.owner.Allocate());
            let from = from.map(|from| { let id = self.0.owner.EnsureObject(from.clone()); self.0.owner.Trace(from); id });
            self.0.owner.Publish([C::Reference { owner: id, slot: 0, target: from }]);
        }
        if let Some(error) =
            event.Typed::<interaction::dispatch::core::events::error_event::ErrorEvent>()
        {
            let existing = self
                .0
                .owner
                .identities
                .borrow()
                .get(&error.ScriptIdentity())
                .copied();
            let id = self.0.owner.events.borrow_mut().BindNative(
                event,
                Listener::From(listener.as_ref()).target,
                || existing.unwrap_or_else(|| self.0.owner.Allocate()),
            );
            self.0.owner.StoreAt(id, error.clone());
            self.0.owner.Trace(error);
        }
        self.0.Invoke(listener, context, event);
    }
}
impl AbortBindings {
    pub(super) fn NavigationInvocation<'a, 'r>(
        &'a self,
        runtime: &'r mut dyn JavaScriptHostRuntime,
    ) -> NavigationInvocation<'a, 'r> {
        self.NavigationInvocationWithSynthetic(runtime, None)
    }
    pub(super) fn NavigationInvocationWithSynthetic<'a, 'r>(
        &'a self,
        runtime: &'r mut dyn JavaScriptHostRuntime,
        synthetic: Option<(HostValue, HostObjectId)>,
    ) -> NavigationInvocation<'a, 'r> {
        NavigationInvocation(AbortInvocation {
            owner: self,
            runtime: RefCell::new(runtime),
            native_events: RefCell::new(Vec::new()),
            synthetic,
        })
    }
    /// The `__navigation*` entry point: the Navigation API and History
    /// bindings live in the fetch area (`webapi_fetch::navigation`) and run
    /// in this Window's current script invocation.
    pub(super) fn InvokeNavigation(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let i = self.NavigationInvocation(runtime);
        let history = self.history.Current();
        if member == "__navigationHistoryWindow" && receiver == 0 {
            // LocalDOMWindow::history().
            return HostResult {
                value: history
                    .map(|history| host(&i.NativeObjectValue(history)))
                    .unwrap_or_default(),
                ..Default::default()
            };
        }
        self.navigation
            .Invoke(self, &i, receiver, member, args, history.as_ref())
    }
    /// The History bound to wrapper `receiver` of this Window's store.
    pub(in crate::dom_bindings) fn HistoryOf(
        &self,
        receiver: u64,
    ) -> Option<Rc<interaction::default::core::frame::history::History>> {
        self.NativeObject(receiver)?.downcast().ok()
    }
    /// One generated History member (`webapi_window::bindings::
    /// DispatchHistory`, history.idl) on wrapper `receiver`, in this
    /// Window's current script invocation ([CallWith=ScriptState]). The
    /// History is traced after the call (its per-world state cache).
    pub(in crate::dom_bindings) fn DispatchHistoryGenerated(
        &self,
        receiver: u64,
        operation: webapi_bindings::idl::IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        struct Values;
        impl webapi_window::history::HistoryScriptValues for Values {
            fn Value(&self, argument: HostValue) -> Value {
                value(argument)
            }
            fn Host(&self, script: &Value) -> HostValue {
                host(script)
            }
        }
        let Some(history) = self.HistoryOf(receiver) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        let i = self.NavigationInvocation(runtime);
        let result = webapi_window::bindings::DispatchHistory(
            &history, &i, &Values, operation, member, args,
        );
        self.Trace(history);
        result.filter(|result| result.handled).unwrap_or_else(|| {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
        })
    }
}

impl DOMJavaScriptBindings {
    /// ClearForReuse changes only this Window's current Document. Its native
    /// namespace, tracing graph, object IDs and EventTarget owners stay live.
    pub fn RebindForWindowReuse(&self) {
        self.window_native_bindings
            .RebindForWindowReuse(&self.document, &self.native_abort);
    }
    pub fn NavigationWindowEventTarget(&self) -> Rc<EventTarget> {
        self.ListenerTarget(0)
    }
    /// The Window's Event::timeStamp context bound by the Page.
    pub(in crate::dom_bindings) fn EventTimeStampContext(
        &self,
    ) -> Option<Rc<dyn interaction::dispatch::core::dom::events::event::EventTimeStampContext>>
    {
        self.window_native_bindings.navigation.TimeStampContext()
    }
    pub fn BindNavigationTimeStampContext(
        &self,
        context: Rc<dyn interaction::dispatch::core::dom::events::event::EventTimeStampContext>,
    ) {
        self.window_native_bindings
            .navigation
            .BindTimeStampContext(context);
    }
    /// Assemble the native Window owner before exposing its Web IDL getter.
    pub fn InstallNavigationApi(&mut self, api: Rc<NavigationApi>) {
        let owner = &*self.window_native_bindings;
        owner.navigation.InstallNavigationApi(owner, api);
    }
    pub fn InstallHistory(
        &mut self,
        history: Rc<interaction::default::core::frame::history::History>,
    ) {
        // The Window's History wrapper is rooted for the context's lifetime.
        let owner = &*self.window_native_bindings;
        let id = owner.EnsureObject(history.clone());
        owner.history.Install(history.clone());
        owner.Publish([C::Root {
            id,
            reason: 9,
            rooted: true,
        }]);
        owner.Trace(history);
    }
    pub fn RunNavigationInvocation(
        bindings: &Rc<RefCell<Self>>,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScriptInvocation),
    ) {
        let (owner, synthetic) = {
            let bindings = bindings.borrow();
            (
                bindings.window_native_bindings.clone(),
                bindings.services.ActiveSyntheticDispatch(),
            )
        };
        let invocation = owner.NavigationInvocationWithSynthetic(runtime, synthetic);
        callback(&invocation);
    }
    pub fn WithNavigationInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScriptInvocation),
    ) {
        let invocation = self.window_native_bindings.NavigationInvocation(runtime);
        callback(&invocation);
    }
    pub fn CreateNavigationEventTarget(&self) -> Rc<EventTarget> {
        let id = self.window_native_bindings.Allocate();
        let target = event_listeners::CreateGenericTarget(
            self.window_native_bindings.document.clone(),
            self.window_native_bindings.graph.clone(),
            id,
        )
        .EventTarget()
        .expect("native EventTarget base");
        self.window_native_bindings
            .listeners
            .borrow_mut()
            .insert(id, target.clone());
        target
    }
    pub fn NavigationAbortContext(&self) -> Rc<dyn AbortSignalContext> {
        self.window_native_bindings
            .Context(self.window_native_bindings.Allocate())
    }
}

impl DOMJavaScriptBindings {
    /// Lend Navigation's native listener invoker to the existing synchronous
    /// Interaction focus transaction. No runtime or DOM borrow crosses a call.
    pub fn DispatchNavigationDOMListeners(
        bindings: &Rc<RefCell<Self>>,
        invocation: &interaction::event::EventListenerInvocation<'_>,
        script: &dyn ScriptInvocation,
    ) -> interaction::event::EventListenerResult {
        let target = {
            let this = bindings.borrow();
            let target = this
                .listeners
                .borrow()
                .get(&invocation.current_target_node_id)
                .cloned();
            target
        };
        let (Some(target), event) = (target, invocation.event) else {
            return Default::default();
        };
        target.FireEventListenersWithInvoker(event, Some(script.EventListenerInvoker()));
        let event = event.borrow();
        let event = event.BaseEvent();
        interaction::event::EventListenerResult {
            prevent_default: event.defaultPrevented(),
            stop_propagation: event.PropagationStopped(),
            stop_immediate_propagation: event.ImmediatePropagationStopped(),
        }
    }
}
