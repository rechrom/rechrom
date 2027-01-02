//! Pure Rust QuickJS backend for the engine-neutral browser host boundary.
#![allow(non_snake_case)]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use memory_allocator::MemoryAllocator;
use std::rc::Rc;
use std::sync::Arc;

use crate::javascript_runtime::*;
use crate::serialized_script_value::script_value_serializer::{
    ExtractTransferableResult, ScriptValueReader, ScriptValueSerializerDelegate,
    ScriptValueWriter, WriteDOMObjectResult,
};
mod adapter;
mod module_worker;
mod native_microtasks;
pub use adapter::Value as JsValue;
use adapter::*;

mod array_from_async;
mod console;
mod intl;
mod regexp;
mod wasm;
pub use wasm::Wasm;
pub use crate::javascript_runtime::HostTimeZone;
pub use crate::script_regexp;

mod bridge_profile;
mod host_graph;
mod native_properties;
mod host_namespaces;
use host_graph::{HostGraph, SynchronizeHostGraph};
enum WrapperSlot {
    Strong(JsObject),
    Weak(WeakObject),
}

#[cfg(test)]
mod array_buffer_host_bridge_tests {
    use super::*;

    struct Host(Rc<RefCell<Vec<u8>>>);
    impl JavaScriptHostBindings for Host {
        fn GlobalNames(&self) -> Vec<String> {
            vec!["acceptBytes".into()]
        }
        fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
            match (call.receiver, call.operation, call.member) {
                (0, HostOperation::kGet, "acceptBytes") => HostResult {
                    value: HostValue::Method(HostMethodRef {
                        receiver: 0,
                        name: "acceptBytes".into(),
                    }),
                    ..Default::default()
                },
                (0, HostOperation::kCall, "acceptBytes") => {
                    if let [HostValue::Bytes(bytes)] = call.arguments {
                        *self.0.borrow_mut() = bytes.to_vec();
                        HostResult::default()
                    } else {
                        HostResult::Failure(
                            JavaScriptExceptionKind::kTypeError,
                            "expected ArrayBuffer bytes",
                        )
                    }
                }
                _ => HostResult {
                    handled: false,
                    ..Default::default()
                },
            }
        }
    }

    #[test]
    fn array_buffer_crosses_host_boundary_as_exact_bytes() {
        let bytes = Rc::new(RefCell::new(Vec::new()));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(Host(bytes.clone()))));
        let result = runtime.Evaluate(
            &realm,
            "acceptBytes(new Uint8Array([0,1,127,128,255]).buffer)",
            "array-buffer-host-bridge.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(&*bytes.borrow(), &[0, 1, 127, 128, 255]);
    }
}
impl WrapperSlot {
    fn get(&self) -> Option<JsObject> {
        match self {
            Self::Strong(object) => Some(object.clone()),
            Self::Weak(object) => object.upgrade(),
        }
    }
    fn identity(&self) -> (usize, usize) {
        match self {
            Self::Strong(object) => object.identity(),
            Self::Weak(object) => object.identity(),
        }
    }
}
struct Wrapper {
    target: WrapperSlot,
    object: WrapperSlot,
    prototype_installed: bool,
}

struct State {
    host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    realms: std::rc::Weak<RefCell<Vec<JavaScriptRealm>>>,
    agent_identity: usize,
    native_properties: Option<native_properties::NativeProperties>,
    document_object: Option<HostObjectId>,
    /// The object host's native Document owner
    /// (`JavaScriptHostBindings::NativeDocumentOwner`), recorded when the
    /// namespace's object host is bound: a wrapper of this namespace names
    /// a node of it.
    document_owner: Option<std::rc::Weak<dyn std::any::Any>>,
    object_host: Option<Rc<RefCell<dyn JavaScriptHostBindings>>>,
    global_host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    /// The WriteDOMObject / ReadDOMObject delegate of this namespace's
    /// object host (`object_host`, else `host`) and of the global host,
    /// asked once when each host is bound (`ScriptValueSerializerDelegate`).
    serializer: Option<Rc<dyn ScriptValueSerializerDelegate>>,
    global_serializer: Option<Rc<dyn ScriptValueSerializerDelegate>>,
    /// The realm's bootstrap-implemented platform objects' serialization
    /// hooks (`__structuredCloneHooks`, `ScriptCloneHook`), shared by its
    /// namespaces.
    clone_hooks: Rc<RefCell<Vec<ScriptCloneHook>>>,
    namespaces: Rc<host_namespaces::NamespaceRegistry>,
    global: Value,
    wrappers: host_graph::GraphMap<HostObjectId, Wrapper>,
    host_graph: HostGraph,
    // Realm-local identity. Weak slots retain tombstones until removal, so
    // a collected wrapper's address cannot alias a new object in this index.
    wrapper_ids: host_graph::GraphMap<(usize, usize), HostObjectId>,
    fallbacks: host_graph::GraphMap<String, Value>,
    // V8PerContextData's per-context function cache for operations of the
    // Window and its realm-lifetime singletons (receiver 0 and global host
    // objects): one function per (receiver, operation) in this context.
    methods: host_graph::GraphMap<HostObjectId, host_graph::GraphMap<String, Value>>,
    // The one wrapper returned by each IsGlobalSameObjectAttribute getter
    // (the DOMDataStore entry of the LocalDOMWindow member it reads).
    same_object_attributes: host_graph::GraphMap<String, Value>,
    reflect_get: Value,
    reflect_set: Value,
    hooks: Rc<Hooks>,
    /// The Context of this namespace's realm: a wrapper of the namespace is
    /// created there whichever realm asks for it (V8 creates a wrapper in
    /// its creation context, DOMDataStore per world and context).
    realm: WeakContext,
}

struct Hooks {
    wrappers: Rc<RefCell<host_namespaces::WrapperOrigins>>,
    task_tracker: Option<Rc<dom_values::task_attribution::TaskAttributionTracker>>,
    script_tool_invocation: Cell<Option<[u64; 2]>>,
    checkpoint_running: Cell<bool>,
    checkpoint_suppression: Cell<usize>,
    rejections: RefCell<Vec<(JsObject, Value)>>,
    exceptions: RefCell<Vec<JavaScriptException>>,
    // Host calls in progress on this Agent (a host call can run script that
    // calls the host again).
    host_call_depth: Cell<usize>,
    // Child realms inherit the agent's services and installers, never its JS objects.
    environment: Rc<QuickJsEnvironment>,
}

/// One bootstrap's WriteDOMObject / ReadDOMObject for the interfaces it
/// implements in script (CryptoKey, a dedicated worker's Blob, File and
/// DOMException): `write(object)` returns the payload (an ArrayBuffer or
/// Uint8Array, SerializationTag first) or undefined for an object it does
/// not own, `read(tag, bytes)` the new object. `write` runs only for an
/// object whose prototype chain holds one of `prototypes`.
struct ScriptCloneHook {
    prototypes: Vec<Value>,
    tags: Vec<u8>,
    write: Value,
    read: Value,
}

/// Default VM for the standard browser embedding. The provider itself
/// has no realm state and can be shared across document and worker threads.
#[derive(Default)]
pub struct QuickJsProvider;

impl ScriptRuntimeProvider for QuickJsProvider {
    fn initialize_thread(&self, owner: &memory_allocator::MemoryAllocator) {
        if owner.is_enabled() {
            crate::InitializeQuickJsCallFrames(owner.child("QuickJSCallFrames"));
        }
    }

    fn create_runtime(&self, options: RuntimeOptions) -> Box<dyn JavaScriptRuntime> {
        let mut runtime = QuickJsJavaScriptRuntime::with_environment(
            options.max_stack_size.map(std::num::NonZeroUsize::get),
            QuickJsEnvironment {
                intl: IntlEnvironment {
                    provider: options.intl,
                    default_time_zone: options.default_time_zone,
                },
                wasm: options.wasm,
                console: options.console,
            },
        );
        runtime.memory_allocator = options.memory_allocator;
        Box::new(runtime)
    }
}

/// Shared configuration for document and worker agents. Only definitions
/// cross threads. Each new context installs its own built-ins.
#[derive(Clone)]
pub struct QuickJsEnvironment {
    pub console: Option<ConsoleSink>,
    pub intl: IntlEnvironment,
    pub wasm: Option<Wasm>,
}

impl From<IntlEnvironment> for QuickJsEnvironment {
    /// Preserve the standalone runtime's standard built-ins. Browser
    /// assembly passes its selected providers directly.
    fn from(intl: IntlEnvironment) -> Self {
        Self { intl, wasm: Some(Wasm::default()), console: None }
    }
}

/// Platform facts the ECMA-402 implementation needs from the embedding.
#[derive(Clone)]
pub struct IntlEnvironment {
    pub provider: Option<std::sync::Arc<icu::intl::IntlProvider>>,
    /// None means UTC, as ICU falls back when detection fails.
    pub default_time_zone: Option<HostTimeZone>,
}

impl Default for IntlEnvironment {
    fn default() -> Self {
        Self {
            provider: Some(Default::default()),
            default_time_zone: None,
        }
    }
}
/// One host call in progress (`Hooks::host_call_depth`).
struct HostCallScope(Rc<Hooks>);
impl HostCallScope {
    fn Enter(hooks: Rc<Hooks>) -> (Self, bool) {
        let depth = hooks.host_call_depth.get();
        hooks.host_call_depth.set(depth + 1);
        (Self(hooks), depth == 0)
    }
}
impl Drop for HostCallScope {
    fn drop(&mut self) {
        self.0.host_call_depth.set(self.0.host_call_depth.get() - 1);
    }
}
struct ScriptToolScope {
    hooks: Rc<Hooks>,
    previous: Option<[u64; 2]>,
}
impl JavaScriptScriptToolInvocationScope for ScriptToolScope {}
impl Drop for ScriptToolScope {
    fn drop(&mut self) {
        self.hooks.script_tool_invocation.set(self.previous);
    }
}

struct Tracker(Rc<Hooks>);
impl RejectionTracker for Tracker {
    fn on_rejection(&mut self, _: &mut Context, promise: &JsObject, reason: &Value, handled: bool) {
        let mut pending = self.0.rejections.borrow_mut();
        pending.retain(|(p, _)| p != promise);
        if !handled {
            pending.push((promise.clone(), reason.clone()));
        }
    }
}

struct RealmRuntimeData {
    context: WeakContext,
    state: std::rc::Weak<RefCell<State>>,
}
pub struct QuickJsRealm {
    pub context: Context,
    state: Rc<RefCell<State>>,
}

impl Drop for QuickJsRealm {
    fn drop(&mut self) {
        // Host callables retain their state; release cached JS handles before
        // the context's heap is destroyed so that this does not form a cycle.
        for namespace in host_namespaces::States(&self.state) {
            let mut namespace = namespace.borrow_mut();
            namespace.wrapper_ids.clear();
            namespace.wrappers.clear();
            namespace.host_graph.Clear();
            namespace.fallbacks.clear();
            namespace.methods.clear();
            namespace.same_object_attributes.clear();
            namespace.global = Value::Undefined;
            namespace.reflect_get = Value::Undefined;
            namespace.reflect_set = Value::Undefined;
        }
        host_namespaces::Clear(&self.state);
        let mut state = self.state.borrow_mut();
        state.wrapper_ids.clear();
        state.wrappers.clear();
        state.host_graph.Clear();
        state.fallbacks.clear();
        state.methods.clear();
        state.same_object_attributes.clear();
        state.global = Value::Undefined;
        state.reflect_get = Value::Undefined;
        state.reflect_set = Value::Undefined;
        state.clone_hooks.borrow_mut().clear();
        state.hooks.rejections.borrow_mut().clear();
    }
}

struct PreparedClassicScript {
    preload_only: bool,
    realm: JavaScriptRealm,
    worker: module_worker::Job,
    outcome: Option<module_worker::Outcome>,
}
impl PreparedClassicScript {
    fn matches(&self, realm: &JavaScriptRealm, source: &str, name: &str) -> bool {
        // A readiness poll normally borrows the worker's own immutable text.
        // Keep value equality for callers supplying a separate allocation.
        let text = self.worker.source.as_str();
        &self.realm == realm && self.worker.name == name
            && (std::ptr::eq(text, source) || text == source)
    }
}
pub struct QuickJsJavaScriptRuntime {
    memory_allocator: memory_allocator::MemoryAllocator,
    realms: Rc<RefCell<Vec<JavaScriptRealm>>>,
    stack_budget: usize,
    termination: Option<Arc<std::sync::atomic::AtomicBool>>,
    compilation_executor: Option<std::sync::Arc<dyn executor::Executor>>,
    module_worker: Option<module_worker::Worker>,
    module_worker_unavailable: bool,
    prepared_classic_scripts: Vec<PreparedClassicScript>,
    module_compilation_wake: Option<JavaScriptModuleCompilationWake>,
    /// The Page's code cache (SetCodeCacheHost); None compiles every time.
    code_cache: Option<std::sync::Arc<dyn crate::code_cache::CodeCacheHost>>,
    environment: Rc<QuickJsEnvironment>,
}

struct QuickJsModuleCompilationJob {
    realm: JavaScriptRealm,
    worker: module_worker::Job,
    completed: bool,
}
impl Default for QuickJsJavaScriptRuntime {
    fn default() -> Self {
        Self::with_environment(None, IntlEnvironment::default())
    }
}
impl QuickJsJavaScriptRuntime {
    // LocalWindowProxy::CreateContext (local_window_proxy.cc:320-336)
    // creates contexts within the existing isolate. ThreadState registers
    // GC callbacks once per isolate (thread_state.cc:139-153). JS_RunGC
    // similarly traces every context of the runtime, including child frames.
    fn for_each_agent_heap(&self, mut visit: impl FnMut(&Context)) {
        let mut visited = std::collections::HashSet::new();
        for realm in self.realms.borrow().iter() {
            realm.WithImplementation::<QuickJsRealm, _>(|realm| {
                if visited.insert(realm.context.AgentIdentity()) {
                    visit(&realm.context);
                }
            });
        }
    }

    fn prepare_classic_script(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        name: &str,
        preload_only: bool,
        share: impl FnOnce() -> Arc<String>,
    ) -> bool {
        if !self.realms.borrow().contains(realm)
            || self.module_worker_unavailable
            || self.compilation_executor.is_none()
        {
            return true;
        }
        if let Some(job) = self
            .prepared_classic_scripts
            .iter_mut()
            .find(|job| job.matches(realm, source, name))
        {
            job.preload_only &= preload_only;
            if job.outcome.is_none() {
                job.outcome = job.worker.poll();
            }
            return job.outcome.is_some();
        }
        if self.module_worker.is_none() {
            let mut worker = module_worker::Worker::with_executor(
                self.compilation_executor.as_ref().unwrap().clone(),
                self.memory_allocator.child("ScriptCompiler"),
            );
            worker.set_wake(self.module_compilation_wake.clone());
            self.module_worker = Some(worker);
        }
        let worker =
            self.module_worker
                .as_ref()
                .unwrap()
                .begin_classic(
                    share(),
                    name,
                    self.stack_budget,
                    // PrepareClassicScript serves external scripts only.
                    module_worker::CodeCacheSource::ForScript(self.code_cache.as_ref(), name),
                );
        self.prepared_classic_scripts.push(PreparedClassicScript {
            preload_only,
            realm: realm.clone(),
            worker,
            outcome: None,
        });
        false
    }
    /// The platform facts ECMA-402 reads (the host default time zone);
    /// realms created afterwards see them.
    pub fn with_intl_environment(mut self, environment: IntlEnvironment) -> Self {
        Rc::make_mut(&mut self.environment).intl = environment;
        self
    }
    pub fn new() -> Self {
        Self::default()
    }
    /// Configure the embedding's maximum stack size through QuickJS's
    /// public API. The caller must leave room for the host's own stack frames
    /// and select a budget below the actual stack available on its thread.
    /// The default remains 1 MiB for threads whose stack size is unknown.
    pub fn with_max_stack_size(bytes: usize) -> Self {
        Self::with_environment(Some(bytes), IntlEnvironment::default())
    }
    /// Construct directly with the context's providers so a hosted embedding
    /// need not link the standalone ICU implementations.
    pub fn with_environment(
        stack_budget: Option<usize>,
        environment: impl Into<QuickJsEnvironment>,
    ) -> Self {
        let bytes = stack_budget.unwrap_or(1024 * 1024);
        assert!(
            bytes > 0,
            "the maximum stack size must retain overflow protection"
        );
        Self {
            realms: Default::default(),
            memory_allocator: Default::default(),
            stack_budget: bytes,
            termination: None,
            compilation_executor: Some(executor::inline()),
            module_worker: None,
            module_worker_unavailable: false,
            prepared_classic_scripts: Vec::new(),
            module_compilation_wake: None,
            code_cache: None,
            environment: Rc::new(environment.into()),
        }
    }
}

impl JavaScriptFunctionStorage for JsObject {
    fn FunctionAllocator(&self) -> memory_allocator::MemoryAllocator {
        self.host_function_allocator()
    }
    fn Downgrade(&self) -> WeakJavaScriptFunction {
        WeakJavaScriptFunction::new(WeakObject::new(self))
    }
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn IsSameFunction(&self, other: &dyn JavaScriptFunctionStorage) -> bool {
        other
            .AsAny()
            .downcast_ref::<Self>()
            .is_some_and(|v| self == v)
    }
}

// Native script fields keep objects weak in Rust; the corresponding host
// graph ValueReference is the sole strong edge into the VM. Primitive values
// cannot close object cycles and retain their immutable VM payload directly.
enum WeakQuickJsValue {
    Object(WeakObject),
    Primitive(Value),
}
impl JavaScriptValueStorage for Value {
    fn Downgrade(&self) -> WeakJavaScriptValue {
        WeakJavaScriptValue::new(match self {
            Value::Object(object) => WeakQuickJsValue::Object(WeakObject::new(object)),
            value => WeakQuickJsValue::Primitive(value.clone()),
        })
    }
}
impl WeakJavaScriptValueStorage for WeakQuickJsValue {
    fn Upgrade(&self) -> Option<JavaScriptValue> {
        let value = match self {
            Self::Object(object) => Value::Object(object.upgrade()?),
            Self::Primitive(value) => value.clone(),
        };
        Some(JavaScriptValue::new_traced(value))
    }
}

impl WeakJavaScriptFunctionStorage for WeakObject {
    fn Upgrade(&self) -> Option<JavaScriptFunction> {
        self.upgrade().map(JavaScriptFunction::new)
    }
}

fn from_js(value: &Value, context: &Context, state: &Rc<RefCell<State>>) -> HostValue {
    if let Some(bytes) = context.array_buffer_copy(value) {
        return HostValue::Bytes(bytes.into());
    }
    from_js_identity(value, context, state)
}
fn native_wrapper_argument(
    origin: Rc<RefCell<State>>,
    id: HostObjectId,
    value: &Value,
) -> HostValue {
    let native = host_namespaces::ObjectHost(&origin, id)
        .borrow()
        .NativeObject(id);
    let namespace = JavaScriptHostObjectNamespace::new(origin);
    let value_ = HostValue::Object(HostObjectRef { id });
    if let Some(native) = native {
        HostValue::Retained(
            Rc::new(JavaScriptNativeObjectReference::new(
                namespace.Downgrade(),
                native,
                JavaScriptValue::new_traced(value.clone()),
            )),
            Box::new(value_),
        )
    } else {
        namespace.Wrap(value_)
    }
}
impl HostNamespace for RefCell<State> {
    fn NativeDocumentOwner(&self) -> Option<Rc<dyn Any>> {
        self.try_borrow().ok()?.document_owner.as_ref()?.upgrade()
    }

    fn MoveWrapper(
        self: Rc<Self>,
        id: HostObjectId,
        destination: &JavaScriptHostObjectNamespace,
        new_id: HostObjectId,
    ) -> bool {
        let Some(to) = destination.ImplementationOwner::<Self>() else {
            return false;
        };
        host_namespaces::MoveWrapper(&self, id, &to, new_id)
    }

    fn IsEntered(&self) -> bool {
        host_namespaces::Entered().is_some_and(|entered| std::ptr::eq(self, entered.as_ref()))
    }
}
fn from_js_argument(
    value: &Value,
    context: &Context,
    state: &Rc<RefCell<State>>,
    identity: bool,
) -> HostValue {
    if let Value::Object(object) = value {
        if let Some((origin, id)) = host_namespaces::WrapperOrigin(state, object) {
            return native_wrapper_argument(origin, id, value);
        }
    }
    if identity {
        from_js_identity(value, context, state)
    } else {
        from_js(value, context, state)
    }
}
fn from_js_identity(value: &Value, context: &Context, state: &Rc<RefCell<State>>) -> HostValue {
    // Only an object can name a wrapper of some namespace; a primitive
    // converts identically in every namespace of this Context. The active
    // namespace (a pure read of the registry, with no effect) is therefore
    // resolved for an object alone, not for every primitive argument.
    let Value::Object(o) = value else {
        return from_js_primitive(value);
    };
    let state = host_namespaces::Active(state);
    if let Some((origin, id)) = host_namespaces::WrapperOrigin(&state, o) {
        return if Rc::ptr_eq(&origin, &state) {
            HostValue::Object(HostObjectRef { id })
        } else {
            native_wrapper_argument(origin, id, value)
        };
    }
    let state = state.borrow();
    if Value::strict_equals(value, &state.global) {
        return HostValue::Object(HostObjectRef { id: 0 });
    }
    if let Some(&id) = state.wrapper_ids.get(&o.identity()) {
        return HostValue::Object(HostObjectRef { id });
    }
    if context.is_callable(value) {
        HostValue::JavaScriptFunction(JavaScriptFunction::new(o.clone()))
    } else {
        HostValue::JavaScriptValue(JavaScriptValue::new_traced(value.clone()))
    }
}
/// A non-object script value as a host value: the same in every namespace
/// and Context (no wrapper identity, no realm state).
fn from_js_primitive(value: &Value) -> HostValue {
    match value {
        Value::Undefined => HostValue::default(),
        Value::Null => HostValue::Null(Default::default()),
        Value::Bool(v) => HostValue::Boolean(*v),
        Value::Int(v) => HostValue::Number(*v as f64),
        Value::Float(v) => HostValue::Number(*v),
        Value::Str(v) => match v.to_host_string() {
            Ok(value) => HostValue::String(value),
            Err(units) => HostValue::String16(units.into()),
        },
        _ => HostValue::JavaScriptValue(JavaScriptValue::new_traced(value.clone())),
    }
}
/// Whether `value` converts to a host value that never changes
/// (`from_js_primitive` of an immutable primitive: no traced handle).
fn is_constant_primitive(value: &Value) -> bool {
    matches!(
        value,
        Value::Undefined | Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)
    )
}
fn host_arguments(
    ctx: &Context,
    state: &Rc<RefCell<State>>,
    method: &HostMethodRef,
    arguments: &[Value],
) -> Vec<HostValue> {
    let host = host_namespaces::ObjectHost(state, method.receiver);
    let policy = host.borrow().ArgumentPolicy(method.receiver, &method.name);
    arguments
        .iter()
        .map(|value| policy_argument(policy, value, ctx, state))
        .collect()
}
/// The host arguments of a generated binding member function's call
/// (`Action::Member`): the receiver first, then the call's own arguments
/// under the member's argument policy. The receiver only selects the
/// member's wrapper namespace (invoke() resolves it again, and Localize
/// strips a lent owner of the entered namespace): like a V8 holder check,
/// a wrapper of this namespace crosses as its id; no native owner reference
/// or traced handle is allocated for it.
fn binding_arguments(
    ctx: &Context,
    state: &Rc<RefCell<State>>,
    member: HostBindingMember,
    arguments: &[Value],
) -> Vec<HostValue> {
    let receiver = arguments
        .first()
        .map_or_else(HostValue::default, |value| from_js_identity(value, ctx, state));
    let policy = {
        let (origin, value) = host_namespaces::TaggedIn(state, &receiver)
            .unwrap_or_else(|| (state.clone(), &receiver));
        if let HostValue::Object(object) = value {
            host_namespaces::ObjectHost(&origin, object.id)
                .borrow()
                .BindingArgumentPolicy(object.id, member)
        } else {
            HostArgumentPolicy::Values
        }
    };
    let mut values = Vec::with_capacity(arguments.len().max(1));
    values.push(receiver);
    values.extend(
        arguments
            .iter()
            .skip(1)
            .map(|value| policy_argument(policy, value, ctx, state)),
    );
    values
}
/// One script argument of a host call under the host's argument policy.
fn policy_argument(
    policy: HostArgumentPolicy,
    value: &Value,
    ctx: &Context,
    state: &Rc<RefCell<State>>,
) -> HostValue {
    match policy {
        HostArgumentPolicy::Identity => {
            HostValue::JavaScriptValue(JavaScriptValue::new_traced(value.clone()))
        }
        HostArgumentPolicy::NativeIdentity => {
            if let Value::Object(object) = value {
                if let Some((origin, id)) = host_namespaces::WrapperOrigin(state, object) {
                    let native = host_namespaces::ObjectHost(&origin, id)
                        .borrow()
                        .NativeObject(id)
                        .unwrap_or_else(|| Rc::new(HostObjectRef { id }));
                    let namespace = JavaScriptHostObjectNamespace::new(origin);
                    return HostValue::Retained(
                        Rc::new(JavaScriptNativeObjectReference::new(
                            namespace.Downgrade(),
                            native,
                            JavaScriptValue::new_traced(value.clone()),
                        )),
                        Box::new(HostValue::Object(HostObjectRef { id })),
                    );
                }
            }
            HostValue::JavaScriptValue(JavaScriptValue::new_traced(value.clone()))
        }
        HostArgumentPolicy::Values => from_js_argument(value, ctx, state, false),
        HostArgumentPolicy::ValuesKeepingBuffers => from_js_argument(value, ctx, state, true),
    }
}

fn error(ctx: &mut Context, exception: JavaScriptException) -> Value {
    let kind = match exception.kind {
        JavaScriptExceptionKind::kSyntaxError => ErrorKind::Syntax,
        JavaScriptExceptionKind::kTypeError => ErrorKind::Type,
        JavaScriptExceptionKind::kRangeError => ErrorKind::Range,
        JavaScriptExceptionKind::kRuntimeError => return ctx.make_plain_error(&exception.message),
    };
    ctx.make_error(kind, &exception.message)
}

fn exception(ctx: &mut Context, thrown: &Value, source: &str) -> JavaScriptException {
    let location = ctx.take_exception_location();
    exception_at(ctx, thrown, source, location)
}
fn exception_at(
    ctx: &mut Context,
    thrown: &Value,
    source: &str,
    location: Option<quickjs::quickjs::JSExceptionLocation>,
) -> JavaScriptException {
    let message = ctx.format_exception(thrown);
    let get = |ctx: &mut Context, name: &str| {
        let key = PropKey::from_string(&ctx.intern(name));
        ctx.get_property(thrown, &key).unwrap_or(Value::Undefined)
    };
    let stack_value = get(ctx, "stack");
    let stack = stack_value
        .as_string()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let line = get(ctx, "lineNumber").as_f64().unwrap_or(0.0) as usize;
    let column = get(ctx, "columnNumber")
        .as_f64()
        .map_or(usize::MAX, |n| n.max(1.0) as usize - 1);
    let kind = if message.starts_with("SyntaxError:") {
        JavaScriptExceptionKind::kSyntaxError
    } else if message.starts_with("TypeError:") {
        JavaScriptExceptionKind::kTypeError
    } else if message.starts_with("RangeError:") {
        JavaScriptExceptionKind::kRangeError
    } else {
        JavaScriptExceptionKind::kRuntimeError
    };
    JavaScriptException {
        kind,
        message,
        stack,
        source_name: location
            .as_ref()
            .map_or_else(|| source.into(), |location| location.filename.clone()),
        line: location.as_ref().map_or(line, |location| location.line),
        column: location.as_ref().map_or(column, |location| location.column),
        source_line: location.map_or_else(String::new, |location| location.source_line),
    }
}

fn result(ctx: &mut Context, value: JsResult<Value>, source: &str) -> JavaScriptResult {
    match value {
        Ok(value) => JavaScriptResult {
            value: JavaScriptValue::new_traced(value),
            exception: None,
        },
        Err(thrown) => JavaScriptResult {
            exception: Some(exception(ctx, &thrown, source)),
            value: JavaScriptValue::new_traced(thrown),
        },
    }
}

fn key_name(ctx: &mut Context, key: &Value) -> JsResult<Option<(String, HostSymbol)>> {
    // A real Proxy trap already receives a property key. Preserve ownership
    // validation, while avoiding redundant property-key conversion and Rc allocation for
    // its string inputs. Symbols and generic callers keep
    // the original observable ToPropertyKey conversion below.
    ctx.validate_value(key)?;
    match key {
        Value::Str(string) => return Ok(Some((string.to_string_lossy(), HostSymbol::kNone))),
        _ => {}
    }
    let key = ctx.to_property_key(key)?;
    Ok(match key {
        PropKey::Str(s) => Some((s.to_string_lossy(), HostSymbol::kNone)),
        PropKey::Index(n) => Some((n.to_string(), HostSymbol::kNone)),
        PropKey::Sym(s) if same_symbol(&s, &ctx.well_known.get(WellKnownSymbol::Iterator)) => {
            Some((String::new(), HostSymbol::kIterator))
        }
        _ => None,
    })
}

#[derive(Clone)]
enum Action {
    Get(HostObjectId),
    Set(HostObjectId),
    Has(HostObjectId),
    NativeGetter(HostObjectId, &'static str, String),
    EmptySetter,
    GlobalGet(String),
    GlobalSet(String),
    Method(HostMethodRef),
    /// A host function (`CreateHostFunction`): its callback, whether it
    /// captured a receiver, its ExceptionContext and, when every captured
    /// data value is a constant primitive, those values already converted
    /// (see `CreateHostFunction`).
    Callback(HostMethodRef, bool, Option<HostExceptionContext>, Option<Rc<CallbackConstants, MemoryAllocator>>),
    /// A generated binding member function (`__idlMember`): its call is
    /// one host call naming the member, the receiver first.
    Member(HostBindingMember),
}
struct HostFunction {
    state: Rc<RefCell<State>>,
    action: Action,
}

/// A host function's captured data after `this`, converted once at creation
/// when all are constant primitives (`CreateHostFunction`), and the argument
/// vector its calls reuse.
///
/// A call's host arguments are `[this, values.., the call's arguments..]`.
/// `spare` keeps the vector of the previous call with its first
/// `1 + values.len()` elements, a placeholder receiver and `values`
/// themselves, so a call reuses the vector and its constant strings instead
/// of allocating the vector and cloning each string. This is equivalent to
/// building `[this] + values.clone() + arguments` afresh:
/// - every element of `values` is an immutable primitive
///   (`from_js_primitive` of `is_constant_primitive`: Undefined, Null,
///   Boolean, Number, String, String16; no interior mutability);
/// - the host sees the arguments only as a shared slice (`HostCall`), and
///   `invoke_with_receiver` only replaces element 0 and `Localize`s elements
///   in place, which changes only `Retained` values (`TaggedIn`) and records
///   or arrays holding them, so the constant prefix leaves a call unchanged;
/// - the length never changes during the call, so truncating to the prefix
///   drops exactly the call's own arguments;
/// - a reentrant call of the same function while the vector is lent finds
///   `spare` empty and builds a fresh vector by cloning, as before; a panic
///   loses the lent vector, and the next call builds a fresh one.
struct CallbackConstants {
    values: Box<[HostValue], MemoryAllocator>,
    spare: Cell<Option<Vec<HostValue, MemoryAllocator>>>,
}

impl CallbackConstants {
    fn capture(data: &[Value], owner: &MemoryAllocator) -> Option<Rc<Self, MemoryAllocator>> {
        let mut values = Vec::with_capacity_in(data.len(), owner.clone());
        for value in data {
            if !is_constant_primitive(value) {
                return None;
            }
            values.push(from_js_primitive(value));
        }
        Some(Rc::new_in(Self {
            values: values.into_boxed_slice(),
            spare: Cell::new(None),
        }, owner.clone()))
    }

    /// `[this, values..]`, with room for `extra` more arguments.
    fn Arguments(&self, this: HostValue, extra: usize) -> Vec<HostValue, MemoryAllocator> {
        match self.spare.take() {
            Some(mut arguments) => {
                debug_assert_eq!(arguments.len(), 1 + self.values.len());
                arguments[0] = this;
                arguments.reserve(extra);
                arguments
            }
            None => {
                let mut arguments = Vec::with_capacity_in(
                    1 + self.values.len() + extra,
                    Box::allocator(&self.values).clone(),
                );
                arguments.push(this);
                arguments.extend(self.values.iter().cloned());
                arguments
            }
        }
    }

    /// Keeps a call's `arguments` (from `Arguments`) for the next call. The
    /// call's values drop here in the order the vector's own drop used: the
    /// receiver first, then the call's arguments in order (the constant
    /// prefix, whose drop has no effect, is kept).
    fn Recycle(&self, mut arguments: Vec<HostValue, MemoryAllocator>) {
        debug_assert!(arguments.len() > self.values.len());
        drop(std::mem::take(&mut arguments[0]));
        arguments.truncate(1 + self.values.len());
        self.spare.set(Some(arguments));
    }
}

fn invoke(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    call: &HostCall<'_>,
    mut arguments: Vec<HostValue>,
    receiver_origin: Option<(Rc<RefCell<State>>, HostObjectId)>,
) -> HostResult {
    invoke_with_receiver(ctx, state, call, &mut arguments, receiver_origin, None)
}

/// `invoke`, where `deferred_this` (a host function's call only: no
/// `HostCall::binding`, `receiver_origin` its `this` wrapper's origin) is
/// the script `this` whose host value crossed as the plain reference
/// `HostValue::Object` of `receiver_origin`'s id in `arguments[0]`, in
/// place of its native reference (`native_wrapper_argument`). The native
/// reference is built here only when the call's host could observe it.
///
/// `arguments` is lent, not consumed, so a host function can keep its
/// argument vector across calls (`CallbackConstants`). This function only
/// replaces `arguments[0]` and localizes elements in place, never changing
/// the length. Each caller drops (or recycles) the vector right after this
/// returns, which is where the consumed vector was dropped before (a
/// parameter is dropped after the body's locals, at return), so no drop
/// moves relative to the call's scopes.
fn invoke_with_receiver(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    call: &HostCall<'_>,
    arguments: &mut [HostValue],
    receiver_origin: Option<(Rc<RefCell<State>>, HostObjectId)>,
    deferred_this: Option<&Value>,
) -> HostResult {
    debug_assert!(
        deferred_this.is_none() || (receiver_origin.is_some() && call.binding.is_none()),
        "a deferred `this` names the receiver of a host function call"
    );
    // Host operation dispatch: receiver/namespace resolution, the host's
    // PrepareInvocation and its invocation (V8 callback -> Blink method).
    let mut trace = browser_tracing::span("javascript", "HostCall.Dispatch");
    trace.set("operation", call.operation as u8 as f64);
    // A wrapper the collector freed since the last synchronization names a
    // native object its host retires on release (DOMDataStore entry removal
    // when the wrapper dies). Deliver those releases before the host
    // computes its answer: an owner that still holds the native object
    // (an element's ValidityState, a DataTransfer's item list) then wraps
    // it again under a live identity instead of returning an id the
    // synchronization after the call would retire. Only an outermost host
    // call does this: a call nested in another (a custom element
    // constructor run by createElement's reactions) must not synchronize
    // the graph in the middle of the outer call, whose answer still names
    // its objects; the nested call's host_result synchronizes after it.
    let hooks = state.borrow().hooks.clone();
    let (_host_call, outermost) = HostCallScope::Enter(hooks);
    // The roots stay alive for the whole call.
    let _released_roots = if outermost {
        match host_graph::SynchronizeReleased(ctx, state) {
            Ok(roots) => roots,
            Err(thrown) => {
                return HostResult {
                    thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(thrown))),
                    ..Default::default()
                }
            }
        }
    } else {
        Vec::new()
    };
    let (mut origin, receiver) = receiver_origin.unwrap_or_else(|| (state.clone(), call.receiver));
    let mut host = host_namespaces::ObjectHost(&origin, receiver);
    // A generated binding member function's call carries its actual
    // receiver first. Resolve that wrapper's originating namespace before
    // consulting the native binding, never interpreting a new Document's
    // equal numeric id in the old host.
    if call.binding.is_some() {
        if let Some(value) = arguments.first() {
            let (owner, value) =
                host_namespaces::TaggedIn(state, value).unwrap_or_else(|| (state.clone(), value));
            if let HostValue::Object(receiver) = value {
                if receiver.id != 0 {
                    origin = owner;
                    host = host_namespaces::ObjectHost(&origin, receiver.id);
                }
            }
        }
    }
    // A host function's `this` wrapper (`Action::Callback`, such as the
    // generated attribute getter of `el.tagName`: Blink's per-attribute V8
    // getter callback, which reads its holder's ScriptWrappable directly).
    // Its native reference names `origin` (`native_wrapper_argument`
    // tags it with `JavaScriptHostObjectNamespace::new(origin)`), and that
    // reference is observable only through `arguments` before the
    // `Localize` below; after it the host sees what Localize leaves. When
    // `host` is not the realm's global host and not a Window host:
    // - its ArgumentNamespace is the trait's default `None`: only the
    //   Window host (`IsWindowHost`) overrides it; every other host
    //   (Document bindings, dedicated worker global scope, script runner and
    //   test hosts) keeps the default, so the argument form is never read
    //   and `runtime_origin` is `origin`;
    // - `!global_host` holds, so Localize runs over `arguments` with
    //   `runtime_origin` = `origin`, and strips the reference tagged with
    //   `origin` (TaggedIn upgrades it to the same state; the Wrap form
    //   used without a native object is stripped alike) back to exactly
    //   `HostValue::Object { id: receiver }`.
    // So the plain reference the Callback arm passed is what the host sees
    // either way, and the native reference (a NativeObject lookup in the
    // host and three allocations, stripped again at once) is built only
    // for the global or a Window host, where it may cross as it is. The
    // wrapper is `this` of the running call, so it is live: the release
    // delivery above retired neither its id nor its native object, and
    // the reference built here equals the one built before it.
    if let Some(this) = deferred_this {
        let localized = !Rc::ptr_eq(&host, &origin.borrow().global_host)
            && !host.borrow().IsWindowHost();
        if !localized {
            arguments[0] = native_wrapper_argument(origin.clone(), receiver, this);
        }
    }
    let argument_namespace = host.borrow().ArgumentNamespace(&HostCall {
        arguments,
        ..*call
    });
    let runtime_origin = argument_namespace
        .as_ref()
        .map_or_else(|| origin.clone(), host_namespaces::StateFor);
    assert!(
        Rc::ptr_eq(
            &origin.borrow().namespaces,
            &runtime_origin.borrow().namespaces
        ),
        "same Context argument namespace"
    );
    // Whether the call's host is the realm global's, compared once before
    // the invocation (as the handle cloned here before did) without
    // cloning the global host's handle.
    let global_host = Rc::ptr_eq(&host, &origin.borrow().global_host);
    if argument_namespace.is_some()
        || !global_host
        || !host_namespaces::IsWindow(&origin)
    {
        for value in arguments.iter_mut() {
            host_namespaces::Localize(value, &runtime_origin);
        }
    }
    let local = HostCall {
        arguments,
        ..*call
    };
    // A host function's call (`HostFunction::call`) has already entered its
    // own namespace; entering the innermost namespace again changes no
    // observable state (`EnterUnlessInnermost`), so it is skipped.
    let _namespace = host_namespaces::EnterUnlessInnermost(&runtime_origin);
    let continuation = host.borrow_mut().PrepareInvocation(&local);
    let mut runtime = HostRuntime {
        context: ctx,
        state: &runtime_origin,
    };
    let mut answer = if let Some(run) = continuation {
        run(&mut runtime)
    } else {
        host.borrow_mut().InvokeWithRuntime(&local, &mut runtime)
    };
    if argument_namespace.is_some() || !global_host {
        let namespace = JavaScriptHostObjectNamespace::new(runtime_origin);
        // A primitive converts identically in every namespace of this
        // Context; only values naming host objects carry their origin.
        if !matches!(
            answer.value,
            HostValue::Undefined(_)
                | HostValue::Null(_)
                | HostValue::Boolean(_)
                | HostValue::Number(_)
                | HostValue::String(_)
                | HostValue::String16(_)
        ) {
            answer.value = namespace.Wrap(answer.value);
        }
        answer.thrown = answer.thrown.map(|value| namespace.Wrap(value));
    } else {
        host_namespaces::RecordGlobalResult(state, &answer.value);
    }
    answer
}

/// A script operation's value, or its thrown exception, as a host result.
fn script_result(result: JsResult<Value>) -> HostResult {
    match result {
        Ok(value) => HostResult {
            value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
            ..Default::default()
        },
        Err(value) => HostResult {
            thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                value,
            ))),
            ..Default::default()
        },
    }
}

fn host_result(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    result: HostResult,
) -> JsResult<Value> {
    let _host_roots = SynchronizeHostGraph(ctx, state)?;
    if let Some(thrown) = result.thrown {
        return Err(to_js_value(ctx, state, &thrown)?);
    }
    if let Some(e) = result.exception {
        Err(error(ctx, e))
    } else {
        to_js_value(ctx, state, &result.value)
    }
}

/// ExceptionState::AddExceptionContext for the exception a binding member
/// or host function answers with: the TypeError / RangeError the host
/// throws through its ExceptionState carries the member's context. An
/// author exception rethrown by the host (`HostResult::thrown`) stays as
/// it is, as Blink's RethrowV8Exception does.
fn with_exception_context(
    mut answer: HostResult,
    context: Option<HostExceptionContext>,
) -> HostResult {
    if let (Some(context), Some(exception)) = (context, answer.exception.as_mut()) {
        if exception.kind != JavaScriptExceptionKind::kRuntimeError {
            exception.message = context.AddExceptionContext(&exception.message);
        }
    }
    answer
}

impl HostCallable for HostFunction {
    fn call(
        &self,
        ctx: &mut Context,
        this: &Value,
        args: &[Value],
        data: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        let _boundary = bridge_profile::enter(bridge_profile::Phase::Call);
        let state = &self.state;
        let _namespace = host_namespaces::Enter(state);
        match &self.action {
            Action::Callback(method, capture_receiver, context, constant_data) => {
                let receiver_origin = this
                    .as_object()
                    .and_then(|object| host_namespaces::WrapperOrigin(state, object));
                let data = if *capture_receiver { &data[1..] } else { data };
                let mut values = {
                    let _conversion = bridge_profile::enter(bridge_profile::Phase::Arguments);
                    // `this` as from_js_argument converts it: a wrapper (its
                    // origin just resolved above; the registry is not
                    // changed in between) crosses as its native reference,
                    // any other value through from_js_argument. The
                    // wrapper's reference is deferred: it crosses as its
                    // plain id, and `invoke_with_receiver` builds the
                    // native reference only for a host that can observe it
                    // (its proof).
                    let receiver = match &receiver_origin {
                        Some((_, id)) => HostValue::Object(HostObjectRef { id: *id }),
                        None => from_js_argument(this, ctx, state, false),
                    };
                    // The captured data are the function's immutable
                    // JSCFunctionData: constant primitives (the generated
                    // getter's interface, member and lenient flag) were
                    // converted once at creation, as Blink's generated
                    // callbacks are bound per attribute, and their calls
                    // reuse one argument vector (`CallbackConstants`).
                    let mut values = match constant_data {
                        Some(constants) => {
                            debug_assert_eq!(constants.values.len(), data.len());
                            constants.Arguments(receiver, args.len())
                        }
                        None => {
                            let mut values = Vec::with_capacity_in(
                                1 + data.len() + args.len(),
                                ctx.host_function_allocator().clone(),
                            );
                            values.push(receiver);
                            values.extend(
                                data.iter()
                                    .map(|value| from_js_argument(value, ctx, state, false)),
                            );
                            values
                        }
                    };
                    values.extend(
                        args.iter()
                            .map(|value| from_js_argument(value, ctx, state, false)),
                    );
                    values
                };
                let deferred_this = receiver_origin.is_some().then_some(this);
                let answer = invoke_with_receiver(
                    ctx,
                    state,
                    &HostCall {
                        receiver: method.receiver,
                        operation: HostOperation::kCall,
                        member: &method.name,
                        symbol: HostSymbol::kNone,
                        arguments: &[],
                        binding: None,
                    },
                    &mut values,
                    receiver_origin,
                    deferred_this,
                );
                // The call's arguments drop here, before host_result, where
                // invoke_with_receiver dropped them when it consumed them.
                match constant_data {
                    Some(constants) => constants.Recycle(values),
                    None => drop(values),
                }
                host_result(ctx, state, with_exception_context(answer, *context))
            }
            Action::Method(method) => {
                let values: Vec<_> = {
                    let _conversion = bridge_profile::enter(bridge_profile::Phase::Arguments);
                    host_arguments(ctx, state, method, args)
                };
                let answer = invoke(
                    ctx,
                    state,
                    &HostCall {
                        receiver: method.receiver,
                        operation: HostOperation::kCall,
                        member: &method.name,
                        symbol: HostSymbol::kNone,
                        arguments: &[],
                        binding: None,
                    },
                    values,
                    None,
                );
                host_result(ctx, state, answer)
            }
            // A generated binding member function: the member crosses as its
            // typed id, the receiver as the first argument (the generated
            // bootstrap calls it as `member(receiver, ...arguments)` after
            // its conversions and brand check).
            Action::Member(member) => {
                let values = {
                    let _conversion = bridge_profile::enter(bridge_profile::Phase::Arguments);
                    binding_arguments(ctx, state, *member, args)
                };
                let answer = invoke(
                    ctx,
                    state,
                    &HostCall {
                        receiver: 0,
                        operation: HostOperation::kCall,
                        member: "",
                        symbol: HostSymbol::kNone,
                        arguments: &[],
                        binding: Some(*member),
                    },
                    values,
                    None,
                );
                host_result(ctx, state, with_exception_context(answer, member.context))
            }
            Action::NativeGetter(id, getter, key) => {
                native_properties::get(ctx, state, *id, getter, key)
            }
            Action::EmptySetter => Ok(Value::Undefined),
            Action::GlobalGet(name) => {
                let cached = state.borrow().same_object_attributes.get(name).cloned();
                if let Some(cached) = cached {
                    return Ok(cached);
                }
                let answer = invoke(
                    ctx,
                    state,
                    &HostCall {
                        receiver: 0,
                        operation: HostOperation::kGet,
                        member: name,
                        symbol: HostSymbol::kNone,
                        arguments: &[],
                        binding: None,
                    },
                    Vec::new(),
                    None,
                );
                if answer.handled || answer.exception.is_some() {
                    let same_object = answer.exception.is_none()
                        && answer.thrown.is_none()
                        && matches!(
                            answer.value,
                            HostValue::Object(_) | HostValue::Retained(..)
                        );
                    let value = host_result(ctx, state, answer)?;
                    if same_object && value.is_object() {
                        let host = state.borrow().global_host.clone();
                        let same_object = host
                            .try_borrow()
                            .is_ok_and(|host| host.IsGlobalSameObjectAttribute(name));
                        if same_object {
                            state
                                .borrow_mut()
                                .same_object_attributes
                                .insert(name.clone(), value.clone());
                        }
                    }
                    Ok(value)
                } else {
                    let _host_roots = SynchronizeHostGraph(ctx, state)?;
                    Ok(state
                        .borrow()
                        .fallbacks
                        .get(name)
                        .cloned()
                        .unwrap_or(Value::Undefined))
                }
            }
            Action::GlobalSet(name) => {
                let value = args.first().cloned().unwrap_or(Value::Undefined);
                let host_value = {
                    let _conversion = bridge_profile::enter(bridge_profile::Phase::Arguments);
                    from_js_argument(&value, ctx, state, false)
                };
                let answer = invoke(
                    ctx,
                    state,
                    &HostCall {
                        receiver: 0,
                        operation: HostOperation::kSet,
                        member: name,
                        symbol: HostSymbol::kNone,
                        arguments: &[],
                        binding: None,
                    },
                    vec![host_value],
                    None,
                );
                let _host_roots = SynchronizeHostGraph(ctx, state)?;
                if let Some(thrown) = answer.thrown {
                    return Err(to_js_value(ctx, state, &thrown)?);
                }
                if let Some(e) = answer.exception {
                    return Err(error(ctx, e));
                }
                if !answer.handled {
                    state.borrow_mut().fallbacks.insert(name.clone(), value);
                }
                Ok(Value::Undefined)
            }
            Action::Get(id) | Action::Set(id) | Action::Has(id) => {
                let mut _host_roots = Vec::new();
                let target = args.first().cloned().unwrap_or(Value::Undefined);
                let key = args.get(1).cloned().unwrap_or(Value::Undefined);
                let set = matches!(self.action, Action::Set(_));
                let has = matches!(self.action, Action::Has(_));
                let value = args.get(2).cloned().unwrap_or(Value::Undefined);
                let receiver = args
                    .get(if set { 3 } else { 2 })
                    .cloned()
                    .unwrap_or(Value::Undefined);
                // Web IDL platform objects are ordinary for properties that
                // are not indexed or named: [[Get]] / [[Set]] /
                // [[HasProperty]] find an own property before the interface
                // members V8 installs on the prototype chain (or the
                // non-[LegacyOverrideBuiltIns] named property visibility
                // check, Web IDL 3.9.1, hides a named property behind it). An
                // author's Object.defineProperty(event, 'currentTarget', ...)
                // (GitHub's delegated-events) therefore shadows the native
                // member, and a non-configurable own data property keeps the
                // Proxy [[Get]] invariant.
                let own = match target.as_object() {
                    Some(object) => {
                        let property = ctx.to_property_key(&key)?;
                        ctx.has_own_property(object, &property)?
                    }
                    None => false,
                };
                let named = if own { None } else { key_name(ctx, &key)? };
                if let Some((name, symbol)) = named {
                    let set_value = set.then(|| {
                        let _conversion = bridge_profile::enter(bridge_profile::Phase::Arguments);
                        from_js_argument(&value, ctx, state, false)
                    });
                    let values = set_value.into_iter().collect();
                    let answer = invoke(
                        ctx,
                        state,
                        &HostCall {
                            receiver: *id,
                            operation: if set {
                                HostOperation::kSet
                            } else {
                                HostOperation::kGet
                            },
                            member: &name,
                            symbol,
                            arguments: &[],
                            binding: None,
                        },
                        values,
                        None,
                    );
                    _host_roots.extend(SynchronizeHostGraph(ctx, state)?);
                    if let Some(thrown) = answer.thrown {
                        return Err(to_js_value(ctx, state, &thrown)?);
                    }
                    if let Some(e) = answer.exception {
                        return Err(error(ctx, e));
                    }
                    if answer.handled {
                        return if has || set {
                            Ok(Value::Bool(true))
                        } else {
                            to_js_value(ctx, state, &answer.value)
                        };
                    }
                }
                if has {
                    let property = ctx.to_property_key(&key)?;
                    return Ok(Value::Bool(ctx.has_property(
                        target.as_object().expect("proxy target"),
                        &property,
                    )?));
                }
                let function = {
                    let s = state.borrow();
                    if set {
                        s.reflect_set.clone()
                    } else {
                        s.reflect_get.clone()
                    }
                };
                if set {
                    ctx.call(function, Value::Undefined, &[target, key, value, receiver])
                } else {
                    ctx.call(function, Value::Undefined, &[target, key, receiver])
                }
            }
        }
    }
}

/// The indexed property getter of a Window realm's global object (Blink's
/// generated V8Window IndexedPropertyGetterCallback, which calls
/// DOMWindow::AnonymousIndexedGetter): one host call on the global
/// (receiver 0, `GLOBAL_INDEXED_GETTER`) with the index. An unhandled answer
/// is "not intercepted". The realm state is weak, like the named
/// properties' holder namespace.
struct HostGlobalIndexedProperties {
    state: std::rc::Weak<RefCell<State>>,
}
impl IndexedPropertyInterceptor for HostGlobalIndexedProperties {
    fn get(&self, ctx: &mut Context, index: u32) -> JsResult<Option<Value>> {
        let Some(state) = self.state.upgrade() else {
            return Ok(None);
        };
        let answer = {
            let _boundary = bridge_profile::enter(bridge_profile::Phase::Call);
            let _namespace = host_namespaces::Enter(&state);
            invoke(
                ctx,
                &state,
                &HostCall {
                    receiver: 0,
                    operation: HostOperation::kCall,
                    member: GLOBAL_INDEXED_GETTER,
                    symbol: HostSymbol::kNone,
                    arguments: &[],
                    binding: None,
                },
                vec![HostValue::Number(f64::from(index))],
                Some((state.clone(), 0)),
            )
        };
        let _host_roots = SynchronizeHostGraph(ctx, &state)?;
        if let Some(thrown) = answer.thrown {
            return Err(to_js_value(ctx, &state, &thrown)?);
        }
        if let Some(e) = answer.exception {
            return Err(error(ctx, e));
        }
        if !answer.handled {
            return Ok(None);
        }
        to_js_value(ctx, &state, &answer.value).map(Some)
    }
}

/// Generated V8 named-property callbacks of one platform object (for example
/// V8CSSStyleDeclaration::NamedPropertyGetterCallback/SetterCallback/
/// QueryCallback): each is one host call on the holder, with no JavaScript
/// trap in between. The holder namespace is weak; the VM object traces the
/// holder wrapper itself, so no Rust edge retains the realm.
struct HostNamedProperties {
    indexed: Option<HostIndexedAndNamedProperties>,
    state: std::rc::Weak<RefCell<State>>,
    holder: HostObjectId,
    getter: String,
    setter: String,
    query: String,
    setter_conversion: HostNamedSetterConversion,
    deleter: String,
    enumerator: String,
}
impl HostNamedProperties {
    fn is_index(name: &JsString) -> bool {
        Self::name(name).is_some_and(|key| {
            key.parse::<u32>().is_ok_and(|index| index != u32::MAX && index.to_string() == key)
        })
    }
    fn invoke(
        &self,
        ctx: &mut Context,
        state: &Rc<RefCell<State>>,
        member: &str,
        arguments: Vec<HostValue>,
    ) -> HostResult {
        let _boundary = bridge_profile::enter(bridge_profile::Phase::Call);
        let _namespace = host_namespaces::Enter(state);
        invoke(
            ctx,
            state,
            &HostCall {
                receiver: self.holder,
                operation: HostOperation::kCall,
                member,
                symbol: HostSymbol::kNone,
                arguments: &[],
                binding: None,
            },
            arguments,
            Some((state.clone(), self.holder)),
        )
    }
    // Named callbacks only see well-formed names; a lone surrogate never
    // names a host property.
    fn name(name: &JsString) -> Option<String> {
        name.to_host_string().ok()
    }
    fn query_name(
        &self,
        ctx: &mut Context,
        state: &Rc<RefCell<State>>,
        name: String,
    ) -> JsResult<bool> {
        let answer = self.invoke(ctx, state, &self.query, vec![HostValue::String(name)]);
        let _host_roots = SynchronizeHostGraph(ctx, state)?;
        if let Some(thrown) = answer.thrown {
            return Err(to_js_value(ctx, state, &thrown)?);
        }
        if let Some(e) = answer.exception {
            return Err(error(ctx, e));
        }
        Ok(answer.handled && matches!(answer.value, HostValue::Boolean(true)))
    }
}
impl NamedPropertyInterceptor for HostNamedProperties {
    fn indexed(&self) -> bool {
        self.indexed.is_some()
    }
    fn override_builtins(&self) -> bool {
        self.indexed.is_some_and(|config| config.override_builtins)
    }
    fn enumerable(&self, name: &JsString) -> bool {
        self.indexed.is_none_or(|config| config.enumerable_names || Self::is_index(name))
    }
    fn get(&self, ctx: &mut Context, name: &JsString) -> JsResult<Option<Value>> {
        let (Some(state), Some(name)) = (self.state.upgrade(), Self::name(name)) else {
            return Ok(None);
        };
        let answer = self.invoke(ctx, &state, &self.getter, vec![HostValue::String(name)]);
        let _host_roots = SynchronizeHostGraph(ctx, &state)?;
        if let Some(thrown) = answer.thrown {
            return Err(to_js_value(ctx, &state, &thrown)?);
        }
        if let Some(e) = answer.exception {
            return Err(error(ctx, e));
        }
        if !answer.handled {
            return Ok(None);
        }
        to_js_value(ctx, &state, &answer.value).map(Some)
    }
    fn set(&self, ctx: &mut Context, name: &JsString, value: &Value) -> JsResult<bool> {
        // V8 NamedPropertySetterCallback: name/value conversion, then the
        // host setter (AnonymousNamedSetter), then the graph sync after it.
        let _trace = browser_tracing::span("javascript", "NamedProperty.Set");
        // No named setter (Web IDL 3.9.2 [[Set]] of a platform object
        // without one, and a named properties object): OrdinarySet.
        if self.setter.is_empty() {
            return Ok(false);
        }
        let (Some(state), Some(name)) = (self.state.upgrade(), Self::name(name)) else {
            return Ok(false);
        };
        let conversion = browser_tracing::span("javascript", "NamedProperty.SetterConversion");
        let value = match self.setter_conversion {
            HostNamedSetterConversion::Any => {
                let _conversion = bridge_profile::enter(bridge_profile::Phase::Arguments);
                from_js_argument(value, ctx, &state, false)
            }
            HostNamedSetterConversion::DOMString => {
                let text = ctx.to_js_string(value)?;
                match text.to_host_string() {
                    Ok(text) => HostValue::String(text),
                    Err(units) => HostValue::String16(units.into()),
                }
            }
            HostNamedSetterConversion::LegacyNullToEmptyString => match value {
                Value::Str(text) => match text.to_host_string() {
                    Ok(text) => HostValue::String(text),
                    Err(units) => HostValue::String16(units.into()),
                },
                Value::Null => HostValue::String(String::new()),
                value => {
                    // Author toString runs only for an intercepted name.
                    if matches!(value, Value::Object(_))
                        && !self.query_name(ctx, &state, name.clone())?
                    {
                        return Ok(false);
                    }
                    let text = ctx.to_js_string(value)?;
                    match text.to_host_string() {
                        Ok(text) => HostValue::String(text),
                        Err(units) => HostValue::String16(units.into()),
                    }
                }
            },
        };
        drop(conversion);
        let answer = self.invoke(
            ctx,
            &state,
            &self.setter,
            vec![HostValue::String(name), value],
        );
        let _host_roots = SynchronizeHostGraph(ctx, &state)?;
        if let Some(thrown) = answer.thrown {
            return Err(to_js_value(ctx, &state, &thrown)?);
        }
        if let Some(e) = answer.exception {
            return Err(error(ctx, e));
        }
        Ok(answer.handled)
    }
    fn query(&self, ctx: &mut Context, name: &JsString) -> JsResult<bool> {
        let (Some(state), Some(name)) = (self.state.upgrade(), Self::name(name)) else {
            return Ok(false);
        };
        self.query_name(ctx, &state, name)
    }
    // V8 NamedPropertyDeleterCallback: the host deleter, then the graph sync
    // after it. `Boolean(false)` is a failed deletion.
    fn delete(&self, ctx: &mut Context, name: &JsString) -> JsResult<Option<bool>> {
        if self.deleter.is_empty() {
            // A [NotEnumerable] getter has no named property query or
            // deleter. The indexed getter still rejects deletion.
            if self.override_builtins() && !Self::is_index(name) {
                return Ok(Some(true));
            }
            return Ok(None);
        }
        let (Some(state), Some(name)) = (self.state.upgrade(), Self::name(name)) else {
            return Ok(None);
        };
        let answer = self.invoke(ctx, &state, &self.deleter, vec![HostValue::String(name)]);
        let _host_roots = SynchronizeHostGraph(ctx, &state)?;
        if let Some(thrown) = answer.thrown {
            return Err(to_js_value(ctx, &state, &thrown)?);
        }
        if let Some(e) = answer.exception {
            return Err(error(ctx, e));
        }
        if !answer.handled {
            return Ok(None);
        }
        Ok(Some(!matches!(answer.value, HostValue::Boolean(false))))
    }
    // V8 NamedPropertyEnumeratorCallback: the supported property names.
    fn names(&self, ctx: &mut Context) -> JsResult<Vec<JsString>> {
        if self.enumerator.is_empty() {
            return Ok(Vec::new());
        }
        let Some(state) = self.state.upgrade() else {
            return Ok(Vec::new());
        };
        let answer = self.invoke(ctx, &state, &self.enumerator, Vec::new());
        let _host_roots = SynchronizeHostGraph(ctx, &state)?;
        if let Some(thrown) = answer.thrown {
            return Err(to_js_value(ctx, &state, &thrown)?);
        }
        if let Some(e) = answer.exception {
            return Err(error(ctx, e));
        }
        // A host namespace tags a non-primitive answer with its origin.
        let mut value = answer.value;
        while let HostValue::Retained(_, inner) = value {
            value = *inner;
        }
        let HostValue::Array(names) = value else {
            return Ok(Vec::new());
        };
        Ok(names
            .iter()
            .filter_map(|name| match name {
                HostValue::String(name) => Some(ctx.intern(name)),
                HostValue::String16(name) => Some(ctx.intern_utf16(name)),
                _ => None,
            })
            .collect())
    }
    fn writable(&self) -> bool {
        !self.setter.is_empty()
    }
}

fn function(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    action: Action,
    name: &str,
    length: u32,
) -> Value {
    Value::Object(ctx.new_host_function(
        HostFunction {
            state: state.clone(),
            action,
        },
        Vec::new(),
        name,
        length,
    ))
}

fn install_prototype(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    id: HostObjectId,
) -> JsResult<()> {
    let entry = state
        .borrow()
        .wrappers
        .get(&id)
        .and_then(|w| w.target.get().map(|target| (target, w.prototype_installed)));
    let Some((target, false)) = entry else {
        return Ok(());
    };
    // A wrapper whose prototype script already set (HTMLConstructor's
    // [[SetPrototypeOf]] to the custom element's prototype) keeps it; only
    // a wrapper still on %Object.prototype% takes its interface prototype.
    if !ctx.has_default_prototype(&target) {
        if let Some(w) = state.borrow_mut().wrappers.get_mut(&id) {
            w.prototype_installed = true;
        }
        return Ok(());
    }
    let host = host_namespaces::ObjectHost(state, id);
    let answer = host.borrow_mut().PrototypeFor(id);
    if answer.handled && answer.exception.is_none() {
        let value = to_js(ctx, state, &answer.value)?;
        if value.is_null() || value.is_object() {
            if ctx.set_prototype_of(&target, value.as_object().cloned())? {
                // Blink IDLMemberInstaller::InstallAttribute/InstallOperation
                // (idl_member_installer.cc:245-252,355-362): define the
                // instance members on the actual target before publication.
                let members = value.as_object().and_then(|prototype| {
                    state.borrow().namespaces.InstanceMembers(prototype)
                });
                if let Some(members) = members {
                    for (key, property) in members.iter() {
                        if !ctx.define_own(&target, key.clone(), property.clone()) {
                            return Err(ctx.type_error("cannot install instance member"));
                        }
                    }
                }
                if let Some(w) = state.borrow_mut().wrappers.get_mut(&id) {
                    w.prototype_installed = true;
                }
                if state.borrow().document_object == Some(id) {
                    native_properties::install(ctx, state, id, &*host.borrow())?;
                }
            }
        }
    }
    Ok(())
}

fn to_js(ctx: &mut Context, state: &Rc<RefCell<State>>, value: &HostValue) -> JsResult<Value> {
    let state = host_namespaces::Active(state);
    let state = &state;
    let _host_roots = SynchronizeHostGraph(ctx, state)?;
    to_js_value(ctx, state, value)
}

// The caller holds the synchronized host roots across the whole conversion.
// Recursive records and callback arguments must not poll the host per object.
fn to_js_value(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    value: &HostValue,
) -> JsResult<Value> {
    let _conversion = bridge_profile::enter(bridge_profile::Phase::Return);
    if let HostValue::Retained(owner, _) = value {
        if owner
            .downcast_ref::<JavaScriptNativeObjectReference>()
            .is_some_and(|reference| reference.Namespace().Upgrade().is_none())
        {
            return Err(ctx.type_error("Native object belongs to a destroyed Context"));
        }
        if owner
            .downcast_ref::<WeakJavaScriptHostObjectNamespace>()
            .is_some_and(|namespace| namespace.Upgrade().is_none())
        {
            return Err(ctx.type_error("Native object belongs to a destroyed Context"));
        }
    }
    if matches!(value, HostValue::Retained(owner, _) if owner.is::<HostObjectOwnerIdentity>())
        && host_namespaces::TaggedIn(state, value).is_none()
    {
        return Err(ctx.type_error("Native object owner does not belong to this Context"));
    }
    if let Some((origin, value)) = host_namespaces::TaggedIn(state, value) {
        if origin.borrow().agent_identity != ctx.AgentIdentity() {
            return Err(ctx.type_error("Native object namespace belongs to another Agent"));
        }
        let _namespace = host_namespaces::Enter(&origin);
        // A value of another realm's namespace (a same-origin frame's
        // global or node) converts in that realm's Context, where its
        // wrapper and the wrapper's prototype live.
        let foreign = (!Rc::ptr_eq(&origin.borrow().namespaces, &state.borrow().namespaces))
            .then(|| origin.borrow().realm.Upgrade())
            .flatten();
        if let Some(mut foreign) = foreign {
            let roots = SynchronizeHostGraph(&mut foreign, &origin)?;
            let value = to_js_value(&mut foreign, &origin, value);
            drop(roots);
            return value;
        }
        let roots = SynchronizeHostGraph(ctx, &origin)?;
        let value = to_js_value(ctx, &origin, value);
        drop(roots);
        return value;
    }
    if let HostValue::Object(object) = value {
        let origin = host_namespaces::ObjectState(state, object.id);
        if !Rc::ptr_eq(&origin, state) {
            let _namespace = host_namespaces::Enter(&origin);
            return to_js_value(ctx, &origin, value);
        }
    }
    let value = match value {
        HostValue::Undefined(_) => Value::Undefined,
        HostValue::Null(_) => Value::Null,
        HostValue::Boolean(v) => Value::Bool(*v),
        HostValue::Number(v) => Value::number(*v),
        HostValue::String(v) => Value::Str(ctx.intern(v)),
        HostValue::String16(v) => Value::Str(ctx.intern_utf16(v)),
        HostValue::Bytes(v) => ctx.new_array_buffer_copy(v)?,
        HostValue::Retained(_, value) => to_js_value(ctx, state, value)?,
        HostValue::Array(items) => {
            let array = ctx.try_new_array()?;
            for (index, item) in items.iter().enumerate() {
                let item = to_js_value(ctx, state, item)?;
                ctx.define_data_value(&array, &index.to_string(), item, PropFlags::C_W_E)?;
            }
            Value::Object(array)
        }
        HostValue::Record(fields) => {
            let object = ctx.try_new_object()?;
            for (name, value) in fields {
                let value = to_js_value(ctx, state, value)?;
                ctx.define_data_value(&object, name, value, PropFlags::C_W_E)?;
            }
            Value::Object(object)
        }
        HostValue::JavaScriptValue(v) => v
            .Implementation::<Value>()
            .cloned()
            .ok_or_else(|| ctx.type_error("Value belongs to another engine"))?,
        HostValue::JavaScriptFunction(v) => Value::Object(
            v.Implementation::<JsObject>()
                .cloned()
                .ok_or_else(|| ctx.type_error("Function belongs to another engine"))?,
        ),
        HostValue::Method(m) => {
            // Window and realm-singleton operations keep one function per
            // context (V8PerContextData::FunctionTemplate cache), so a global
            // read such as requestAnimationFrame does not allocate a function.
            let cacheable = host_namespaces::IsGlobalObject(state, m.receiver);
            let cached = cacheable
                .then(|| {
                    state
                        .borrow()
                        .methods
                        .get(&m.receiver)
                        .and_then(|names| names.get(&m.name))
                        .cloned()
                })
                .flatten();
            if let Some(cached) = cached {
                cached
            } else {
                // A bound host method retains its receiver through engine-marked
                // captures, even if the caller stores the method separately.
                let capture = state
                    .borrow()
                    .wrappers
                    .get(&m.receiver)
                    .and_then(|wrapper| wrapper.object.get());
                let function = Value::Object(ctx.new_host_function(
                    HostFunction {
                        state: state.clone(),
                        action: Action::Method(m.clone()),
                    },
                    capture
                        .map(|object| vec![Value::Object(object)])
                        .unwrap_or_default(),
                    &m.name,
                    0,
                ));
                if cacheable {
                    let mut state = state.borrow_mut();
                    let State { methods, host_graph, .. } = &mut *state;
                    methods
                        .entry(m.receiver)
                        .or_insert_with(|| HashMap::new_in(host_graph.owner.clone()))
                        .insert(m.name.clone(), function.clone());
                }
                function
            }
        }
        HostValue::Object(o) if o.id == 0 => state.borrow().global.clone(),
        HostValue::Object(o) => {
            let existing = state
                .borrow()
                .wrappers
                .get(&o.id)
                .and_then(|w| w.object.get());
            if let Some(object) = existing {
                install_prototype(ctx, state, o.id)?;
                return Ok(Value::Object(object));
            }
            let managed = state.borrow().host_graph.Manages(o.id);
            // A host cell is already an ordinary traced object. Surface it
            // directly as the wrapper target instead of creating a second
            // object and a cycle for every Node (DOMDataStore inline storage).
            let mut cells = Vec::new();
            let cell = if managed {
                state.borrow_mut().host_graph.Cell(ctx, o.id, &mut cells)?
            } else {
                ctx.new_object()
            };
            let host = host_namespaces::ObjectHost(state, o.id);
            let indexed = host.borrow().IndexedAndNamedProperties(o.id);
            let ordinary = indexed.is_some() || host.borrow().UsesOrdinaryProperties(o.id);
            let html_dda = !ordinary && host.borrow().IsHTMLDDA(o.id);
            let target = if let Some(config) = indexed {
                ctx.new_named_properties_object(
                    None,
                    &Value::Object(cell.clone()),
                    Rc::new(HostNamedProperties {
                        indexed: Some(config),
                        state: Rc::downgrade(state),
                        holder: o.id,
                        getter: config.getter.into(),
                        setter: String::new(),
                        query: config.query.into(),
                        setter_conversion: HostNamedSetterConversion::Any,
                        deleter: String::new(),
                        enumerator: config.enumerator.into(),
                    }),
                )?
            } else if html_dda {
                // HTMLAllCollection::item (html_all_collection.cc:44-61)
                // is also the legacy caller. Trace the original host cell
                // from the callable, and the public wrapper from that cell.
                let callable = ctx.new_host_function(
                    HostFunction {
                        state: state.clone(),
                        action: Action::Method(HostMethodRef { receiver: o.id, name: "item".into() }),
                    },
                    vec![Value::Object(cell.clone())],
                    "",
                    0,
                );
                ctx.prepare_html_dda(&callable, &cell)?;
                callable
            } else {
                cell.clone()
            };
            let object = if ordinary {
                // Ordinary host wrappers resolve installed/author descriptors
                // directly in the engine, as Blink's V8 instance templates do.
                // Identity and the host interface brand remain in the same
                // realm-local registry; neither depends on the prototype.
                target.clone()
            } else {
                let handler = ctx.new_object();
                for (name, action, length) in [
                    ("get", Action::Get(o.id), 3),
                    ("set", Action::Set(o.id), 4),
                    ("has", Action::Has(o.id), 2),
                ] {
                    let callback = function(ctx, state, action, name, length);
                    ctx.define_value(&handler, name, callback, PropFlags::C_W_E);
                }
                let wrapper = ctx.new_proxy(target.clone(), handler)?;
                if html_dda {
                    ctx.mark_html_dda(&wrapper);
                }
                wrapper
            };
            {
                let mut state = state.borrow_mut();
                if let Some(old) = state.wrappers.remove(&o.id) {
                    state
                        .namespaces
                        .RemoveWrapperIdentity(old.object.identity());
                    state.wrapper_ids.remove(&old.object.identity());
                }
                state.wrapper_ids.insert(object.identity(), o.id);
                state.wrappers.insert(
                    o.id,
                    Wrapper {
                        target: if managed {
                            WrapperSlot::Weak(WeakObject::new(&target))
                        } else {
                            WrapperSlot::Strong(target.clone())
                        },
                        object: if managed {
                            WrapperSlot::Weak(WeakObject::new(&object))
                        } else {
                            WrapperSlot::Strong(object.clone())
                        },
                        prototype_installed: false,
                    },
                );
            }
            host_namespaces::RegisterWrapper(state, &object, o.id);
            if managed {
                let attached = host_graph::AttachWrapper(ctx, &object, &cell);
                if let Err(error) = attached {
                    let mut state = state.borrow_mut();
                    if let Some(old) = state.wrappers.remove(&o.id) {
                        state
                            .namespaces
                            .RemoveWrapperIdentity(old.object.identity());
                        state.wrapper_ids.remove(&old.object.identity());
                    }
                    return Err(error);
                }
            }
            install_prototype(ctx, state, o.id)?;
            Value::Object(object)
        }
    };
    ctx.validate_value(&value)?;
    Ok(value)
}

struct Loader {
    host: Option<Rc<dyn JavaScriptModuleResolver>>,
    sources: HashMap<String, memory_allocator::AllocatedString>,
    source_allocator: memory_allocator::MemoryAllocator,
    resolutions: HashMap<(String, String), String>,
    compiled: HashMap<String, Value>,
}
impl Loader {
    fn new(host: Option<Rc<dyn JavaScriptModuleResolver>>, ctx: &Context) -> Self {
        Self {
            host,
            sources: HashMap::new(),
            source_allocator: ctx.module_source_allocator().clone(),
            resolutions: HashMap::new(),
            compiled: HashMap::new(),
        }
    }

    fn retain(&mut self, source: JavaScriptModuleSource) -> Result<String, String> {
        if let Some(module) = source.module {
            let value = module
                .Implementation::<Value>()
                .cloned()
                .ok_or_else(|| "Module belongs to another engine".to_owned())?;
            self.compiled.insert(source.url.clone(), value);
        }
        self.sources.insert(
            source.url.clone(),
            memory_allocator::AllocatedString::new_in(source.source, &self.source_allocator),
        );
        Ok(source.url)
    }
}

impl ModuleLoader for Loader {
    fn resolve(&mut self, base: &str, specifier: &str) -> Result<String, String> {
        let key = (base.to_owned(), specifier.to_owned());
        if let Some(url) = self.resolutions.get(&key) {
            return Ok(url.clone());
        }
        let source = self
            .host
            .as_ref()
            .ok_or_else(|| format!("Unresolved module import: {specifier}"))?
            .ResolveModule(specifier, base)
            .map_err(|e| format!("Failed to load module {specifier} from {base}: {e}"))?
            .ok_or_else(|| format!("Unresolved module import: {specifier} from {base}"))?;
        let url = self.retain(source)?;
        self.resolutions.insert(key, url.clone());
        Ok(url)
    }
    fn load(&mut self, specifier: &str) -> Result<String, String> {
        self.sources
            .get(specifier)
            .map(|source| source.to_string())
            .ok_or_else(|| format!("Unresolved module import: {specifier}"))
    }
    fn compiled(&self, specifier: &str) -> Option<Value> {
        self.compiled.get(specifier).cloned()
    }
    fn request_dynamic(&mut self, base: &str, specifier: &str) -> Result<Option<String>, String> {
        self.host
            .as_ref()
            .ok_or_else(|| format!("Unresolved dynamic module import: {specifier}"))?
            .RequestDynamicModule(specifier, base)
            .map_err(|error| error.to_string())
    }
    fn poll_dynamic(&mut self, url: &str) -> Result<Option<()>, String> {
        let Some(source) = self
            .host
            .as_ref()
            .ok_or_else(|| "No dynamic module resolver".to_owned())?
            .PollDynamicModule(url)
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        self.retain(source)?;
        Ok(Some(()))
    }
}

fn create_realm(
    mut context: Context,
    host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    realms: &Rc<RefCell<Vec<JavaScriptRealm>>>,
    shared_hooks: Option<Rc<Hooks>>,
    environment: Rc<QuickJsEnvironment>,
) -> JavaScriptRealm {
    let profiling = browser_tracing::profile_input();
    let realm_started = profiling.then(std::time::Instant::now);
    if let Some(start) = realm_started {
        eprintln!(
            "javascript-realm-profile phase=context ms={:.3}",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    let services_started = profiling.then(std::time::Instant::now);
    host.borrow_mut()
        .BindTaskAttributionTracker(context.task_attribution_tracker());
    let hooks = shared_hooks.unwrap_or_else(|| {
        Rc::new(Hooks {
            task_tracker: Some(context.task_attribution_tracker()),
            // Construct with the agent's services. A default Hooks would
            // instantiate a second set of locale providers for every realm.
            environment,
            wrappers: Rc::new(RefCell::new(HashMap::new_in(
                context.host_graph_allocator().clone(),
            ))),
            script_tool_invocation: Default::default(),
            checkpoint_running: Default::default(),
            checkpoint_suppression: Default::default(),
            rejections: Default::default(),
            exceptions: Default::default(),
            host_call_depth: Default::default(),
        })
    });
    context.set_rejection_tracker(Some(Box::new(Tracker(hooks.clone()))));
    // QuickJS already supplies the ECMA-262 locale methods. Only replace
    // them when the embedder has supplied the optional ECMA-402 services.
    if let Some(provider) = &hooks.environment.intl.provider {
        intl::install(&mut context, hooks.environment.intl.default_time_zone.as_ref(), provider.clone())
            .expect("Intl installation");
    }
    console::install(&mut context, hooks.environment.console.as_ref()).expect("console installation");
    regexp::install(&mut context).expect("RegExp legacy state installation");
    array_from_async::install(&mut context).expect("Array.fromAsync installation");
    if let Some(wasm) = &hooks.environment.wasm {
        wasm.install(&mut context);
    }
    if let Some(start) = services_started {
        eprintln!(
            "javascript-realm-profile phase=services ms={:.3}",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    let bindings_started = profiling.then(std::time::Instant::now);
    let reflect = context.global_value("Reflect");
    let get_key = PropKey::from_string(&context.intern("get"));
    let set_key = PropKey::from_string(&context.intern("set"));
    let reflect_get = context
        .get_property(&reflect, &get_key)
        .expect("Reflect.get");
    let reflect_set = context
        .get_property(&reflect, &set_key)
        .expect("Reflect.set");
    let global = context.global();
    let serializer = host.borrow().ScriptValueSerializerDelegate();
    let state = Rc::new(RefCell::new(State {
        host: host.clone(),
        realms: Rc::downgrade(realms),
        agent_identity: context.AgentIdentity(),
        native_properties: None,
        document_object: host.borrow().DocumentHostObjectId(),
        document_owner: None,
        object_host: None,
        global_host: host.clone(),
        serializer: serializer.clone(),
        global_serializer: serializer,
        clone_hooks: Default::default(),
        namespaces: Rc::new(host_namespaces::NamespaceRegistry::WithWrappers(
            hooks.wrappers.clone(),
            context.host_graph_allocator(),
        )),
        global: Value::Object(global.clone()),
        wrappers: HashMap::new_in(context.host_graph_allocator().clone()),
        host_graph: HostGraph::new(host.borrow().ObjectTraceSource(), context.host_graph_allocator()),
        wrapper_ids: HashMap::new_in(context.host_graph_allocator().clone()),
        fallbacks: HashMap::new_in(context.host_graph_allocator().clone()),
        methods: HashMap::new_in(context.host_graph_allocator().clone()),
        same_object_attributes: HashMap::new_in(context.host_graph_allocator().clone()),
        reflect_get,
        reflect_set,
        hooks,
        realm: context.Downgrade(),
    }));
    // UniversalGlobalScope::queueMicrotask calls InvokeAndReportException.
    // Promise rejections have a separate tracker and are not failed jobs.
    let weak_state = Rc::downgrade(&state);
    context.set_job_exception_handler(Rc::new(move |context, thrown| {
        let Some(state) = weak_state.upgrade() else { return false };
        let value = HostValue::JavaScriptValue(JavaScriptValue::new_traced(thrown.clone()));
        HostRuntime { context, state: &state }.DispatchException(&value, None)
    }));
    host_namespaces::Initialize(&state);
    let names = host.borrow().GlobalNames();
    for name in names {
        // A native number operation (Performance::now) is one plain native
        // function, called with no host dispatch or graph synchronization.
        let native = host.borrow().GlobalNativeNumberOperation(&name);
        if let Some((operation, native)) = native {
            let function = context.new_host_function(
                NativeNumberOperation { callback: native },
                Vec::new(),
                operation,
                0,
            );
            let key = PropKey::from_string(&context.intern(&name));
            context.define_own(
                &global,
                key,
                Property::data(Value::Object(function), PropFlags::C_W_E),
            );
            continue;
        }
        let answer = host.borrow_mut().Invoke(&HostCall {
            receiver: 0,
            operation: HostOperation::kGet,
            member: &name,
            symbol: HostSymbol::kNone,
            arguments: &[],
            binding: None,
        });
        host_namespaces::RecordGlobalResult(&state, &answer.value);
        // A fixed [Global] operation is the per-context function itself,
        // held as a writable data property (WebIDL "regular operations" on
        // the global object), so each read is an ordinary property load.
        let operation = answer.exception.is_none()
            && matches!(&answer.value, HostValue::Method(method)
                if method.receiver == 0 && method.name == name)
            && host.borrow().IsGlobalOperation(&name);
        if operation {
            if let Ok(function) = to_js(&mut context, &state, &answer.value) {
                let key = PropKey::from_string(&context.intern(&name));
                context.define_own(&global, key, Property::data(function, PropFlags::C_W_E));
                continue;
            }
        }
        // LocalWindowProxy::UpdateDocumentProperty (local_window_proxy.cc:
        // 450-464) wraps the current Document after setting up the context.
        // Converting it here, before the Node bindings exist, would pin a
        // pre-bootstrap proxy as the fallback even after document replacement.
        // The host's document getter always supplies the current wrapper.
        let document = matches!(&answer.value, HostValue::Object(object)
            if state.borrow().document_object == Some(object.id));
        if !document && answer.exception.is_none() {
            if let Ok(value) = to_js(&mut context, &state, &answer.value) {
                state.borrow_mut().fallbacks.insert(name.clone(), value);
            }
        }
        let getter = function(
            &mut context,
            &state,
            Action::GlobalGet(name.clone()),
            &format!("get {name}"),
            0,
        );
        let setter = function(
            &mut context,
            &state,
            Action::GlobalSet(name.clone()),
            &format!("set {name}"),
            1,
        );
        let key = PropKey::from_string(&context.intern(&name));
        context.define_own(
            &global,
            key,
            Property::accessor(
                Some(getter),
                Some(setter),
                PropFlags::CONFIGURABLE.union(PropFlags::ENUMERABLE),
            ),
        );
    }
    // A Window global's indexed property interceptor (V8Window's
    // IndexedPropertyHandlerConfiguration: DOMWindow::AnonymousIndexedGetter,
    // `GLOBAL_INDEXED_GETTER`).
    if host.borrow().IsWindowHost() {
        context.set_global_indexed_interceptor(Rc::new(HostGlobalIndexedProperties {
            state: Rc::downgrade(&state),
        }));
    }
    // The generated bootstrap's installation entry points: native realm
    // functions over the global host's InstallInterfacePrototype /
    // RegisterBindingFunction (`BindingRegistration`).
    for (name, function) in [("__idlInstall", false), ("__idlRegister", true)] {
        let registration = context.new_host_function(
            BindingRegistration {
                namespaces: Rc::downgrade(&state.borrow().namespaces),
                host: Rc::downgrade(&host),
                function,
            },
            Vec::new(),
            name,
            2,
        );
        let key = PropKey::from_string(&context.intern(name));
        context.define_own(
            &global,
            key,
            Property::data(Value::Object(registration), PropFlags::C_W_E),
        );
    }
    // `__idlMember(interface, member, kind)`: the generated bootstrap's
    // per-member native functions (`BindingMemberFunction`).
    {
        let factory = context.new_host_function(
            BindingMemberFunction {
                state: Rc::downgrade(&state),
            },
            Vec::new(),
            "__idlMember",
            3,
        );
        let key = PropKey::from_string(&context.intern("__idlMember"));
        context.define_own(
            &global,
            key,
            Property::data(Value::Object(factory), PropFlags::C_W_E),
        );
    }
    // `__structuredCloneHooks(write, read, tags, ...prototypes)`: the
    // serialization hooks of the platform objects a bootstrap implements
    // in script (`ScriptCloneHook`); the bootstrap removes the function.
    {
        let registration = context.new_host_function(
            CloneHookRegistration {
                state: Rc::downgrade(&state),
            },
            Vec::new(),
            "__structuredCloneHooks",
            3,
        );
        let key = PropKey::from_string(&context.intern("__structuredCloneHooks"));
        context.define_own(
            &global,
            key,
            Property::data(Value::Object(registration), PropFlags::C_W_E),
        );
    }
    if let Some(start) = bindings_started {
        eprintln!(
            "javascript-realm-profile phase=host-bindings ms={:.3}",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    // End the non-interruptible setup in Context::in_agent before any
    // script can execute, also restoring the parent agent's handler.
    context.enable_termination();
    context.defer_cycle_collection();
    let native_microtasks = native_microtasks::NativeMicrotasks::new(&context, &state);
    let data = Rc::new(RealmRuntimeData {
        context: context.Downgrade(),
        state: Rc::downgrade(&state),
    });
    let realm =
        JavaScriptRealm::WithNativeMicrotasks(QuickJsRealm { context, state }, native_microtasks)
            .WithHostRuntimeData(data);
    realms.borrow_mut().push(realm.clone());
    realm
}

impl JavaScriptRuntime for QuickJsJavaScriptRuntime {
    fn SetScriptExecutionPaused(
        &mut self,
        realm: &JavaScriptRealm,
        paused: bool,
    ) -> Result<(), JavaScriptException> {
        if !self.realms.borrow().contains(realm) {
            return Err(JavaScriptException {
                message: "foreign runtime realm".into(),
                ..Default::default()
            });
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|realm| {
                realm.context.callback_context().SetPaused(paused)
            })
            .ok_or_else(|| JavaScriptException {
                message: "callback context was destroyed".into(),
                ..Default::default()
            })
    }
    fn SelectDocumentHostObjectNamespace(
        &mut self,
        realm: &JavaScriptRealm,
        namespace: &JavaScriptHostObjectNamespace,
    ) {
        assert!(self.realms.borrow().contains(realm), "same runtime realm");
        realm
            .WithImplementation::<QuickJsRealm, _>(|realm| {
                host_namespaces::SelectDocument(&realm.state, namespace);
            })
            .expect("QuickJS realm");
    }
    fn CreateHostObjectNamespace(
        &mut self,
        realm: &JavaScriptRealm,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
        initial: bool,
    ) -> Result<JavaScriptHostObjectNamespace, JavaScriptException> {
        if !self.realms.borrow().contains(realm) {
            return Err(JavaScriptException {
                message: "foreign realm host namespace".into(),
                ..Default::default()
            });
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|realm| {
                host.borrow_mut().BindTaskAttributionTracker(
                    realm
                        .state
                        .borrow()
                        .hooks
                        .task_tracker
                        .clone()
                        .expect("real VM task attribution tracker"),
                );
                host_namespaces::Create(&realm.state, host, initial)
            })
            .expect("QuickJS realm identity validated")
    }
    fn WithHostRuntime(
        &mut self,
        realm: &JavaScriptRealm,
        run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> Result<(), JavaScriptException> {
        if !self.realms.borrow().contains(realm) {
            return Err(JavaScriptException {
                message: "realm belongs to another runtime".into(),
                ..JavaScriptException::default()
            });
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let mut runtime = HostRuntime {
                    context: &mut r.context,
                    state: &r.state,
                };
                run(&mut runtime);
            })
            .ok_or_else(|| JavaScriptException {
                message: "invalid QuickJS realm".into(),
                ..JavaScriptException::default()
            })
    }

    fn GarbageCollectionRequested(&self) -> bool {
        self.realms.borrow().iter().any(|realm| {
            realm
                .WithImplementation::<QuickJsRealm, _>(|realm| {
                    realm.context.cycle_collection_requested()
                })
                .unwrap_or(false)
        })
    }

    fn CollectGarbage(&mut self) {
        self.for_each_agent_heap(Context::collect_cycles);
    }

    fn MemoryDiagnostics(&self, realm: &JavaScriptRealm) -> Option<JavaScriptMemoryDiagnostics> {
        realm.WithImplementation::<QuickJsRealm, _>(|realm| {
            let usage = realm.context.memory_usage();
            let state = realm.state.borrow();
            JavaScriptMemoryDiagnostics {
                malloc_bytes: usage.malloc_size,
                used_bytes: usage.memory_used_size,
                objects: usage.obj_count,
                strings: usage.str_count,
                string_bytes: usage.str_size,
                atoms: usage.atom_count,
                properties: usage.prop_count,
                property_bytes: usage.prop_size,
                shapes: usage.shape_count,
                function_bytes: usage.js_func_size,
                code_bytes: usage.js_func_code_size,
                array_elements: usage.fast_array_elements,
                binary_bytes: usage.binary_object_size,
                host_wrappers: state.wrappers.len(),
                host_identities: state.wrapper_ids.len(),
                host_fallbacks: state.fallbacks.len(),
            }
        })
    }
    fn CreateRealm(&mut self, host: Rc<RefCell<dyn JavaScriptHostBindings>>) -> JavaScriptRealm {
        create_realm(
            Context::with_agent_options(
                self.stack_budget,
                self.memory_allocator.child("QuickJS"),
                self.termination.clone(),
            ),
            host,
            &self.realms,
            None,
            self.environment.clone(),
        )
    }

    fn PrepareClassicScript(&mut self, realm: &JavaScriptRealm, source: &str, name: &str) -> bool {
        self.prepare_classic_script(realm, source, name, false, || Arc::new(source.to_owned()))
    }
    fn PrepareSharedClassicScript(
        &mut self,
        realm: &JavaScriptRealm,
        source: &Arc<String>,
        name: &str,
    ) -> bool {
        self.prepare_classic_script(realm, source, name, false, || source.clone())
    }
    fn PreloadClassicScript(&mut self, realm: &JavaScriptRealm, source: &Arc<String>, name: &str) {
        self.prepare_classic_script(realm, source, name, true, || source.clone());
    }
    fn ClearUnusedClassicPreloads(&mut self, realm: &JavaScriptRealm) {
        self.prepared_classic_scripts
            .retain(|job| !job.preload_only || &job.realm != realm);
    }
    fn Evaluate(&mut self, realm: &JavaScriptRealm, source: &str, name: &str) -> JavaScriptResult {
        let mut trace = browser_tracing::timeline::evaluate(name);
        trace.set("source_bytes", source.len() as f64);
        if !self.realms.borrow().contains(realm) {
            return JavaScriptResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "realm belongs to another runtime",
                "",
                0,
                0,
            );
        }
        let prepared = self
            .prepared_classic_scripts
            .iter()
            .position(|job| !job.preload_only && job.matches(realm, source, name))
            .map(|index| self.prepared_classic_scripts.swap_remove(index));
        let compiled = prepared.and_then(|job| job.outcome);
        trace.set(
            "background_compiled",
            matches!(&compiled, Some(module_worker::Outcome::Compiled { .. })) as u8 as f64,
        );
        let boundary = bridge_profile::Measurement::start();
        let answer = realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let _host_roots = match SynchronizeHostGraph(&mut r.context, &r.state) {
                    Ok(roots) => roots,
                    Err(error) => return result(&mut r.context, Err(error), name),
                };
                let value = if let Some(module_worker::Outcome::Compiled {
                    bytes,
                    metadata,
                    cached,
                }) = compiled
                {
                    let mut hydrate = browser_tracing::span("javascript", "ClassicScriptHydrate");
                    hydrate.set("bytecode_bytes", bytes.len() as f64);
                    hydrate.set("from_code_cache", cached.is_some() as u8 as f64);
                    let script = r.context.hydrate_classic_script(&bytes, &metadata);
                    drop(hydrate);
                    match script {
                        Ok(script) => r.context.evaluate_classic_script(&script),
                        // Hydration executes no page code. Preserve the owner
                        // compiler's error semantics when importing fails;
                        // a cached entry the engine rejects is dropped.
                        Err(_) => {
                            if let Some(cached) = &cached {
                                cached.Reject();
                            }
                            r.context.eval_named(source, SourceType::Script, name)
                        }
                    }
                } else {
                    r.context.eval_named(source, SourceType::Script, name)
                };
                result(&mut r.context, value, name)
            })
            .expect("invalid QuickJS realm");
        bridge_profile::Measurement::finish(boundary, &mut trace);
        answer
    }

    fn EvaluateBootstrap(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        name: &str,
    ) -> JavaScriptResult {
        let mut trace = browser_tracing::span("javascript", "BootstrapEvaluate");
        trace.set("source_bytes", source.len() as f64);
        if !self.realms.borrow().contains(realm) {
            return JavaScriptResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "realm belongs to another runtime",
                "",
                0,
                0,
            );
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let _host_roots = match SynchronizeHostGraph(&mut r.context, &r.state) {
                    Ok(roots) => roots,
                    Err(error) => return result(&mut r.context, Err(error), name),
                };
                let value = r.context.eval_bootstrap_named(source, name);
                result(&mut r.context, value, name)
            })
            .expect("invalid QuickJS realm")
    }

    fn SupportsModules(&self) -> bool {
        true
    }
    fn CompileModule(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        name: &str,
    ) -> Result<JavaScriptModuleCompilation, JavaScriptException> {
        if !self.realms.borrow().contains(realm) {
            return Err(JavaScriptResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "realm belongs to another runtime",
                "",
                0,
                0,
            )
            .exception
            .unwrap());
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let ctx = &mut r.context;
                let compiled = ctx
                    .compile_module_unregistered(name, source)
                    .and_then(|module| {
                        ctx.module_requests(&module)
                            .map(|requests| JavaScriptModuleCompilation {
                                module: JavaScriptValue::new_traced(module),
                                requests,
                            })
                    });
                compiled.map_err(|error| result(ctx, Err(error), name).exception.unwrap())
            })
            .expect("invalid QuickJS realm")
    }
    fn BeginCompileModule(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        name: &str,
        location: ScriptSourceLocationType,
    ) -> Option<JavaScriptModuleCompilationJob> {
        if !self.realms.borrow().contains(realm)
            || self.module_worker_unavailable
            || self.compilation_executor.is_none()
        {
            return None;
        }
        if self.module_worker.is_none() {
            let mut worker = module_worker::Worker::with_executor(
                self.compilation_executor.as_ref().unwrap().clone(),
                self.memory_allocator.child("ScriptCompiler"),
            );
            worker.set_wake(self.module_compilation_wake.clone());
            self.module_worker = Some(worker);
        }
        // Inline module scripts never take part in the code cache.
        let code_cache = match location {
            ScriptSourceLocationType::kExternalFile => {
                module_worker::CodeCacheSource::ForScript(self.code_cache.as_ref(), name)
            }
            ScriptSourceLocationType::kInline => None,
        };
        let worker = self.module_worker.as_ref().unwrap().begin(
            source,
            name,
            self.stack_budget,
            code_cache,
        );
        Some(JavaScriptModuleCompilationJob::new(
            QuickJsModuleCompilationJob {
                realm: realm.clone(),
                worker,
                completed: false,
            },
        ))
    }
    fn PollCompileModule(
        &mut self,
        realm: &JavaScriptRealm,
        job: &mut JavaScriptModuleCompilationJob,
    ) -> JavaScriptModuleCompilationPoll {
        let failure = |message: &str| {
            JavaScriptModuleCompilationPoll::Ready(Err(JavaScriptResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                message,
                "",
                0,
                0,
            )
            .exception
            .unwrap()))
        };
        if !self.realms.borrow().contains(realm) {
            return failure("realm belongs to another runtime");
        }
        let Some(job) = job.ImplementationMut::<QuickJsModuleCompilationJob>() else {
            return failure("module compilation job belongs to another engine");
        };
        if &job.realm != realm {
            return failure("module compilation job belongs to another realm");
        }
        if job.completed {
            return failure("module compilation job was already consumed");
        }
        let Some(outcome) = job.worker.poll() else {
            return JavaScriptModuleCompilationPoll::Pending;
        };
        job.completed = true;
        let compiled = match outcome {
            module_worker::Outcome::MainFallback => {
                // Error formatting observes this realm's Error prototype and
                // getters. A worker error must run the original owner path.
                self.CompileModule(realm, &job.worker.source, &job.worker.name)
            }
            module_worker::Outcome::Compiled {
                bytes,
                metadata,
                cached,
            } => {
                let mut hydrate = browser_tracing::span("javascript", "ModuleScriptHydrate");
                hydrate.set("bytecode_bytes", bytes.len() as f64);
                hydrate.set("from_code_cache", cached.is_some() as u8 as f64);
                let hydrated = realm
                    .WithImplementation::<QuickJsRealm, _>(|r| {
                        let ctx = &mut r.context;
                        let compiled = ctx
                            .hydrate_module_unregistered(&job.worker.name, &bytes, &metadata)
                            .and_then(|module| {
                                ctx.module_requests(&module).map(|requests| {
                                    JavaScriptModuleCompilation {
                                        module: JavaScriptValue::new_traced(module),
                                        requests,
                                    }
                                })
                            });
                        compiled.map_err(|error| {
                            result(ctx, Err(error), &job.worker.name).exception.unwrap()
                        })
                    })
                    .expect("invalid QuickJS realm");
                drop(hydrate);
                match (hydrated, cached) {
                    // A cached entry the engine rejects is dropped, and the
                    // module compiles on the owner as a worker failure does.
                    (Err(_), Some(cached)) => {
                        cached.Reject();
                        self.CompileModule(realm, &job.worker.source, &job.worker.name)
                    }
                    (hydrated, _) => hydrated,
                }
            }
        };
        JavaScriptModuleCompilationPoll::Ready(compiled)
    }
    fn SetTerminationSignal(&mut self, signal: Arc<std::sync::atomic::AtomicBool>) {
        self.termination = Some(signal);
    }
    fn SetCompilationExecutor(&mut self, executor: Option<std::sync::Arc<dyn executor::Executor>>) {
        assert!(
            self.module_worker.is_none(),
            "configure compilation before submitting work"
        );
        self.compilation_executor = executor;
    }
    fn SetCodeCacheHost(
        &mut self,
        host: Option<std::sync::Arc<dyn crate::code_cache::CodeCacheHost>>,
    ) {
        self.code_cache = host;
    }
    fn SetModuleCompilationWake(&mut self, wake: Option<JavaScriptModuleCompilationWake>) {
        self.module_compilation_wake = wake.clone();
        if let Some(worker) = &mut self.module_worker {
            worker.set_wake(wake);
        }
    }
    fn EnsureModuleResolver(
        &mut self,
        realm: &JavaScriptRealm,
        resolver: Rc<dyn JavaScriptModuleResolver>,
    ) {
        if !self.realms.borrow().contains(realm) {
            return;
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let loader = Loader::new(Some(resolver), &r.context);
                r.context.ensure_module_loader(|| Box::new(loader))
            })
            .expect("invalid QuickJS realm")
    }
    fn EvaluateCompiledModule(
        &mut self,
        realm: &JavaScriptRealm,
        module: &JavaScriptValue,
        name: &str,
        resolver: Option<Rc<dyn JavaScriptModuleResolver>>,
    ) -> JavaScriptResult {
        let _trace = browser_tracing::timeline::evaluate(name);
        if !self.realms.borrow().contains(realm) {
            return JavaScriptResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "realm belongs to another runtime",
                "",
                0,
                0,
            );
        }
        let Some(module) = module.Implementation::<Value>().cloned() else {
            return JavaScriptResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "Module belongs to another engine",
                name,
                0,
                0,
            );
        };
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let _host_roots = match SynchronizeHostGraph(&mut r.context, &r.state) {
                    Ok(roots) => roots,
                    Err(error) => return result(&mut r.context, Err(error), name),
                };
                let ctx = &mut r.context;
                let value = ctx.with_module_loader(
                    Box::new(Loader::new(resolver, ctx)),
                    |ctx| {
                        let prepared = ctx.prepare_module_graph(name, &module)?;
                        ctx.resolve_module(&module)?;
                        let value = ctx.evaluate_module(&module)?;
                        ctx.mark_module_graph_prepared(prepared);
                        Ok(value)
                    },
                );
                result(ctx, value, name)
            })
            .expect("invalid QuickJS realm")
    }
    fn EvaluateModule(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        name: &str,
        loader: Option<Rc<dyn JavaScriptModuleResolver>>,
    ) -> JavaScriptResult {
        let mut trace = browser_tracing::timeline::evaluate(name);
        trace.set("source_bytes", source.len() as f64);
        if !self.realms.borrow().contains(realm) {
            return JavaScriptResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "realm belongs to another runtime",
                "",
                0,
                0,
            );
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let _host_roots = match SynchronizeHostGraph(&mut r.context, &r.state) {
                    Ok(roots) => roots,
                    Err(error) => return result(&mut r.context, Err(error), name),
                };
                let ctx = &mut r.context;
                let loader = Loader::new(loader, ctx);
                let value = ctx.with_module_loader(Box::new(loader), |ctx| {
                    let module = match ctx.lookup_module(name) {
                        Some(module) => module,
                        None => ctx.compile_module(name, source)?,
                    };
                    let prepared = ctx.prepare_module_graph(name, &module)?;
                    ctx.resolve_module(&module)?;
                    let value = ctx.evaluate_module(&module)?;
                    ctx.mark_module_graph_prepared(prepared);
                    Ok(value)
                });
                result(ctx, value, name)
            })
            .expect("invalid QuickJS realm")
    }

    fn Call(
        &mut self,
        realm: &JavaScriptRealm,
        callback: &JavaScriptFunction,
        receiver: &HostValue,
        args: &[HostValue],
    ) -> JavaScriptResult {
        if !self.realms.borrow().contains(realm) {
            return JavaScriptResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "value is not callable in this realm",
                "",
                0,
                0,
            );
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                call(&mut r.context, &r.state, callback, receiver, args)
            })
            .expect("invalid QuickJS realm")
    }
    fn Clone(&mut self, realm: &JavaScriptRealm, value: &HostValue) -> HostResult {
        if !self.realms.borrow().contains(realm) {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Invalid realm");
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| clone_value(&mut r.context, &r.state, value))
            .expect("invalid QuickJS realm")
    }
    fn EnqueueMicrotask(
        &mut self,
        realm: &JavaScriptRealm,
        callback: &JavaScriptFunction,
    ) -> HostResult {
        if !self.realms.borrow().contains(realm) {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "Invalid microtask callback",
            );
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| enqueue(&mut r.context, callback))
            .expect("invalid QuickJS realm")
    }
    fn PerformMicrotaskCheckpoint(&mut self) {
        // MicrotaskQueue::PerformCheckpoint returns at once for an empty
        // queue (the common case after each frame callback). Ask each realm
        // without copying the registry or running any job; checkpoint()
        // repeats the exact per-realm test below.
        let pending = self.realms.borrow().iter().any(|realm| {
            realm
                .WithImplementation::<QuickJsRealm, _>(|r| r.context.has_pending_jobs())
                .unwrap_or(true)
        });
        if !pending {
            return;
        }
        // A microtask can synchronously initialize a newly inserted frame.
        // Keep the registry unborrowed while its existing Agent queue runs.
        let realms = self.realms.borrow().clone();
        for realm in &realms {
            realm
                .WithImplementation::<QuickJsRealm, _>(|r| checkpoint(&mut r.context, &r.state))
                .expect("invalid QuickJS realm");
        }
    }
    fn TakePendingExceptions(&mut self, realm: &JavaScriptRealm) -> Vec<JavaScriptException> {
        if !self.realms.borrow().contains(realm) {
            return Vec::new();
        }
        realm
            .WithImplementation::<QuickJsRealm, _>(|r| take_exceptions(&mut r.context, &r.state))
            .unwrap_or_default()
    }
}

fn call(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    callback: &JavaScriptFunction,
    receiver: &HostValue,
    arguments: &[HostValue],
) -> JavaScriptResult {
    // Browser task owners enclose this callback and its later checkpoint in
    // their own task span. Reentrant event/observer calls remain nested here.
    use browser_tracing::timeline;
    let mut trace = timeline::span(timeline::TIMELINE, "FunctionCall", &|| {
        let mut data = timeline::frame().data();
        if let Some(f) = callback.Implementation::<JsObject>().and_then(JsObject::trace_location) {
            data["functionName"] = f.function_name.into();
            data["url"] = f.url.into();
            data["scriptId"] = f.script_id.to_string().into();
            data["lineNumber"] = f.line.into();
            data["columnNumber"] = f.column.into();
        }
        timeline::json!({"data": data})
    });
    trace.set("argc", arguments.len() as f64);
    let boundary = bridge_profile::Measurement::start();
    let value = (|| {
        // V8 InvokeFunction's entry work (graph sync, receiver/argument
        // conversion) and the script body are attributed separately.
        let prologue = browser_tracing::span("javascript", "Callback.Prologue");
        let _host_roots = SynchronizeHostGraph(ctx, state)?;
        let function = callback
            .Implementation::<JsObject>()
            .ok_or_else(|| ctx.type_error("Invalid callback"))?;
        // Pin the host receiver before argument allocation can collect a
        // just-popped host reaction/event task's former root.
        let receiver = to_js_value(ctx, state, receiver)?;
        let mut inline_args: [Value; 2] = [Value::Undefined, Value::Undefined];
        let heap_args: Vec<Value>;
        let args: &[Value] = if arguments.len() <= inline_args.len() {
            for (slot, value) in inline_args.iter_mut().zip(arguments) {
                *slot = to_js_value(ctx, state, value)?;
            }
            &inline_args[..arguments.len()]
        } else {
            heap_args = arguments
                .iter()
                .map(|v| to_js_value(ctx, state, v))
                .collect::<JsResult<Vec<_>>>()?;
            &heap_args
        };
        drop(prologue);
        ctx.call(Value::Object(function.clone()), receiver, args)
    })();
    trace.set("failed", u8::from(value.is_err()) as f64);
    bridge_profile::Measurement::finish(boundary, &mut trace);
    result(ctx, value, "")
}

fn serialization_error(error: adapter::CloneFailure) -> crate::JavaScriptSerializationError {
    match error {
        adapter::CloneFailure::DataClone(message) => {
            crate::JavaScriptSerializationError::DataCloneError(message.into())
        }
        adapter::CloneFailure::DataCloneMessage(message) => {
            crate::JavaScriptSerializationError::DataCloneError(message)
        }
        adapter::CloneFailure::Exception(value) => crate::JavaScriptSerializationError::Exception {
            // Keep the original engine value, including ArrayBuffer/host wrappers;
            // generic from_js may copy binary bytes and must not be used here.
            value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
            // Reporting metadata must not Get(stack)/ToString(author exception).
            exception: JavaScriptException::default(),
        },
    }
}
/// The wrapper `object` is in this realm: its namespace and object id.
fn WrapperOf(state: &Rc<RefCell<State>>, object: &JsObject) -> Option<(Rc<RefCell<State>>, HostObjectId)> {
    host_namespaces::WrapperOrigin(state, object).or_else(|| {
        let id = state.borrow().wrapper_ids.get(&object.identity()).copied()?;
        Some((state.clone(), id))
    })
}
/// The WriteDOMObject / ReadDOMObject delegate of wrapper `id` of
/// namespace `origin`: its object host's, or the global host's for the
/// Window's own objects (the host ObjectHost picks).
fn SerializerDelegate(
    origin: &Rc<RefCell<State>>,
    id: HostObjectId,
) -> Option<Rc<dyn ScriptValueSerializerDelegate>> {
    let host = host_namespaces::ObjectHost(origin, id);
    let state = origin.borrow();
    if Rc::ptr_eq(&host, &state.global_host) {
        state.global_serializer.clone()
    } else {
        state.serializer.clone()
    }
}
/// The realm's platform objects for one serialization or
/// deserialization: V8ScriptValueSerializer::WriteHostObject ->
/// WriteDOMObject and V8ScriptValueDeserializer::ReadHostObject ->
/// ReadDOMObject through each wrapper's namespace delegate, and the
/// bootstrap hooks (`ScriptCloneHook`) for the interfaces a bootstrap
/// implements in script.
struct RealmCloneHooks<'a> {
    state: &'a Rc<RefCell<State>>,
    for_storage: bool,
    /// The transfer list's platform objects by identity, in order (their
    /// index is the one WriteDOMObject writes).
    transferred: &'a [(usize, usize)],
    /// DeserializeOptions::message_ports.
    message_ports: &'a [HostValue],
}
impl CloneHostHooks for RealmCloneHooks<'_> {
    fn write_host_object(
        &mut self,
        ctx: &mut Context,
        value: &Value,
    ) -> Result<Option<Vec<u8>>, adapter::CloneFailure> {
        let Value::Object(object) = value else {
            return Ok(None);
        };
        if let Some((origin, id)) = WrapperOf(self.state, object) {
            // V8ScriptValueSerializer::WriteHostObject
            // (v8_script_value_serializer.cc:960-990).
            let Some(delegate) = SerializerDelegate(&origin, id) else {
                return Err(adapter::CloneFailure::DataClone("An object could not be cloned."));
            };
            let identity = object.identity();
            let transfer_index = self
                .transferred
                .iter()
                .position(|transferred| *transferred == identity)
                .map(|index| index as u32);
            let state = self.state;
            let mut read = |value: &HostValue| -> Option<Vec<u8>> {
                let value = to_js_value(ctx, state, value).ok()?;
                ctx.read_typed_array(&value)
            };
            let mut writer = ScriptValueWriter::new(self.for_storage, &mut read);
            return match delegate.WriteDOMObject(id, transfer_index, &mut writer) {
                WriteDOMObjectResult::Written => Ok(Some(writer.Finish())),
                WriteDOMObjectResult::NotSerializable(interface) => Err(
                    adapter::CloneFailure::DataCloneMessage(format!(
                        "{interface} object could not be cloned."
                    )),
                ),
                WriteDOMObjectResult::Error(message) => {
                    Err(adapter::CloneFailure::DataCloneMessage(message))
                }
            };
        }
        // A bootstrap-implemented platform object: its hook writes it when
        // its prototype chain holds one of the hook's interface prototypes.
        if !ctx.clone_is_object_or_error(value) {
            return Ok(None);
        }
        let hooks = self.state.borrow().clone_hooks.clone();
        if hooks.borrow().is_empty() {
            return Ok(None);
        }
        let chain = ctx.clone_prototype_chain(value, 8);
        let identities = chain
            .iter()
            .filter_map(|prototype| match prototype {
                Value::Object(prototype) => Some(prototype.identity()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let write = hooks
            .borrow()
            .iter()
            .find(|hook| {
                hook.prototypes.iter().any(|prototype| {
                    matches!(prototype, Value::Object(prototype) if identities.contains(&prototype.identity()))
                })
            })
            .map(|hook| hook.write.clone());
        let Some(write) = write else {
            return Ok(None);
        };
        let payload = ctx.call(write, Value::Undefined, std::slice::from_ref(value))?;
        if matches!(payload, Value::Undefined) {
            return Ok(None);
        }
        ctx.array_buffer_copy(&payload)
            .or_else(|| ctx.read_typed_array(&payload))
            .filter(|bytes| !bytes.is_empty())
            .map(Some)
            .ok_or(adapter::CloneFailure::DataClone("An object could not be cloned."))
    }
    fn read_host_object(
        &mut self,
        ctx: &mut Context,
        payload: &[u8],
    ) -> Result<Value, adapter::CloneFailure> {
        // V8ScriptValueDeserializer::ReadHostObject's failure
        // (v8_script_value_deserializer.cc:986-987).
        let unable = || adapter::CloneFailure::DataClone("Unable to deserialize cloned data.");
        let (&tag, body) = payload.split_first().ok_or_else(unable)?;
        let state = host_namespaces::Active(self.state);
        let delegate = state.borrow().serializer.clone();
        if let Some(delegate) = delegate {
            let mut reader = ScriptValueReader::new(body, self.message_ports);
            if let Some(value) = delegate.ReadDOMObject(tag, &mut reader) {
                return to_js(ctx, &state, &value).map_err(adapter::CloneFailure::from);
            }
        }
        let read = state
            .borrow()
            .clone_hooks
            .borrow()
            .iter()
            .find(|hook| hook.tags.contains(&tag))
            .map(|hook| hook.read.clone());
        let Some(read) = read else {
            return Err(unable());
        };
        let bytes = ctx.new_typed_array_copy("Uint8Array", body)?;
        // Bootstrap delegates need the same DeserializeOptions::message_ports
        // as native delegates. These are the already entangled JS wrappers.
        let ports = if self.message_ports.is_empty() {
            Value::Undefined
        } else {
            to_js(ctx, &state, &HostValue::Array(self.message_ports.to_vec()))?
        };
        let value = ctx.call(read, Value::Undefined, &[Value::number(tag as f64), bytes, ports])?;
        if matches!(value, Value::Object(_)) {
            Ok(value)
        } else {
            Err(unable())
        }
    }
}
/// `__structuredCloneHooks(write, read, tags, ...prototypes)`: a
/// bootstrap registers the serialization hooks of the platform objects it
/// implements in script (`ScriptCloneHook`) with its realm.
struct CloneHookRegistration {
    state: std::rc::Weak<RefCell<State>>,
}
impl HostCallable for CloneHookRegistration {
    fn call(
        &self,
        context: &mut Context,
        _: &Value,
        arguments: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        let Some(state) = self.state.upgrade() else {
            return Err(context.type_error("structured clone hooks context was destroyed"));
        };
        let write = arguments.first().cloned().unwrap_or(Value::Undefined);
        let read = arguments.get(1).cloned().unwrap_or(Value::Undefined);
        if !context.is_callable(&write) || !context.is_callable(&read) {
            return Err(context.type_error("structured clone hooks require write and read functions"));
        }
        let tags = match arguments.get(2) {
            Some(Value::Str(tags)) => tags.to_string_lossy().into_bytes(),
            _ => return Err(context.type_error("structured clone hooks require their tags")),
        };
        let prototypes = arguments
            .iter()
            .skip(3)
            .filter(|prototype| matches!(prototype, Value::Object(_)))
            .cloned()
            .collect();
        let hooks = state.borrow().clone_hooks.clone();
        hooks.borrow_mut().push(ScriptCloneHook {
            prototypes,
            tags,
            write,
            read,
        });
        Ok(Value::Undefined)
    }
}
fn serialize_value(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    value: &HostValue,
    for_storage: bool,
) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError> {
    let _roots =
        SynchronizeHostGraph(ctx, state).map_err(|value| serialization_error(value.into()))?;
    let value =
        to_js_value(ctx, state, value).map_err(|value| serialization_error(value.into()))?;
    let mut hooks = RealmCloneHooks {
        state,
        for_storage,
        transferred: &[],
        message_ports: &[],
    };
    ctx.serialize_for_storage(&value, &mut hooks)
        .map_err(serialization_error)
}
fn serialize_for_storage(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    value: &HostValue,
) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError> {
    serialize_value(ctx, state, value, true)
}
/// SerializedScriptValue::Create(value, transferables)
/// (serialized_script_value.cc ExtractTransferables, Serialize,
/// TransferArrayBufferContents; V8ScriptValueSerializer::
/// ExtractTransferable and FinalizeTransfer). The transfer list's platform
/// objects go to their namespace delegate's ExtractTransferable and are
/// written by index; the ArrayBuffers' bytes travel as their contents. The
/// source buffers are detached, and the platform objects' transfer
/// finalized, only once serialization succeeded.
fn serialize_with_transfer(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    value: &HostValue,
    transferables: &[HostValue],
) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError> {
    let _roots =
        SynchronizeHostGraph(ctx, state).map_err(|value| serialization_error(value.into()))?;
    let mut buffers = Vec::with_capacity(transferables.len());
    let mut platform: Vec<((usize, usize), Rc<dyn ScriptValueSerializerDelegate>, HostObjectId)> =
        Vec::new();
    for (index, item) in transferables.iter().enumerate() {
        let item =
            to_js_value(ctx, state, item).map_err(|value| serialization_error(value.into()))?;
        let wrapper = match &item {
            Value::Object(object) => {
                WrapperOf(state, object).map(|origin| (object.identity(), origin))
            }
            _ => None,
        };
        let Some((identity, (origin, id))) = wrapper else {
            buffers.push(item);
            continue;
        };
        let not_transferable = || {
            crate::JavaScriptSerializationError::DataCloneError(format!(
                "Value at index {index} does not have a transferable type."
            ))
        };
        let Some(delegate) = SerializerDelegate(&origin, id) else {
            return Err(not_transferable());
        };
        match delegate.ExtractTransferable(id, index) {
            ExtractTransferableResult::NotTransferable => return Err(not_transferable()),
            ExtractTransferableResult::Error(message) => {
                return Err(crate::JavaScriptSerializationError::DataCloneError(message))
            }
            ExtractTransferableResult::Transferable(interface) => {
                if platform.iter().any(|(earlier, ..)| *earlier == identity) {
                    return Err(crate::JavaScriptSerializationError::DataCloneError(format!(
                        "{interface} at index {index} is a duplicate of an earlier {interface}."
                    )));
                }
                platform.push((identity, delegate, id));
            }
        }
    }
    ctx.validate_transfer_buffers(&buffers)
        .map_err(serialization_error)?;
    let value =
        to_js_value(ctx, state, value).map_err(|value| serialization_error(value.into()))?;
    let transferred = platform.iter().map(|(identity, ..)| *identity).collect::<Vec<_>>();
    let mut hooks = RealmCloneHooks {
        state,
        for_storage: false,
        transferred: &transferred,
        message_ports: &[],
    };
    let storage = ctx
        .serialize_for_storage(&value, &mut hooks)
        .map_err(serialization_error)?;
    ctx.detach_transferred_buffers(&buffers);
    for (_, delegate, id) in &platform {
        delegate.FinalizeTransfer(&[*id]);
    }
    Ok(storage)
}
fn deserialize_storage(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
    storage: &crate::SerializedScriptValue,
    message_ports: &[HostValue],
) -> Result<HostValue, crate::JavaScriptSerializationError> {
    let _roots =
        SynchronizeHostGraph(ctx, state).map_err(|value| serialization_error(value.into()))?;
    let mut hooks = RealmCloneHooks {
        state,
        for_storage: false,
        transferred: &[],
        message_ports,
    };
    let value = ctx
        .deserialize_storage(storage, &mut hooks)
        .map_err(serialization_error)?;
    Ok(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
        value,
    )))
}

fn clone_value(ctx: &mut Context, state: &Rc<RefCell<State>>, value: &HostValue) -> HostResult {
    let answer = serialize_value(ctx, state, value, false)
        .and_then(|storage| deserialize_storage(ctx, state, &storage, &[]));
    match answer {
        Ok(value) => HostResult {
            value,
            ..Default::default()
        },
        Err(crate::JavaScriptSerializationError::DataCloneError(message)) => {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
        }
        Err(crate::JavaScriptSerializationError::Exception { value, exception }) => HostResult {
            thrown: Some(value),
            exception: Some(exception),
            ..Default::default()
        },
    }
}

fn enqueue(ctx: &mut Context, callback: &JavaScriptFunction) -> HostResult {
    let _trace = browser_tracing::span("javascript", "MicrotaskEnqueue");
    let Some(function) = callback.Implementation::<JsObject>() else {
        return HostResult::Failure(
            JavaScriptExceptionKind::kTypeError,
            "Invalid microtask callback",
        );
    };
    match ctx.enqueue_job(Value::Object(function.clone()), Vec::new()) {
        Ok(()) => HostResult::default(),
        Err(thrown) => HostResult {
            exception: Some(exception(ctx, &thrown, "")),
            ..Default::default()
        },
    }
}
fn checkpoint(ctx: &mut Context, state: &Rc<RefCell<State>>) {
    let hooks = state.borrow().hooks.clone();
    if hooks.checkpoint_suppression.get() != 0 {
        return;
    }
    // V8's MicrotasksScope::PerformCheckpoint returns at once for an empty
    // queue (the common case after each frame callback): no graph sync, no
    // drain span, no exception bookkeeping.
    if !ctx.has_pending_jobs() {
        return;
    }
    let _host_roots = match SynchronizeHostGraph(ctx, state) {
        Ok(roots) => roots,
        Err(error) => {
            let reported = exception(ctx, &error, "");
            hooks.exceptions.borrow_mut().push(reported);
            return;
        }
    };
    if hooks.checkpoint_running.replace(true) {
        return;
    }
    let mut trace = browser_tracing::timeline::span("v8.execute", "RunMicrotasks", &|| browser_tracing::timeline::json!({}));
    let boundary = bridge_profile::Measurement::start();
    let started = browser_tracing::profile_input()
        .then(std::time::Instant::now);
    for e in ctx.run_jobs_errors() {
        let location = ctx.error_creation_location(&e);
        let _ = ctx.take_exception_location();
        let mut e = exception_at(ctx, &e, "undefined", location);
        e.kind = JavaScriptExceptionKind::kRuntimeError;
        hooks.exceptions.borrow_mut().push(e);
    }
    hooks.checkpoint_running.set(false);
    bridge_profile::Measurement::finish(boundary, &mut trace);
    if let Some(started) = started {
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        if elapsed >= 1.0 {
            // Includes every job, the drain logs and exception conversion. The
            // existing caller/task timer includes this diagnostic log as well.
            eprintln!("javascript-microtask-checkpoint-profile total_ms={elapsed:.3}");
        }
    }
}
fn take_exceptions(ctx: &mut Context, state: &Rc<RefCell<State>>) -> Vec<JavaScriptException> {
    let hooks = state.borrow().hooks.clone();
    let mut output = std::mem::take(&mut *hooks.exceptions.borrow_mut());
    let rejections = std::mem::take(&mut *hooks.rejections.borrow_mut());
    for (_, reason) in rejections {
        let location = ctx.error_creation_location(&reason);
        let mut e = exception_at(ctx, &reason, "undefined", location);
        e.kind = JavaScriptExceptionKind::kRuntimeError;
        e.message = format!("Unhandled rejection: {}", e.message);
        output.push(e);
    }
    output
}

struct HostRuntime<'a> {
    context: &'a mut Context,
    state: &'a Rc<RefCell<State>>,
}
struct CheckpointScope(Rc<Hooks>);
impl JavaScriptMicrotaskCheckpointScope for CheckpointScope {
    fn IsOutermost(&self) -> bool {
        self.0.checkpoint_suppression.get() == 1
    }
}
impl Drop for CheckpointScope {
    fn drop(&mut self) {
        self.0.checkpoint_suppression.set(
            self.0
                .checkpoint_suppression
                .get()
                .checked_sub(1)
                .expect("active microtask scope"),
        );
    }
}
/// JavaScriptHostBindings::GlobalNativeNumberOperation installed as the
/// operation's function: like a generated V8 operation callback with no
/// arguments (V8Performance::NowOperationCallback), it calls the native
/// implementation and converts its double, ignoring the receiver. The
/// closure touches no wrapper or host-graph state, so there is nothing to
/// synchronize before or after it.
struct NativeNumberOperation {
    callback: Rc<dyn Fn() -> f64>,
}
impl HostCallable for NativeNumberOperation {
    fn call(
        &self,
        _: &mut Context,
        _: &Value,
        _: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        Ok(Value::number((self.callback)()))
    }
}
/// `__idlInstall(name, prototype, parent, ...instanceMembers)` and
/// `__idlRegister(name, function)` register the generated bootstrap's
/// interface prototypes and its
/// realm-original functions with the realm's global host
/// (JavaScriptHostBindings::InstallInterfacePrototype /
/// RegisterBindingFunction), as Blink's V8PerContextData keeps each
/// interface's per-context objects (v8_per_context_data.cc:96-140). A plain
/// native call on the host: no host call dispatch, argument policy,
/// namespace or host-graph synchronization; the host only stores the value.
struct BindingRegistration {
    namespaces: std::rc::Weak<host_namespaces::NamespaceRegistry>,
    host: std::rc::Weak<RefCell<dyn JavaScriptHostBindings>>,
    /// `__idlRegister` (a function) rather than `__idlInstall` (an object).
    function: bool,
}
impl HostCallable for BindingRegistration {
    fn call(
        &self,
        context: &mut Context,
        _: &Value,
        arguments: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        let name = match arguments.first() {
            Some(Value::Str(name)) => name.to_string_lossy(),
            _ => return Err(context.type_error("binding registration requires a name")),
        };
        let value = arguments.get(1).cloned().unwrap_or(Value::Undefined);
        let callable = context.is_callable(&value);
        let Some(host) = self.host.upgrade() else {
            return Err(context.type_error("binding registration context was destroyed"));
        };
        let Ok(mut host) = host.try_borrow_mut() else {
            return Err(context.type_error("binding registration reentered its host"));
        };
        match (&value, self.function) {
            (Value::Object(object), true) if callable => {
                host.RegisterBindingFunction(&name, JavaScriptFunction::new(object.clone()));
            }
            (Value::Object(prototype), false) => {
                let Some(registry) = self.namespaces.upgrade() else {
                    return Err(context.type_error("binding registration context was destroyed"));
                };
                registry.RegisterTemplate(context, prototype, &arguments[2..])?;
                host.InstallInterfacePrototype(&name, JavaScriptValue::new_traced(value.clone()));
            }
            (_, true) => {
                drop(host);
                return Err(context.type_error("method registration requires name and function"));
            }
            (_, false) => {
                drop(host);
                return Err(context.type_error("prototype registration requires name and object"));
            }
        }
        Ok(Value::Undefined)
    }
}
/// `__idlMember(interface, member, kind)`: the generated bootstrap's
/// per-member native function (Blink's generated per-member V8 callbacks,
/// each with its own function template, IDLMemberInstaller,
/// third_party/blink/renderer/platform/bindings/idl_member_installer.cc:
/// 120-205 at 6c1d401f). The realm's global host resolves the member once
/// (JavaScriptHostBindings::BindingMember); the returned function's every
/// call is one host call carrying that typed member (`Action::Member`).
struct BindingMemberFunction {
    state: std::rc::Weak<RefCell<State>>,
}
impl HostCallable for BindingMemberFunction {
    fn call(
        &self,
        context: &mut Context,
        _: &Value,
        arguments: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        let Some(state) = self.state.upgrade() else {
            return Err(context.type_error("binding member context was destroyed"));
        };
        let interface = match arguments.first() {
            Some(Value::Str(name)) => name.to_string_lossy(),
            _ => return Err(context.type_error("binding member requires an interface name")),
        };
        let index = |value: Option<&Value>| {
            value
                .and_then(|value| value.as_f64())
                .filter(|n| *n >= 0.0 && *n <= f64::from(u32::MAX) && n.fract() == 0.0)
                .map(|n| n as u32)
        };
        let (Some(member), Some(kind)) = (
            index(arguments.get(1)),
            index(arguments.get(2)).and_then(HostBindingKind::FromIndex),
        ) else {
            return Err(context.type_error("binding member requires a member index and kind"));
        };
        let host = state.borrow().global_host.clone();
        let resolved = match host.try_borrow() {
            Ok(host) => host.BindingMember(&interface, member, kind),
            Err(_) => return Err(context.type_error("binding member reentered its host")),
        };
        let Some(resolved) = resolved else {
            return Err(context.type_error("unknown binding member"));
        };
        Ok(function(context, &state, Action::Member(resolved), "", 0))
    }
}
struct NativeFunction {
    state: std::rc::Weak<RefCell<State>>,
    callback: Rc<dyn JavaScriptNativeFunction>,
}
impl HostCallable for NativeFunction {
    fn call(
        &self,
        context: &mut Context,
        receiver: &Value,
        arguments: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        let state = self
            .state
            .upgrade()
            .ok_or_else(|| context.type_error("Native function execution context was destroyed"))?;
        let _roots = SynchronizeHostGraph(context, &state)?;
        // Opaque VM handles preserve identity; from_js would copy ArrayBuffers.
        let receiver = HostValue::JavaScriptValue(JavaScriptValue::new_traced(receiver.clone()));
        let arguments: Vec<_> = arguments
            .iter()
            .map(|v| HostValue::JavaScriptValue(JavaScriptValue::new_traced(v.clone())))
            .collect();
        let result = self.callback.Call(
            &mut HostRuntime {
                context,
                state: &state,
            },
            &receiver,
            &arguments,
        );
        host_result(context, &state, result)
    }
}
impl JavaScriptHostRuntime for HostRuntime<'_> {
    fn CreateChildRealm(
        &mut self,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    ) -> Result<JavaScriptRealm, JavaScriptException> {
        let (realms, hooks) = {
            let state = self.state.borrow();
            (state.realms.upgrade(), state.hooks.clone())
        };
        let realms = realms.ok_or_else(|| JavaScriptException {
            message: "the Window Agent has been destroyed".into(),
            ..Default::default()
        })?;
        Ok(create_realm(
            self.context.new_child(),
            host,
            &realms,
            Some(hooks.clone()),
            hooks.environment.clone(),
        ))
    }
    fn WithRealm(
        &mut self,
        realm: &JavaScriptRealm,
        run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> Result<(), JavaScriptException> {
        let data =
            realm
                .HostRuntimeData::<RealmRuntimeData>()
                .ok_or_else(|| JavaScriptException {
                    message: "invalid child realm".into(),
                    ..Default::default()
                })?;
        let mut context = data.context.Upgrade().ok_or_else(|| JavaScriptException {
            message: "child realm has been destroyed".into(),
            ..Default::default()
        })?;
        if !context.same_agent(self.context) {
            return Err(JavaScriptException {
                message: "realm belongs to another Window Agent".into(),
                ..Default::default()
            });
        }
        let state = data.state.upgrade().ok_or_else(|| JavaScriptException {
            message: "child Window bindings have been destroyed".into(),
            ..Default::default()
        })?;
        run(&mut HostRuntime {
            context: &mut context,
            state: &state,
        });
        Ok(())
    }

    fn GlobalObject(&mut self) -> HostValue {
        HostValue::JavaScriptValue(JavaScriptValue::new_traced(
            self.state.borrow().global.clone(),
        ))
    }
    fn GlobalPrototype(&mut self) -> HostValue {
        let global = self.state.borrow().global.clone();
        match self.context.clone_prototype_chain(&global, 1).pop() {
            Some(value) => HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
            None => HostValue::Null(Default::default()),
        }
    }
    // CallbackInvokeHelper::CallInternal (callback_invoke_helper.cc:107-127)
    // enters the relevant ScriptState. WithRealm supplies its Context, but
    // a nested EnterHostObjectNamespace can select the replacement Document
    // in that same Context. Resolve bare ids and root the graph in that
    // scope for the whole conversion. Explicit wrapper owners still win in
    // to_js_value. The realm global and checkpoint hooks stay on self.state.
    fn IsSameObject(&mut self, left: &HostValue, right: &HostValue) -> bool {
        let state = &host_namespaces::Active(self.state);
        match (
            to_js_value(self.context, state, left),
            to_js_value(self.context, state, right),
        ) {
            (Ok(Value::Object(left)), Ok(Value::Object(right))) => left == right,
            _ => false,
        }
    }
    fn CreateHostObjectNamespace(
        &mut self,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
        initial: bool,
    ) -> Result<JavaScriptHostObjectNamespace, JavaScriptException> {
        host.borrow_mut()
            .BindTaskAttributionTracker(self.context.task_attribution_tracker());
        host_namespaces::Create(self.state, host, initial)
    }
    fn SelectDocumentHostObjectNamespace(&mut self, namespace: &JavaScriptHostObjectNamespace) {
        host_namespaces::SelectDocument(self.state, namespace);
    }
    fn CallbackContext(&self) -> JavaScriptCallbackContext {
        self.context.callback_context()
    }
    fn IsExecutionTerminating(&self) -> bool {
        self.context.is_execution_terminating()
    }
    fn EnterHostObjectNamespace(
        &mut self,
        namespace: &JavaScriptHostObjectNamespace,
    ) -> Box<dyn JavaScriptHostObjectNamespaceScope> {
        let namespace = host_namespaces::StateFor(namespace);
        assert!(
            Rc::ptr_eq(
                &self.state.borrow().namespaces,
                &namespace.borrow().namespaces
            ),
            "same realm host namespace"
        );
        Box::new(host_namespaces::Enter(&namespace))
    }
    fn EvaluateClassicScript(&mut self, source: &[u16], base_url: &str) -> HostResult {
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, self.state)?;
            self.context.eval_classic_utf16(source, base_url)
        })();
        match result {
            Ok(value) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn PrimitiveString(&mut self, value: &HostValue) -> Option<Rc<[u16]>> {
        match value {
            HostValue::String(value) => Some(value.encode_utf16().collect::<Vec<_>>().into()),
            HostValue::String16(value) => Some(value.clone()),
            HostValue::JavaScriptValue(value) => match value.Implementation::<Value>()? {
                Value::Str(value) => Some(value.to_utf16().into()),
                _ => None,
            },
            _ => None,
        }
    }
    fn IsObject(&mut self, value: &HostValue) -> bool {
        match value {
            HostValue::Object(_)
            | HostValue::JavaScriptFunction(_)
            | HostValue::Method(_)
            | HostValue::Bytes(_)
            | HostValue::Record(_) => true,
            HostValue::JavaScriptValue(value) => value
                .Implementation::<Value>()
                .is_some_and(|value| matches!(value, Value::Object(_))),
            HostValue::Retained(_, value) => self.IsObject(value),
            _ => false,
        }
    }
    fn IsNull(&mut self, value: &HostValue) -> bool {
        match value {
            HostValue::Null(_) => true,
            HostValue::JavaScriptValue(value) => value
                .Implementation::<Value>()
                .is_some_and(|value| matches!(value, Value::Null)),
            _ => false,
        }
    }
    fn IsCallable(&mut self, value: &HostValue) -> bool {
        match value {
            HostValue::JavaScriptFunction(_) | HostValue::Method(_) => true,
            HostValue::JavaScriptValue(value) => value
                .Implementation::<Value>()
                .is_some_and(|value| self.context.is_callable(value)),
            _ => false,
        }
    }
    fn CallableFunction(&mut self, value: &HostValue) -> Option<JavaScriptFunction> {
        match value {
            HostValue::JavaScriptFunction(function) => Some(function.clone()),
            HostValue::JavaScriptValue(value) => {
                let value = value.Implementation::<Value>()?;
                match value {
                    Value::Object(object) if self.context.is_callable(value) => {
                        Some(JavaScriptFunction::new(object.clone()))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
    fn GetProperty(&mut self, value: &HostValue, property: &str) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result: Result<Value, Value> = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let value = to_js_value(self.context, state, value)?;
            let key = PropKey::Str(self.context.intern(property));
            self.context.get_property(&value, &key)
        })();
        match result {
            Ok(value) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn SetProperty(
        &mut self,
        value: &HostValue,
        property: &str,
        assigned: &HostValue,
    ) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let value = to_js_value(self.context, state, value)?;
            let assigned = to_js_value(self.context, state, assigned)?;
            let key = Value::Str(self.context.intern(property));
            let reflect_set = self.state.borrow().reflect_set.clone();
            self.context
                .call(reflect_set, Value::Undefined, &[value, key, assigned])
        })();
        match result {
            Ok(value) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn NewTypeError(&mut self, message: &[u16]) -> HostResult {
        let message = Value::Str(self.context.intern_utf16(message));
        match self
            .context
            .make_intrinsic_error_value("TypeError", message)
        {
            Ok(value) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn NewError(&mut self, kind: JavaScriptExceptionKind, message: &str) -> HostValue {
        let value = match kind {
            JavaScriptExceptionKind::kSyntaxError => {
                self.context.make_error(ErrorKind::Syntax, message)
            }
            JavaScriptExceptionKind::kTypeError => {
                self.context.make_error(ErrorKind::Type, message)
            }
            JavaScriptExceptionKind::kRangeError => {
                self.context.make_error(ErrorKind::Range, message)
            }
            JavaScriptExceptionKind::kRuntimeError => self.context.make_plain_error(message),
        };
        HostValue::JavaScriptValue(JavaScriptValue::new_traced(value))
    }
    fn CaptureExceptionStack(
        &mut self,
        value: &HostValue,
        name: &HostValue,
        message: &HostValue,
    ) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result: Result<Value, Value> = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let object = to_js_value(self.context, state, value)?;
            let object = object
                .as_object()
                .ok_or_else(|| {
                    self.context
                        .type_error("exception wrapper must be an object")
                })?
                .clone();
            let message = to_js_value(self.context, state, message)?;
            let error = self.context.make_error_value(message)?;
            let error_object = error
                .as_object()
                .expect("intrinsic Error returns an object")
                .clone();
            let name = to_js_value(self.context, state, name)?;
            self.context
                .define_data_value(&error_object, "name", name, PropFlags::C_W)?;
            let key = PropKey::Str(self.context.intern("stack"));
            let stack = self.context.get_property(&error, &key)?;
            self.context
                .define_data_value(&object, "stack", stack, PropFlags::C_W)?;
            Ok(Value::Object(object))
        })();
        match result {
            Ok(value) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn DeferMicrotaskCheckpoint(&mut self) -> Box<dyn JavaScriptMicrotaskCheckpointScope> {
        let hooks = self.state.borrow().hooks.clone();
        hooks.checkpoint_suppression.set(
            hooks
                .checkpoint_suppression
                .get()
                .checked_add(1)
                .expect("microtask scope depth"),
        );
        Box::new(CheckpointScope(hooks))
    }
    fn RealmIdentity(&self) -> u64 {
        self.context.Identity()
    }
    fn IncumbentRealmIdentity(&self) -> u64 {
        self.context.IncumbentIdentity()
    }
    fn IsUndefined(&mut self, value: &HostValue) -> bool {
        to_js(self.context, self.state, value).is_ok_and(|v| matches!(v, Value::Undefined))
    }
    fn HostArgument(&mut self, value: &HostValue) -> HostValue {
        let state = &host_namespaces::Active(self.state);
        match to_js_value(self.context, state, value) {
            Ok(js) => from_js_argument(&js, self.context, self.state, true),
            Err(_) => value.clone(),
        }
    }    fn CreateNativeFunction(&mut self, callback: Rc<dyn JavaScriptNativeFunction>) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let captures = callback.CapturedValues();
        let _roots = match SynchronizeHostGraph(self.context, state) {
            Ok(roots) => roots,
            Err(value) => {
                return HostResult {
                    thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                        value,
                    ))),
                    ..Default::default()
                };
            }
        };
        let data = match captures
            .iter()
            .map(|v| to_js_value(self.context, state, v))
            .collect::<JsResult<Vec<_>>>()
        {
            Ok(data) => data,
            Err(value) => {
                return HostResult {
                    thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                        value,
                    ))),
                    ..Default::default()
                };
            }
        };
        let function = self.context.new_host_function(
            NativeFunction {
                state: Rc::downgrade(self.state),
                callback,
            },
            data,
            "",
            1,
        );
        HostResult {
            value: HostValue::JavaScriptFunction(JavaScriptFunction::new(function)),
            ..Default::default()
        }
    }
    fn CallValue(
        &mut self,
        function: &HostValue,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let answer = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let function = to_js_value(self.context, state, function)?;
            let receiver = to_js_value(self.context, state, receiver)?;
            let arguments = arguments
                .iter()
                .map(|v| to_js_value(self.context, state, v))
                .collect::<JsResult<Vec<_>>>()?;
            self.context.call(function, receiver, &arguments)
        })();
        match answer {
            Ok(value) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(value)),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn InvokeCallback(
        &mut self,
        function: &HostValue,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> Result<(), (HostValue, JavaScriptException)> {
        // A thrown primitive has no creation site. Reading Error.stack can
        // also consume creation metadata. The VM records the throw separately.
        self.context.take_exception_location();
        let result = self.CallValue(function, receiver, arguments);
        let Some(thrown) = result.thrown else { return Ok(()) };
        let location = self.context.take_exception_location().unwrap_or_default();
        let diagnostic = JavaScriptException {
            source_name: location.filename,
            line: location.line,
            column: location.column,
            source_line: location.source_line,
            ..Default::default()
        };
        Err((thrown, diagnostic))
    }
    fn NewPromiseCapability(&mut self) -> Result<JavaScriptPromiseCapability, JavaScriptException> {
        let (promise, resolve, reject) = self
            .context
            .new_promise_capability()
            .map_err(|e| exception(self.context, &e, ""))?;
        Ok(JavaScriptPromiseCapability {
            promise: from_js(&promise, self.context, self.state),
            resolve: JavaScriptFunction::new(
                resolve
                    .as_object()
                    .expect("Promise resolving function")
                    .clone(),
            ),
            reject: JavaScriptFunction::new(
                reject
                    .as_object()
                    .expect("Promise rejecting function")
                    .clone(),
            ),
        })
    }
    fn PromiseResolve(&mut self, value: &HostValue) -> HostResult {
        let value = to_js(self.context, self.state, value)
            .and_then(|v| self.context.promise_resolve(&v));
        match value {
            Ok(value) => HostResult {
                value: from_js(&value, self.context, self.state),
                ..HostResult::default()
            },
            Err(error) => HostResult {
                exception: Some(exception(self.context, &error, "")),
                ..HostResult::default()
            },
        }
    }
    fn PerformPromiseThen(
        &mut self,
        promise: &HostValue,
        fulfilled: &JavaScriptFunction,
        rejected: &JavaScriptFunction,
    ) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let answer = (|| {
            let promise = to_js_value(self.context, state, promise)?;
            let fulfilled = to_js_value(
                self.context,
                state,
                &HostValue::JavaScriptFunction(fulfilled.clone()),
            )?;
            let rejected = to_js_value(
                self.context,
                state,
                &HostValue::JavaScriptFunction(rejected.clone()),
            )?;
            self.context
                .perform_promise_then(&promise, &fulfilled, &rejected)
        })();
        match answer {
            Ok(()) => HostResult::default(),
            Err(error) => HostResult {
                exception: Some(exception(self.context, &error, "")),
                ..HostResult::default()
            },
        }
    }
    fn MarkPromiseHandled(&mut self, promise: &HostValue) -> HostResult {
        let answer = to_js(self.context, self.state, promise)
            .and_then(|promise| self.context.mark_promise_handled(&promise));
        match answer {
            Ok(()) => HostResult::default(),
            Err(error) => HostResult {
                exception: Some(exception(self.context, &error, "")),
                ..HostResult::default()
            },
        }
    }

    fn ExceptionMessage(&mut self, value: &HostValue) -> JavaScriptExceptionMessage {
        let value = to_js(self.context, self.state, value).expect("same VM exception");
        let location = self
            .context
            .error_creation_location(&value)
            .or_else(|| self.context.capture_current_source_location(0))
            .map(|location| JavaScriptSourceLocation {
                source_name: location.filename,
                line: location.line as usize,
                column: location.column as usize,
            });
        JavaScriptExceptionMessage {
            message: self.context.exception_message(&value),
            location,
        }
    }
    fn TaskAttributionTracker(&self) -> Rc<dom_values::task_attribution::TaskAttributionTracker> {
        self.context.task_attribution_tracker()
    }
    fn IsInContext(&self) -> bool {
        self.context.is_in_context()
    }
    fn CaptureSourceLocation(&self, skip_script_frames: usize) -> Option<JavaScriptSourceLocation> {
        self.context
            .capture_current_source_location(skip_script_frames)
            .map(|location| JavaScriptSourceLocation {
                source_name: location.filename,
                line: location.line,
                column: location.column,
            })
    }
    fn ScriptToolInvocationId(&self) -> Option<[u64; 2]> {
        self.state.borrow().hooks.script_tool_invocation.get()
    }
    fn EnterScriptToolInvocation(
        &mut self,
        id: [u64; 2],
    ) -> Box<dyn JavaScriptScriptToolInvocationScope> {
        assert_ne!(id, [0, 0], "script tool invocation identity is not empty");
        let hooks = self.state.borrow().hooks.clone();
        let previous = hooks.script_tool_invocation.replace(Some(id));
        Box::new(ScriptToolScope { hooks, previous })
    }

    fn CreateHostFunction(&mut self, binding: &HostFunctionBinding) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let created = (|| -> JsResult<JsObject> {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let mut data = binding
                .data
                .iter()
                .map(|value| {
                    let value = to_js_value(self.context, state, value)?;
                    self.context.validate_value(&value)?;
                    Ok(value)
                })
                .collect::<JsResult<Vec<_>>>()?;
            // The data a call passes after `this` (the captured receiver,
            // inserted below, is skipped by the call), converted once when
            // all are constant primitives: a JSCFunctionData capture is
            // immutable, and a primitive's host value depends on neither the
            // namespace nor the Context (`from_js_primitive`), so each call
            // would convert them to these same values.
            let constant_data =
                CallbackConstants::capture(&data, self.context.host_function_allocator());
            let capture_receiver = binding.callback.receiver != 0;
            if capture_receiver {
                data.insert(
                    0,
                    to_js_value(
                        self.context,
                        state,
                        &HostValue::Object(HostObjectRef {
                            id: binding.callback.receiver,
                        }),
                    )?,
                );
            }
            Ok(self.context.new_host_function(
                HostFunction {
                    state: state.clone(),
                    action: Action::Callback(
                        binding.callback.clone(),
                        capture_receiver,
                        binding.exception_context,
                        constant_data,
                    ),
                },
                data,
                &binding.name,
                binding.length,
            ))
        })();
        match created {
            Ok(function) => HostResult {
                value: HostValue::JavaScriptFunction(JavaScriptFunction::new(function)),
                ..Default::default()
            },
            Err(thrown) => HostResult {
                exception: Some(exception(self.context, &thrown, "")),
                ..Default::default()
            },
        }
    }
    fn CreateNamedPropertiesObject(&mut self, binding: &HostNamedPropertiesBinding) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let created = (|| -> JsResult<JsObject> {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let holder = to_js_value(self.context, state, &binding.holder)?;
            // The realm's global object is the holder of its named
            // properties object (Web IDL 3.7.4; Blink's WindowProperties,
            // whose interceptor answers for the Window): its host calls go
            // to the global host (receiver 0) and it keeps its own wrapper.
            let global = match (&holder, &self.state.borrow().global) {
                (Value::Object(holder), Value::Object(global)) => {
                    holder.identity() == global.identity()
                }
                _ => false,
            };
            let origin = if global {
                Some((host_namespaces::ObjectState(self.state, 0), 0))
            } else {
                holder
                    .as_object()
                    .and_then(|object| host_namespaces::WrapperOrigin(self.state, object))
            };
            let Some((origin, id)) = origin else {
                return Err(self
                    .context
                    .type_error("Named properties holder must be a platform object"));
            };
            let prototype = match to_js_value(self.context, state, &binding.prototype)? {
                Value::Object(prototype) => Some(prototype),
                Value::Null => None,
                _ => {
                    return Err(self
                        .context
                        .type_error("Named properties prototype must be an object or null"))
                }
            };
            let object = self.context.new_named_properties_object(
                prototype.as_ref(),
                &holder,
                Rc::new(HostNamedProperties {
                    indexed: None,
                    state: Rc::downgrade(&origin),
                    holder: id,
                    getter: binding.getter.clone(),
                    setter: binding.setter.clone(),
                    query: binding.query.clone(),
                    setter_conversion: binding.setter_conversion,
                    deleter: binding.deleter.clone(),
                    enumerator: binding.enumerator.clone(),
                }),
            )?;
            if binding.wrapper && !global {
                // The interceptor object replaces the holder's wrapper: the
                // id converts to it and it converts back to the id. The
                // former wrapper stays reachable only through the new
                // object's traced holder field.
                {
                    let mut origin_state = origin.borrow_mut();
                    if let Some(old) = origin_state.wrappers.remove(&id) {
                        origin_state
                            .namespaces
                            .RemoveWrapperIdentity(old.object.identity());
                        origin_state.wrapper_ids.remove(&old.object.identity());
                    }
                    origin_state.wrapper_ids.insert(object.identity(), id);
                    origin_state.wrappers.insert(
                        id,
                        Wrapper {
                            target: WrapperSlot::Strong(object.clone()),
                            object: WrapperSlot::Strong(object.clone()),
                            prototype_installed: true,
                        },
                    );
                }
                host_namespaces::RegisterWrapper(&origin, &object, id);
            }
            Ok(object)
        })();
        match created {
            Ok(object) => HostResult {
                value: HostValue::JavaScriptValue(JavaScriptValue::new_traced(Value::Object(
                    object,
                ))),
                ..Default::default()
            },
            Err(thrown) => HostResult {
                exception: Some(exception(self.context, &thrown, "")),
                ..Default::default()
            },
        }
    }
    fn IsProxy(&mut self, value: &HostValue) -> bool {
        to_js(self.context, self.state, value).is_ok_and(|value| self.context.is_proxy(&value))
    }
    fn IsConstructor(&mut self, value: &HostValue) -> bool {
        to_js(self.context, self.state, value)
            .is_ok_and(|value| self.context.is_constructor(&value))
    }
    fn ToBoolean(&mut self, value: &HostValue) -> bool {
        to_js(self.context, self.state, value).is_ok_and(|value| value.to_boolean())
    }
    fn Construct(
        &mut self,
        constructor: &HostValue,
        arguments: &[HostValue],
        new_target: &HostValue,
    ) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let constructor = to_js_value(self.context, state, constructor)?;
            let new_target = to_js_value(self.context, state, new_target)?;
            let arguments = arguments
                .iter()
                .map(|value| to_js_value(self.context, state, value))
                .collect::<JsResult<Vec<_>>>()?;
            self.context.construct(&constructor, &new_target, &arguments)
        })();
        script_result(result)
    }
    fn GetPropertyWithKey(&mut self, value: &HostValue, key: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let value = to_js_value(self.context, state, value)?;
            let key = to_js_value(self.context, state, key)?;
            let key = self.context.to_property_key(&key)?;
            self.context.get_property(&value, &key)
        })();
        script_result(result)
    }
    fn WellKnownSymbol(&mut self, symbol: HostSymbol) -> HostValue {
        match symbol {
            HostSymbol::kIterator => HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                Value::Symbol(self.context.well_known.get(WellKnownSymbol::Iterator)),
            )),
            HostSymbol::kNone => HostValue::default(),
        }
    }
    // Blink NativeValueTraits<IDLSequence<T>> over ScriptIterator
    // (bindings/core/v8/script_iterator.cc:182-240 Next: `value` is read
    // before `done`; the iterator is not closed on a conversion failure).
    fn IterateSequence(&mut self, value: &HostValue, method: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let value = to_js_value(self.context, state, value)?;
            let method = to_js_value(self.context, state, method)?;
            let iterator = self.context.call(method, value, &[])?;
            if !iterator.is_object() {
                return Err(self.context.type_error("Iterator result is not an object"));
            }
            let next_key = PropKey::Str(self.context.intern("next"));
            let value_key = PropKey::Str(self.context.intern("value"));
            let done_key = PropKey::Str(self.context.intern("done"));
            let next = self.context.get_property(&iterator, &next_key)?;
            let mut items = Vec::new();
            loop {
                let step = self.context.call(next.clone(), iterator.clone(), &[])?;
                if !step.is_object() {
                    return Err(self
                        .context
                        .type_error("Iterator result is not an object"));
                }
                let item = self.context.get_property(&step, &value_key)?;
                let done = self.context.get_property(&step, &done_key)?;
                if done.to_boolean() {
                    break;
                }
                // Keep a native item's identity and its JS root together
                // while later iterator steps can reenter the host or GC.
                // Like binding_arguments, do not turn ArrayBuffers into bytes.
                let wrapper = item.as_object().and_then(|object| {
                    host_namespaces::WrapperOrigin(state, object)
                });
                items.push(match wrapper {
                    Some((origin, id)) => native_wrapper_argument(origin, id, &item),
                    None => HostValue::JavaScriptValue(JavaScriptValue::new_traced(item)),
                });
            }
            Ok(items)
        })();
        match result {
            Ok(items) => HostResult {
                value: HostValue::Array(items),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    #[cfg(feature="inspector")]
    fn InspectorPromise(&mut self, value: &JavaScriptValue) -> InspectorPromise {
        match value.Implementation::<Value>().and_then(|v| self.context.inspector_promise(v)) {
            None => InspectorPromise::Other,
            Some((_, None)) => InspectorPromise::Pending,
            Some((rejected, Some(value))) => InspectorPromise::Settled {
                rejected, value: JavaScriptValue::new_traced(value),
            },
        }
    }
    #[cfg(feature = "inspector")]
    fn InspectorJSON(&mut self, value: &JavaScriptValue) -> Option<String> {
        let value = value.Implementation::<Value>()?;
        self.context.inspector_json(value).ok()
    }
    #[cfg(feature = "inspector")]
    fn InspectorOwnProperties(
        &mut self,
        value: &JavaScriptValue,
        limit: usize,
    ) -> Option<InspectorProperties> {
        let value = value.Implementation::<Value>()?;
        self.context.inspector_properties(value, limit, |_, name, child, flags| InspectorProperty {
            name,
            value: child.map(JavaScriptValue::new_traced),
            writable: flags & quickjs::quickjs_header::JS_PROP_WRITABLE != 0,
            configurable: flags & quickjs::quickjs_header::JS_PROP_CONFIGURABLE != 0,
        })
    }
    fn OwnEnumerablePropertyNames(&mut self, value: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result: JsResult<Vec<HostValue>> = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let value = to_js_value(self.context, state, value)?;
            let keys = self.context.own_enumerable_keys(&value)?;
            let length_key = PropKey::Str(self.context.intern("length"));
            let length = self.context.get_property(&keys, &length_key)?;
            let length = match length {
                Value::Int(n) => n.max(0) as u32,
                Value::Float(n) => n.max(0.0) as u32,
                _ => 0,
            };
            let mut names = Vec::with_capacity(length as usize);
            for index in 0..length {
                let name = self.context.get_property(&keys, &PropKey::Index(index))?;
                names.push(HostValue::JavaScriptValue(JavaScriptValue::new_traced(name)));
            }
            Ok(names)
        })();
        match result {
            Ok(names) => HostResult {
                value: HostValue::Array(names),
                ..Default::default()
            },
            Err(value) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    value,
                ))),
                ..Default::default()
            },
        }
    }
    fn CreateFrozenArray(&mut self, values: &[HostValue]) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let array = to_js_value(self.context, state, &HostValue::Array(values.to_vec()))?;
            let object = array.as_object().cloned().expect("array value");
            self.context.freeze(&object)?;
            Ok(array)
        })();
        script_result(result)
    }
    fn SetPrototype(&mut self, value: &HostValue, prototype: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, state)?;
            let object = to_js_value(self.context, state, value)?;
            let prototype = to_js_value(self.context, state, prototype)?;
            let Some(object) = object.as_object().cloned() else {
                return Err(self.context.type_error("Object.setPrototypeOf called on non-object"));
            };
            let prototype = match prototype {
                Value::Object(prototype) => Some(prototype),
                Value::Null => None,
                _ => return Err(self.context.type_error("Object prototype may only be an Object or null")),
            };
            self.context.set_prototype_of(&object, prototype)?;
            // A host wrapper keeps the prototype set here (HTMLConstructor's
            // [[SetPrototypeOf]]): the host's PrototypeFor never replaces it.
            if let Some((origin, id)) = host_namespaces::WrapperOrigin(self.state, &object) {
                if let Some(wrapper) = origin.borrow_mut().wrappers.get_mut(&id) {
                    wrapper.prototype_installed = true;
                }
            }
            Ok(Value::Object(object))
        })();
        script_result(result)
    }
    fn CreateTypedArray(&mut self, kind: &str, bytes: &[u8]) -> HostResult {
        let result = (|| {
            let _roots = SynchronizeHostGraph(self.context, self.state)?;
            self.context.new_typed_array_copy(kind, bytes)
        })();
        script_result(result)
    }
    fn TypedArrayInfo(&mut self, value: &HostValue) -> Option<(&'static str, usize)> {
        let value = to_js(self.context, self.state, value).ok()?;
        self.context.typed_array_info(&value)
    }
    fn WriteTypedArray(&mut self, value: &HostValue, bytes: &[u8]) -> bool {
        to_js(self.context, self.state, value)
            .is_ok_and(|value| self.context.write_typed_array(&value, bytes))
    }
    fn ReadTypedArray(&mut self, value: &HostValue) -> Option<Vec<u8>> {
        let value = to_js(self.context, self.state, value).ok()?;
        self.context.read_typed_array(&value)
    }
    fn DispatchException(&mut self, value: &HostValue, diagnostic: Option<&JavaScriptException>) -> bool {
        let host = self.state.borrow().global_host.clone();
        let handler = host.try_borrow().ok().and_then(|host| host.ExceptionHandler());
        handler.is_some_and(|dispatch| dispatch(self, value, diagnostic))
    }
    fn ReportExceptionAt(
        &mut self,
        value: &HostValue,
        diagnostic: Option<&JavaScriptException>,
    ) -> HostResult {
        if self.DispatchException(value, diagnostic) {
            return HostResult::default();
        }
        let value = match to_js(self.context, self.state, value) {
            Ok(value) => value,
            Err(value) => value,
        };
        let location = diagnostic.filter(|d| !d.source_name.is_empty())
            .map(|d| quickjs::quickjs::JSExceptionLocation {
                filename: d.source_name.clone(),
                line: d.line,
                column: d.column,
                source_line: d.source_line.clone(),
            })
            .or_else(|| self.context.error_creation_location(&value));
        let reported = exception_at(self.context, &value, "", location);
        self.state
            .borrow()
            .hooks
            .exceptions
            .borrow_mut()
            .push(reported);
        HostResult::default()
    }
    fn Call(
        &mut self,
        callback: &JavaScriptFunction,
        receiver: &HostValue,
        args: &[HostValue],
    ) -> JavaScriptResult {
        call(self.context, &host_namespaces::Active(self.state), callback, receiver, args)
    }
    fn ToString(&mut self, value: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let _host_roots = match SynchronizeHostGraph(self.context, state) {
            Ok(roots) => roots,
            Err(error) => {
                return HostResult {
                    thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                        error,
                    ))),
                    ..Default::default()
                };
            }
        };
        let converted = to_js_value(self.context, state, value)
            .and_then(|value| self.context.to_js_string(&value));
        match converted {
            Ok(text) => HostResult {
                value: {
                    let units = text.to_utf16();
                    match String::from_utf16(&units) {
                        Ok(text) => HostValue::String(text),
                        Err(_) => HostValue::String16(units.into()),
                    }
                },
                ..Default::default()
            },
            Err(thrown) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    thrown,
                ))),
                ..Default::default()
            },
        }
    }
    fn ToInt32(&mut self, value: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let _host_roots = match SynchronizeHostGraph(self.context, state) {
            Ok(roots) => roots,
            Err(error) => {
                return HostResult {
                    thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                        error,
                    ))),
                    ..Default::default()
                };
            }
        };
        match to_js_value(self.context, state, value)
            .and_then(|value| self.context.to_int32(&value))
        {
            Ok(value) => HostResult {
                value: HostValue::Number(f64::from(value)),
                ..Default::default()
            },
            Err(error) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    error,
                ))),
                ..Default::default()
            },
        }
    }
    fn ToNumber(&mut self, value: &HostValue) -> HostResult {
        let state = &host_namespaces::Active(self.state);
        let _host_roots = match SynchronizeHostGraph(self.context, state) {
            Ok(roots) => roots,
            Err(error) => {
                return HostResult {
                    thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                        error,
                    ))),
                    ..Default::default()
                };
            }
        };
        match to_js_value(self.context, state, value)
            .and_then(|value| self.context.to_number(&value))
        {
            Ok(value) => HostResult {
                value: HostValue::Number(value),
                ..Default::default()
            },
            Err(error) => HostResult {
                thrown: Some(HostValue::JavaScriptValue(JavaScriptValue::new_traced(
                    error,
                ))),
                ..Default::default()
            },
        }
    }
    fn SerializeForStorage(
        &mut self,
        value: &HostValue,
    ) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError> {
        serialize_for_storage(self.context, &host_namespaces::Active(self.state), value)
    }
    fn SerializeWithTransfer(
        &mut self,
        value: &HostValue,
        buffers: &[HostValue],
    ) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError> {
        serialize_with_transfer(self.context, &host_namespaces::Active(self.state), value, buffers)
    }
    fn Deserialize(
        &mut self,
        value: &crate::SerializedScriptValue,
    ) -> Result<HostValue, crate::JavaScriptSerializationError> {
        deserialize_storage(self.context, &host_namespaces::Active(self.state), value, &[])
    }
    fn DeserializeWithMessagePorts(
        &mut self,
        value: &crate::SerializedScriptValue,
        message_ports: &[HostValue],
    ) -> Result<HostValue, crate::JavaScriptSerializationError> {
        deserialize_storage(self.context, &host_namespaces::Active(self.state), value, message_ports)
    }
    fn Clone(&mut self, value: &HostValue) -> HostResult {
        clone_value(self.context, &host_namespaces::Active(self.state), value)
    }
    fn EnqueueMicrotask(&mut self, callback: &JavaScriptFunction) -> HostResult {
        enqueue(self.context, callback)
    }
    fn PerformMicrotaskCheckpoint(&mut self) -> Vec<JavaScriptException> {
        checkpoint(self.context, self.state);
        take_exceptions(self.context, self.state)
    }
    fn RunMicrotasksAfterOutermostCallback(&mut self) {
        let hooks = self.state.borrow().hooks.clone();
        // Script is on the stack while a host call it made is in progress
        // (V8's MicrotasksScope depth is non-zero there) or while the
        // checkpoint itself runs jobs.
        if hooks.host_call_depth.get() != 0 || hooks.checkpoint_running.get() {
            return;
        }
        checkpoint(self.context, self.state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::javascript_runtime::{HostMethodRef, HostObjectRef};

    #[test]
    fn callback_captures_and_reentrant_argument_buffers_release_with_the_function() {
        let owner = MemoryAllocator::new("HostFunctions");
        let live = || owner.stats().unwrap().live_bytes;
        let captures = CallbackConstants::capture(&[Value::Undefined], &owner).unwrap();
        let constants = live();
        assert!(constants > std::mem::size_of::<HostValue>());
        let outer = captures.Arguments(HostValue::default(), 2);
        let first = live();
        assert!(first > constants);
        let inner = captures.Arguments(HostValue::default(), 2);
        assert!(live() > first);
        captures.Recycle(inner);
        captures.Recycle(outer);
        assert_eq!(live(), first);
        drop(captures);
        assert_eq!(live(), 0);
    }

    #[test]
    fn host_function_bindings_preserve_receiver_captures_and_realm_ownership() {
        struct Source(RefCell<Vec<HostObjectTraceChange>>);
        impl HostObjectTraceSource for Source {
            fn TakeChanges(&self) -> Vec<HostObjectTraceChange> {
                std::mem::take(&mut *self.0.borrow_mut())
            }
        }
        struct CallbackHost(Rc<Source>);
        impl JavaScriptHostBindings for CallbackHost {
            fn ObjectTraceSource(&self) -> Option<Rc<dyn HostObjectTraceSource>> {
                Some(self.0.clone())
            }
            fn GlobalNames(&self) -> Vec<String> {
                Vec::new()
            }
            fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
                assert_eq!(call.member, "callback");
                assert_eq!(call.arguments.len(), 3);
                HostResult {
                    value: HostValue::Record(vec![
                        ("receiver".into(), call.arguments[0].clone()),
                        ("captured".into(), call.arguments[1].clone()),
                        ("argument".into(), call.arguments[2].clone()),
                        ("boundID".into(), HostValue::Number(call.receiver as f64)),
                    ]),
                    ..Default::default()
                }
            }
        }
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(CallbackHost(Rc::new(Source(
            RefCell::new(vec![HostObjectTraceChange::Object { id: 77 }]),
        ))))));
        realm.WithImplementation::<QuickJsRealm, _>(|r| {
            let capture = r.context.eval("({held:7})").unwrap();
            let weak = WeakObject::new(capture.as_object().unwrap());
            let binding = HostFunctionBinding {
                name: "bound".into(), length: 1,
                callback: HostMethodRef { receiver: 0, name: "callback".into() },
                data: vec![HostValue::JavaScriptValue(JavaScriptValue::new_traced(capture))],
                exception_context: None,
            };
            let created = HostRuntime { context: &mut r.context, state: &r.state }.CreateHostFunction(&binding);
            assert!(created.exception.is_none());
            let function = to_js(&mut r.context, &r.state, &created.value).unwrap();
            let global = r.context.global();
            r.context.define_value(&global, "bound", function, PropFlags::C_W_E);
            drop(created);
            drop(binding);
            assert!(weak.upgrade().is_some(), "engine capture must retain data");
            assert_eq!(r.context.eval("(()=>{const receiver={},argument={};const out=bound.call(receiver,argument);return bound.name==='bound'&&bound.length===1&&out.receiver===receiver&&out.argument===argument&&out.captured.held===7})()").unwrap().as_boolean(), Some(true));
            r.context.eval("delete globalThis.bound").unwrap();
            assert!(weak.upgrade().is_none(), "released function must release captures");

            let receiver = to_js(&mut r.context, &r.state, &HostValue::Object(HostObjectRef { id: 77 })).unwrap();
            let weak_receiver = WeakObject::new(receiver.as_object().unwrap());
            let binding = HostFunctionBinding {
                name: "boundReceiver".into(), length: 1,
                callback: HostMethodRef { receiver: 77, name: "callback".into() },
                data: vec![HostValue::Number(2.0)],
                exception_context: None,
            };
            let created = HostRuntime { context: &mut r.context, state: &r.state }.CreateHostFunction(&binding);
            assert!(created.exception.is_none());
            let function = to_js(&mut r.context, &r.state, &created.value).unwrap();
            r.context.define_value(&global, "boundReceiver", function, PropFlags::C_W_E);
            drop(created);
            drop(receiver);
            r.context.collect_garbage();
            assert!(weak_receiver.upgrade().is_some(), "bound host receiver must remain reachable");
            assert_eq!(r.context.eval("boundReceiver.call({},4).boundID===77").unwrap().as_boolean(), Some(true));
            r.context.eval("delete globalThis.boundReceiver").unwrap();
            r.context.collect_garbage();
            assert!(weak_receiver.upgrade().is_none(), "bound receiver must be released with the function");

            let mut foreign = Context::new();
            let binding = HostFunctionBinding {
                name: "foreign".into(), length: 0,
                callback: HostMethodRef { receiver: 0, name: "callback".into() },
                data: vec![HostValue::JavaScriptValue(JavaScriptValue::new_traced(foreign.eval("({})").unwrap()))],
                exception_context: None,
            };
            let created = HostRuntime { context: &mut r.context, state: &r.state }.CreateHostFunction(&binding);
            assert!(created.exception.is_some(), "foreign captures must be rejected");
        });
    }

    #[test]
    fn trusted_bootstrap_bytecode_preserves_realm_execution_and_source_identity() {
        let bootstrap = "(()=>{ const privateState={value:0}; globalThis.next=()=>++privateState.value; globalThis.boots=(globalThis.boots||0)+1; })();";
        for _ in 0..3 {
            let mut runtime = QuickJsJavaScriptRuntime::new();
            let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
            let result = runtime.EvaluateBootstrap(&realm, bootstrap, "browser:dom-webidl");
            assert!(result.Succeeded(), "{:?}", result.exception);
            let result = runtime.Evaluate(
                &realm,
                "boots===1 && next()===1 && next()===2",
                "test:bootstrap-state",
            );
            assert_eq!(
                result.value.Implementation::<Value>().unwrap().as_boolean(),
                Some(true)
            );
            // Reusing compiled code must not reuse execution or captured objects.
            assert!(runtime
                .EvaluateBootstrap(&realm, bootstrap, "browser:dom-webidl")
                .Succeeded());
            let result =
                runtime.Evaluate(&realm, "boots===2 && next()===1", "test:bootstrap-repeat");
            assert_eq!(
                result.value.Implementation::<Value>().unwrap().as_boolean(),
                Some(true)
            );
            let visible = runtime.Evaluate(
                &realm,
                r#"Object.prototype.toString.toString() === "function toString() { [native code] }" &&
                    next.toString().includes("[native code]") &&
                    (function page() { return 7 }).toString() === "function page() { return 7 }""#,
                "test:bootstrap-source-visibility",
            );
            assert_eq!(
                visible.value.Implementation::<Value>().unwrap().as_boolean(),
                Some(true)
            );
            for source in ["globalThis.answer=41", "globalThis.answer=42"] {
                assert!(runtime
                    .EvaluateBootstrap(&realm, source, "browser:window-webidl")
                    .Succeeded());
            }
            let result = runtime.Evaluate(&realm, "answer===42", "test:bootstrap-source");
            assert_eq!(
                result.value.Implementation::<Value>().unwrap().as_boolean(),
                Some(true)
            );
        }
        for _ in 0..2 {
            let mut runtime = QuickJsJavaScriptRuntime::new();
            let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
            let result = runtime.EvaluateBootstrap(
                &realm,
                "\nthrow new TypeError('bootstrap failure')",
                "browser:window-webidl",
            );
            let error = result.exception.expect("cached bootstrap still throws");
            assert!(error.message.contains("bootstrap failure"));
            assert_eq!(error.source_name, "browser:window-webidl");
            assert_eq!(error.line, 2);
        }
    }

    #[test]
    fn module_compilation_exposes_requests_without_execution_and_retains_realm_records() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let child = runtime
            .CompileModule(&realm, "export const x=3;", "https://test/child.js")
            .unwrap_or_else(|e| panic!("{}", e.message));
        let root = runtime.CompileModule(&realm,
            "// import './fake.js';\nconst text=\"export * from './fake.js'\"; import {x} from './child.js'; globalThis.answer=x;",
            "https://test/root.js").unwrap_or_else(|e| panic!("{}",e.message));
        assert_eq!(root.requests, vec!["./child.js"]);
        assert!(runtime
            .Evaluate(
                &realm,
                "if(typeof answer!=='undefined') throw Error('compiled code ran');",
                "assert.js"
            )
            .Succeeded());
        struct Prepared {
            record: JavaScriptValue,
            calls: Cell<usize>,
        }
        impl JavaScriptModuleResolver for Prepared {
            fn ResolveModule(
                &self,
                specifier: &str,
                referrer: &str,
            ) -> std::io::Result<Option<JavaScriptModuleSource>> {
                assert_eq!(specifier, "./child.js");
                assert_eq!(referrer, "https://test/root.js");
                self.calls.set(self.calls.get() + 1);
                Ok(Some(JavaScriptModuleSource {
                    url: "https://test/child.js".into(),
                    source: String::new(),
                    module: Some(self.record.clone()),
                }))
            }
        }
        let resolver = Rc::new(Prepared {
            record: child.module,
            calls: Cell::new(0),
        });
        let result = runtime.EvaluateCompiledModule(
            &realm,
            &root.module,
            "https://test/root.js",
            Some(resolver.clone()),
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(resolver.calls.get(), 1);
        assert!(runtime
            .Evaluate(
                &realm,
                "if(answer!==3) throw Error('compiled record was not linked');",
                "assert.js"
            )
            .Succeeded());
        let other = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(!runtime
            .EvaluateCompiledModule(&other, &root.module, "https://test/root.js", None)
            .Succeeded());
    }

    #[test]
    fn array_binding_exports_link_by_name_and_remain_live() {
        struct Loader;
        impl JavaScriptModuleResolver for Loader {
            fn ResolveModule(
                &self,
                specifier: &str,
                _: &str,
            ) -> std::io::Result<Option<JavaScriptModuleSource>> {
                assert_eq!(specifier, "./bindings.js");
                Ok(Some(JavaScriptModuleSource {
                    module: None,
                    url: "https://test/bindings.js".into(),
                    source: r#"
                        export let [value, , [fallback = 2], ...tail] = [1, 0, [], 4, 5];
                        export const { pair: [read, write] } = { pair: [() => value, v => value = v] };
                        export var [extra] = [3];
                    "#.into(),
                }))
            }
        }
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.EvaluateModule(
            &realm,
            r#"
                import {value, read, write, fallback, extra, tail} from './bindings.js';
                write(7);
                globalThis.result = [value, read(), fallback, extra, ...tail].join(',');
            "#,
            "https://test/root.js",
            Some(Rc::new(Loader)),
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(runtime.Evaluate(
            &realm,
            "if (result !== '7,7,2,3,4,5') throw Error(result)",
            "assert.js",
        ).Succeeded());
        assert!(runtime.CompileModule(
            &realm,
            "export const [x] = [1]; export {x};",
            "https://test/duplicate.js",
        ).is_err());
    }

    #[test]
    fn foreign_runtime_cannot_evaluate_call_or_clone_in_another_runtime_realm() {
        let mut source = QuickJsJavaScriptRuntime::new();
        let realm = source.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let value = source.Evaluate(&realm, "()=>17", "source.js");
        let function = JavaScriptFunction::new(
            value
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        let mut target = QuickJsJavaScriptRuntime::new();
        assert_eq!(
            target
                .Evaluate(&realm, "globalThis.changed=true", "foreign.js")
                .exception
                .unwrap()
                .message,
            "realm belongs to another runtime"
        );
        assert_eq!(
            target
                .Call(&realm, &function, &HostValue::default(), &[])
                .exception
                .unwrap()
                .message,
            "value is not callable in this realm"
        );
        assert_eq!(
            target
                .Clone(&realm, &HostValue::Number(1.0))
                .exception
                .unwrap()
                .message,
            "Invalid realm"
        );
        assert_eq!(
            source
                .Evaluate(&realm, "typeof changed", "check.js")
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            "undefined"
        );
    }

    #[test]
    fn parser_exception_keeps_source_location_and_runtime_stack() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let syntax = runtime
            .Evaluate(&realm, "\nlet broken = ;", "https://test/broken.js")
            .exception
            .unwrap();
        assert_eq!(syntax.kind, JavaScriptExceptionKind::kSyntaxError);
        assert_eq!(syntax.source_name, "https://test/broken.js");
        assert_eq!(syntax.line, 2);
        assert_ne!(syntax.column, usize::MAX);
        assert!(syntax.stack.contains("https://test/broken.js:2:"));
        let thrown = runtime
            .Evaluate(
                &realm,
                "function nested(){throw new TypeError('boom')}nested()",
                "https://test/call.js",
            )
            .exception
            .unwrap();
        assert_eq!(thrown.kind, JavaScriptExceptionKind::kTypeError);
        assert_eq!(thrown.message, "TypeError: boom");
        assert!(thrown.stack.contains("nested (https://test/call.js:"));
    }

    #[test]
    fn closing_during_realm_initialization_does_not_interrupt_intrinsics() {
        use std::sync::{atomic::AtomicBool, Arc};

        let mut runtime = QuickJsJavaScriptRuntime::new();
        runtime.SetTerminationSignal(Arc::new(AtomicBool::new(true)));
        let parent = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let child = runtime
            .CreateChildRealm(&parent, Rc::new(RefCell::new(EmptyHost)))
            .unwrap();
        for realm in [&child, &parent] {
            let result = runtime.Evaluate(realm, "for (let i = 0; i < 100000; ++i) {}", "loop.js");
            assert!(result.exception.is_some(), "termination must remain pending");
        }
    }

    #[test]
    fn webassembly_is_per_agent_and_installed_per_realm() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        use wasm_engine::{WasmEngine, WasmProvider, WasmiProvider};

        #[derive(Default)]
        struct CountingProvider(AtomicUsize);
        impl WasmProvider for CountingProvider {
            fn create(&self) -> Box<dyn WasmEngine> {
                self.0.fetch_add(1, Ordering::SeqCst);
                WasmiProvider.create()
            }
        }

        for enabled in [false, true] {
            let provider = Arc::new(CountingProvider::default());
            let mut runtime = QuickJsJavaScriptRuntime::with_environment(
                None,
                QuickJsEnvironment {
                    intl: IntlEnvironment { provider: None, default_time_zone: None },
                    console: None,
                    wasm: enabled.then(|| Wasm::new(provider.clone())),
                },
            );
            let parent = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
            let child = runtime.CreateChildRealm(&parent, Rc::new(RefCell::new(EmptyHost))).unwrap();
            let source = if enabled {
                r#"
                    if ("Intl" in globalThis) throw Error("unexpected Intl");
                    if (typeof Object.getOwnPropertyDescriptor(globalThis, "WebAssembly").get !== "function")
                        throw Error("WebAssembly should be lazy");
                    const api = WebAssembly;
                    if (api.seen) throw Error("shared namespace");
                    api.seen = true;
                "#
            } else {
                r#"
                    if ("WebAssembly" in globalThis) throw Error("unexpected WebAssembly");
                    if (new Uint8Array(4).byteLength !== 4) throw Error("missing typed arrays");
                "#
            };
            for (index, realm) in [&parent, &child].into_iter().enumerate() {
                let result = runtime.Evaluate(realm, source, "wasm-namespace.js");
                assert!(result.Succeeded(), "{:?}", result.exception);
                assert_eq!(provider.0.load(Ordering::SeqCst), if enabled { index } else { 0 });
                if enabled {
                    let result = runtime.Evaluate(realm, r#"
                        // (import "m" "f" (func $f (result i32)))
                        // (func (export "call") (result i32) call $f)
                        const bytes = new Uint8Array([
                            0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,2,7,1,1,109,1,102,0,0,
                            3,2,1,0,7,8,1,4,99,97,108,108,0,1,10,6,1,4,0,16,0,11
                        ]);
                        const module = new api.Module(bytes);
                        const instance = new api.Instance(module, {m: {f: () => 42}});
                        if (instance.exports.call() !== 42) throw Error("host import");
                        const memory = new api.Memory({initial: 1, maximum: 2});
                        const old = memory.buffer;
                        memory.grow(1);
                        if (old.byteLength || memory.buffer.byteLength !== 131072)
                            throw Error("memory buffer");
                    "#, "wasm-provider.js");
                    assert!(result.Succeeded(), "{:?}", result.exception);
                    assert_eq!(provider.0.load(Ordering::SeqCst), index + 1);
                }
            }
        }
    }

    #[test]
    fn intl_absent_keeps_quickjs_locale_methods() {
        let mut runtime = QuickJsJavaScriptRuntime::with_environment(
            None,
            IntlEnvironment { provider: None, default_time_zone: None },
        );
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(&realm, r#"
            const date = new Date(Date.UTC(2024, 6, 1, 12));
            JSON.stringify([
                "Intl" in globalThis, "a".localeCompare("b") < 0,
                (1234.5).toLocaleString(), date.toLocaleDateString().length > 0,
                Number.isFinite(date.getTimezoneOffset()), date.getUTCHours()
            ])
        "#, "no-intl.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result.value.Implementation::<JsValue>().unwrap().as_string().unwrap().to_string_lossy(),
            r#"[false,true,"1234.5",true,true,12]"#,
        );
    }

    #[test]
    fn intl_locale_maximizes_script_and_region() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(&realm,
            "const locale=new Intl.Locale('zh').maximize(); locale.language+':'+locale.script+':'+locale.region",
            "intl-locale.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            "zh:Hans:CN"
        );
        let result = runtime.Evaluate(&realm, r#"
            JSON.stringify([
                Intl.NumberFormat.supportedLocalesOf(['en', 'de-DE', 'zh-CN', 'zz-ZZ']),
                new Intl.NumberFormat('de-DE', {minimumFractionDigits:2, maximumFractionDigits:2}).format(1234.5),
                new Intl.NumberFormat('en', {maximumFractionDigits:0}).format(-1.5),
                new Intl.NumberFormat('de-DE', {minimumFractionDigits:2, maximumFractionDigits:2}).formatToParts(1234.5).map(({type,value}) => [type,value]),
                new Intl.NumberFormat('en').formatToParts(-Infinity).map(({type,value}) => [type,value]),
                new Intl.DateTimeFormat('en-US', {timeZone:'UTC'}).format(Date.UTC(2026,9,15)),
                new Intl.PluralRules('ar').select(2),
                new Intl.PluralRules('en', {type:'ordinal'}).select(2),
                new Intl.PluralRules('en', {minimumFractionDigits:2}).select(1)
            ])
        "#, "intl-format.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            r#"[["en","de-DE","zh-CN"],"1.234,50","-2",[["integer","1"],["group","."],["integer","234"],["decimal",","],["fraction","50"]],[["minusSign","-"],["infinity","∞"]],"10/15/2026","two","two","other"]"#
        );
    }

    #[test]
    fn intl_date_preserves_independent_field_widths() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(&realm, r#"
            const date = Date.UTC(2026, 0, 9);
            JSON.stringify(["numeric", "2-digit"].flatMap(month =>
                ["numeric", "2-digit"].map(day => {
                    const f = new Intl.DateTimeFormat("en-US",
                        { timeZone: "UTC", year: "numeric", month, day });
                    const fields = Object.fromEntries(f.formatToParts(date).map(p => [p.type, p.value]));
                    return [f.format(date), fields.month, fields.day];
                })))
        "#, "intl-date.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result.value.Implementation::<JsValue>().unwrap().as_string().unwrap().to_string_lossy(),
            r#"[["1/9/2026","1","9"],["1/09/2026","1","09"],["01/9/2026","01","9"],["01/09/2026","01","09"]]"#
        );
        let result = runtime.Evaluate(&realm, r#"
            JSON.stringify(["numeric", "2-digit"].map(hour => {
                const time = Date.UTC(2026, 0, 9, 1, 9);
                const f = new Intl.DateTimeFormat("en-US", {
                    timeZone: "UTC", month: "numeric", day: "2-digit", hour, minute: "2-digit"
                });
                const parts = Object.fromEntries(f.formatToParts(time).map(p => [p.type, p.value]));
                return [parts.month, parts.day, parts.hour, parts.minute];
            }))
        "#, "intl-time.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result.value.Implementation::<JsValue>().unwrap().as_string().unwrap().to_string_lossy(),
            r#"[["1","09","1","09"],["1","09","01","09"]]"#
        );
    }

    #[test]
    fn intl_names_and_dictionary_are_independent_of_transition_rules() {
        use icu::intl::IntlProvider;
        let evaluate = |provider| {
            let mut runtime = QuickJsJavaScriptRuntime::new().with_intl_environment(IntlEnvironment {
                default_time_zone: Some(HostTimeZone::Iana("America/New_York".into())),
                provider: Some(std::sync::Arc::new(provider)),
            });
            let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
            let result = runtime.Evaluate(&realm, r#"
                const region = fallback => new Intl.DisplayNames("en", {type:"region", fallback}).of("US");
                const words = new Intl.Segmenter("zh", {granularity:"word"});
                const zone = (month, timeZoneName) => {
                    const f = new Intl.DateTimeFormat("en", {hour:"numeric", timeZoneName});
                    const date = Date.UTC(2024, month, 1, 12);
                    const parts = f.formatToParts(date);
                    if (parts.map(p => p.value).join("") !== f.format(date)) throw Error("parts");
                    return parts.find(p => p.type === "timeZoneName").value;
                };
                JSON.stringify([region("code"), region("none"), words.segment("你好世界").containing(0).segment,
                    zone(0,"long"), zone(6,"long"), zone(6,"shortOffset")])
            "#, "intl-provider.js");
            assert!(result.Succeeded(), "{:?}", result.exception);
            result.value.Implementation::<JsValue>().unwrap().as_string().unwrap().to_string_lossy().to_string()
        };
        // A host can supply transition rules independently of localized names.
        struct FixedZone;
        impl icu::intl::TimeZoneOffsetProvider for FixedZone {
            fn offset_seconds(&self, zone: &str, _: i64) -> Option<i32> {
                (zone == "America/New_York").then_some(20_700)
            }
        }
        assert_eq!(evaluate(IntlProvider {
            time_zone_offset: std::sync::Arc::new(FixedZone),
            ..IntlProvider::minimal()
        }), r#"["US",null,"你","GMT+05:45","GMT+05:45","GMT+5:45"]"#);
        assert_eq!(evaluate(IntlProvider::minimal()),
            r#"["US",null,"你","GMT-05:00","GMT-04:00","GMT-4"]"#);
        assert_eq!(evaluate(IntlProvider::full()),
            r#"["United States","United States","你好","Eastern Standard Time","Eastern Daylight Time","GMT-4"]"#);
        assert_eq!(evaluate(IntlProvider {
            word_break: IntlProvider::full().word_break,
            ..IntlProvider::minimal()
        }), r#"["US",null,"你好","GMT-05:00","GMT-04:00","GMT-4"]"#);
    }

    #[test]
    fn intl_segmenter_exposes_utf16_segments_and_word_status() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(
            &realm,
            r#"
                const graphemes = [...new Intl.Segmenter('en').segment('A🇺🇸e\u0301')];
                const words = [...new Intl.Segmenter('en', {granularity:'word'}).segment('Hi, 42!')];
                JSON.stringify([
                    graphemes.map(x => [x.segment, x.index]),
                    words.map(x => [x.segment, x.index, x.isWordLike]),
                    new Intl.Segmenter().segment('a😀b').containing(2).segment,
                    new Intl.Segmenter('de', {granularity:'sentence'}).resolvedOptions()
                ])
            "#,
            "intl-segmenter.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            r#"[[["A",0],["🇺🇸",1],["é",5]],[["Hi",0,true],[",",2,false],[" ",3,false],["42",4,true],["!",6,false]],"😀",{"locale":"de","granularity":"sentence"}]"#
        );
    }

    #[test]
    fn binary_operands_preserve_values_before_rhs_updates() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(
            &realm,
            r#"
            JSON.stringify([
                (()=>{let n=1;return n + ++n})(),
                (()=>{var n=1;return n + ++n})(),
                (()=>{let n=2,offsets=[0,0,0,7];return n+offsets[++n]})(),
                (()=>{let n=1;return n === ++n})(),
                (()=>{let n=1;return n | (n=4)})(),
                (()=>{let n=1;return n - (n=4)})()
            ])
        "#,
            "binary-evaluation-order.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            "[3,3,9,false,5,-3]"
        );
    }

    #[test]
    fn large_bundle_register_frame_is_not_a_recursion_overflow() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let mut script = String::new();
        for i in 0..12_000 {
            script.push_str(&format!("let bundle_value_{i}={i};"));
        }
        script.push_str("bundle_value_11999");
        let result = runtime.Evaluate(&realm, &script, "large-bundle.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_number(),
            Some(11999.0)
        );
        let recursive = runtime.Evaluate(
            &realm,
            "(function recurse(){return recurse()})()",
            "recursive.js",
        );
        assert!(recursive.exception.is_some(), "recursion remains bounded");
    }

    #[test]
    fn super_method_arrow_preserves_lexical_receiver() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(&realm, "class Base { Cv(){} wa(){return ()=>a=>this;} } class Child extends Base {wa(){var a=super.wa();return b=>a(b);}} const child=new Child; child.wa()()(0) === child && (()=>{const o={make(){return ()=>()=>()=>this;}};return o.make()()()()===o})() && (()=>{function f(){return ()=>()=>this};const o={};return f.call(o)()()===o})()", "lexical-receiver.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
    }

    #[test]
    fn structured_clone_preserves_graph_and_rejects_executables() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let original = runtime.Evaluate(&realm, "(()=>{let buffer=new ArrayBuffer(8);let bytes=new Uint8Array(buffer);bytes[3]=42;let a={bytes,view:new DataView(buffer),date:new Date(123),regex:/abc/gi,sparse:new Array(3)};a.self=a;a.map=new Map([[a,new Set([a])]]);a.sparse[2]=a;return a})()", "clone-input.js");
        let cloned = runtime.Clone(&realm, &HostValue::JavaScriptValue(original.value));
        assert!(cloned.exception.is_none(), "{:?}", cloned.exception);
        let check = runtime.Evaluate(&realm, "a=>a.self===a && a.map.get(a).has(a) && a.bytes[3]===42 && a.view.buffer===a.bytes.buffer && a.date.getTime()===123 && a.regex.source==='abc' && a.regex.flags==='gi' && !(0 in a.sparse) && a.sparse[2]===a", "clone-check.js");
        let function = JavaScriptFunction::new(
            check
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        let checked = runtime.Call(&realm, &function, &HostValue::default(), &[cloned.value]);
        assert_eq!(
            checked
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
        for source in [
            "()=>{}",
            "Symbol('x')",
            "new WeakMap()",
            "new Proxy({}, {})",
            "({nested:()=>{}})",
        ] {
            let value = runtime.Evaluate(&realm, source, "not-cloneable.js");
            assert!(
                runtime
                    .Clone(&realm, &HostValue::JavaScriptValue(value.value))
                    .exception
                    .is_some(),
                "{source}"
            );
        }
    }

    struct EmptyHost;
    impl JavaScriptHostBindings for EmptyHost {
        fn GlobalNames(&self) -> Vec<String> {
            Vec::new()
        }
        fn Invoke(&mut self, _call: &HostCall<'_>) -> HostResult {
            HostResult::default()
        }
    }

    #[test]
    fn child_context_can_initialize_synchronously_during_parent_host_call() {
        struct FrameHost(Rc<RefCell<Option<JavaScriptRealm>>>);
        impl JavaScriptHostBindings for FrameHost {
            fn GlobalNames(&self) -> Vec<String> {
                vec!["childWindow".into()]
            }
            fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
                if call.member == "childWindow" && call.operation == HostOperation::kGet {
                    return HostResult {
                        value: HostValue::Method(HostMethodRef {
                            receiver: 0,
                            name: "childWindow".into(),
                        }),
                        ..Default::default()
                    };
                }
                HostResult::default()
            }
            fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
                if call.member != "childWindow" || call.operation != HostOperation::kCall {
                    return None;
                }
                let slot = self.0.clone();
                Some(Box::new(move |runtime| {
                    let realm = runtime
                        .CreateChildRealm(Rc::new(RefCell::new(EmptyHost)))
                        .unwrap();
                    let mut result = HostResult::default();
                    runtime.WithRealm(&realm, &mut |child| {
                        result = child.EvaluateClassicScript(
                            &"var marker={}; var jobs=[]; Promise.resolve().then(()=>jobs.push('child'));".encode_utf16().collect::<Vec<_>>(),
                            "test:initial-about-blank",
                        );
                        assert!(result.exception.is_none() && result.thrown.is_none());
                        result.value = child.GlobalObject();
                    }).unwrap();
                    *slot.borrow_mut() = Some(realm);
                    result
                }))
            }
        }
        let child = Rc::new(RefCell::new(None));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let parent = runtime.CreateRealm(Rc::new(RefCell::new(FrameHost(child.clone()))));
        let result = runtime.Evaluate(&parent, r#"
            var child=childWindow();
            if(child===globalThis || child.Array===Array || !(new child.Array instanceof child.Array))
                throw Error('child global or intrinsic identity');
            child.marker.parent=globalThis;
            if(child.marker.parent!==globalThis || child.jobs.length!==0)
                throw Error('identity or premature child microtask');
            Promise.resolve().then(()=>child.jobs.push('parent'));
        "#, "test:parent-host-reentry");
        assert!(result.Succeeded(), "{:?}", result.exception);
        runtime.PerformMicrotaskCheckpoint();
        let result = runtime.Evaluate(
            &parent,
            "if(child.jobs.join(',')!=='child,parent')throw Error(child.jobs);",
            "test:shared-agent-checkpoint",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        let mut visits = 0;
        runtime.for_each_agent_heap(|_| visits += 1);
        assert_eq!(visits, 1, "a child frame shares its parent's heap");
        runtime.CollectGarbage();
        let result = runtime.Evaluate(
            child.borrow().as_ref().unwrap(),
            "if(marker.parent.child!==globalThis)throw Error('child lifetime');",
            "test:child-gc-identity",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn modules_preserve_live_bindings_cycles_cache_meta_and_checkpoint_order() {
        use crate::javascript_runtime::{JavaScriptModuleResolver, JavaScriptModuleSource};
        struct Loader(RefCell<Vec<(String, String)>>);
        impl JavaScriptModuleResolver for Loader {
            fn ResolveModule(
                &self,
                specifier: &str,
                referrer: &str,
            ) -> std::io::Result<Option<JavaScriptModuleSource>> {
                self.0
                    .borrow_mut()
                    .push((specifier.into(), referrer.into()));
                let (url, source) = match specifier {
                    "a" => (
                        "https://test/a.js",
                        "import {getB} from 'b'; export let a=2; export function change(){a=7}; export const read=()=>getB()+a; globalThis.order.push('a:'+import.meta.url);",
                    ),
                    "b" => (
                        "https://test/b.js",
                        "import {a} from 'a'; export function getB(){return a*3}; globalThis.order.push('b');",
                    ),
                    _ => return Ok(None),
                };
                Ok(Some(JavaScriptModuleSource {
                    module: None,
                    url: url.into(),
                    source: source.into(),
                }))
            }
        }
        let loader = Rc::new(Loader(RefCell::new(Vec::new())));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(runtime
            .Evaluate(
                &realm,
                "var order=[]; Promise.resolve().then(()=>order.push('queued'));",
                "classic"
            )
            .Succeeded());
        let result=runtime.EvaluateModule(&realm,
            "import {read,change} from 'a'; order.push('root:'+import.meta.url); if(read()!==8)throw Error('cycle');change();if(read()!==28)throw Error('live binding');Promise.resolve().then(()=>order.push('module-job'));",
            "https://test/root.js",Some(loader.clone()));
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(runtime.Evaluate(&realm,"if(order.join('|')!=='b|a:https://test/a.js|root:https://test/root.js')throw Error(order.join('|'))", "before-checkpoint").Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        assert!(runtime.TakePendingExceptions(&realm).is_empty());
        assert!(runtime
            .Evaluate(
                &realm,
                "if(order.slice(-2).join('|')!=='queued|module-job')throw Error(order.join('|'))",
                "after-checkpoint"
            )
            .Succeeded());
        let count = loader.0.borrow().len();
        assert!(runtime
            .EvaluateModule(
                &realm,
                "throw Error('must reuse compiled root')",
                "https://test/root.js",
                Some(loader.clone())
            )
            .Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        assert_eq!(loader.0.borrow().len(), count);
        let result = runtime.EvaluateModule(
            &realm,
            "import 'absent'",
            "https://test/missing.js",
            Some(loader.clone()),
        );
        assert_eq!(
            result.exception.unwrap().message,
            "TypeError: Unresolved module import: absent from https://test/missing.js"
        );
        runtime.PerformMicrotaskCheckpoint();
        assert!(
            runtime.TakePendingExceptions(&realm).is_empty(),
            "internal graph promise must not report a second error"
        );
        assert!(runtime
            .EvaluateModule(
                &realm,
                "await Promise.resolve(); order.push('awaited');",
                "https://test/await.js",
                Some(loader)
            )
            .Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        assert!(runtime.TakePendingExceptions(&realm).is_empty());
        assert!(runtime.Evaluate(&realm,"if(order.at(-1)!=='awaited')throw Error('top-level await');import('ignored').catch(e=>order.push(e.message));", "dynamic").Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        // A classic script's import() reaches the realm's module map, which
        // keeps the last module evaluation's resolver (Blink
        // Modulator::From(script_state)); this resolver starts no dynamic
        // fetches, so the request is unresolved rather than unsupported.
        assert!(runtime
            .Evaluate(
                &realm,
                "if(order.at(-1)!=='Unresolved dynamic module import: ignored')throw Error(order.at(-1))",
                "dynamic-result"
            )
            .Succeeded());
        let mut foreign = QuickJsJavaScriptRuntime::new();
        assert_eq!(
            foreign
                .EvaluateModule(&realm, "", "foreign", None)
                .exception
                .unwrap()
                .message,
            "realm belongs to another runtime"
        );
    }

    #[test]
    fn embedding_module_policy_preserves_coercion_order_and_distinct_rejections() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(
            &realm,
            r#"
            var order=[];
            var specifier={toString(){order.push('coerce');return 'missing'}};
            import(specifier).catch(e=>order.push(e.message));
            Promise.resolve().then(()=>order.push('following'));
            var bad={toString(){throw new Error('coercion failed')}};
            var returned;
            try { returned=import(bad); order.push('returned-promise'); }
            catch(e) { throw new Error('dynamic import synchronously threw'); }
            if(!(returned instanceof Promise)) throw new Error('not a Promise');
            returned.catch(e=>order.push(e.message));
            import('missing',{with:{type:42}}).catch(e=>order.push(e.name));
            Promise.reject('same'); Promise.reject('same');
        "#,
            "policy.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        runtime.PerformMicrotaskCheckpoint();
        let errors = runtime.TakePendingExceptions(&realm);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors
            .iter()
            .all(|error| error.message == "Unhandled rejection: same"));
        let result = runtime.Evaluate(&realm,
            "if(order.join('|')!=='coerce|returned-promise|Not supported|following|coercion failed|TypeError')throw Error(order.join('|'))",
            "policy-check.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        let result = runtime.EvaluateModule(
            &realm,
            "throw new Error('module rejection');",
            "https://test/throws.js",
            None,
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        runtime.PerformMicrotaskCheckpoint();
        let errors = runtime.TakePendingExceptions(&realm);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(
            errors[0].message,
            "Unhandled rejection: Error: module rejection"
        );
    }

    #[test]
    fn dynamic_import_waits_for_host_graph_and_resolves_namespace() {
        use crate::javascript_runtime::{JavaScriptModuleResolver, JavaScriptModuleSource};
        struct DynamicLoader {
            available: std::cell::Cell<bool>,
        }
        impl JavaScriptModuleResolver for DynamicLoader {
            fn ResolveModule(
                &self,
                specifier: &str,
                _referrer: &str,
            ) -> std::io::Result<Option<JavaScriptModuleSource>> {
                if specifier != "./chunk.js" || !self.available.get() {
                    return Ok(None);
                }
                Ok(Some(JavaScriptModuleSource {
                    module: None,
                    url: "https://test/chunk.js".into(),
                    source: "export const answer=42".into(),
                }))
            }
            fn RequestDynamicModule(
                &self,
                specifier: &str,
                _referrer: &str,
            ) -> std::io::Result<Option<String>> {
                Ok((specifier == "./chunk.js").then(|| "https://test/chunk.js".into()))
            }
            fn PollDynamicModule(
                &self,
                url: &str,
            ) -> std::io::Result<Option<JavaScriptModuleSource>> {
                if url != "https://test/chunk.js" || !self.available.get() {
                    return Ok(None);
                }
                Ok(Some(JavaScriptModuleSource {
                    module: None,
                    url: url.into(),
                    source: "export const answer=42".into(),
                }))
            }
        }
        let loader = Rc::new(DynamicLoader {
            available: std::cell::Cell::new(false),
        });
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.EvaluateModule(
            &realm,
            "globalThis.dynamicAnswer='pending'; import('./chunk.js').then(m=>dynamicAnswer=m.answer)",
            "https://test/root.js",
            Some(loader.clone()),
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        runtime.PerformMicrotaskCheckpoint();
        assert!(runtime
            .Evaluate(&realm, "dynamicAnswer==='pending'", "pending-check.js")
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_boolean()
            .unwrap());
        loader.available.set(true);
        runtime.PerformMicrotaskCheckpoint();
        assert!(runtime
            .Evaluate(&realm, "dynamicAnswer===42", "resolved-check.js")
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_boolean()
            .unwrap());
    }

    #[test]
    fn module_loading_prepares_direct_requests_first_and_retries_failed_graphs() {
        use crate::javascript_runtime::{JavaScriptModuleResolver, JavaScriptModuleSource};
        struct Loader {
            requests: RefCell<Vec<String>>,
            available: std::cell::Cell<bool>,
        }
        impl JavaScriptModuleResolver for Loader {
            fn ResolveModule(
                &self,
                specifier: &str,
                _referrer: &str,
            ) -> std::io::Result<Option<JavaScriptModuleSource>> {
                self.requests.borrow_mut().push(specifier.into());
                let source = match specifier {
                    "a" => "import 'leaf'; globalThis.order.push('a');",
                    "b" => "globalThis.order.push('b');",
                    "leaf" => "globalThis.order.push('leaf');",
                    "retry" if !self.available.get() => {
                        return Err(std::io::Error::other("not yet available"));
                    }
                    "retry" => "globalThis.order.push('retry');",
                    _ => return Ok(None),
                };
                Ok(Some(JavaScriptModuleSource {
                    module: None,
                    url: format!("https://test/{specifier}.js"),
                    source: source.into(),
                }))
            }
        }
        let loader = Rc::new(Loader {
            requests: RefCell::new(Vec::new()),
            available: std::cell::Cell::new(false),
        });
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(runtime
            .Evaluate(&realm, "var order=[]", "initial.js")
            .Succeeded());
        let result = runtime.EvaluateModule(
            &realm,
            "import 'a'; import 'b';",
            "https://test/root.js",
            Some(loader.clone()),
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(*loader.requests.borrow(), ["a", "b", "leaf"]);
        let failed = runtime.EvaluateModule(
            &realm,
            "import 'retry'; order.push('root-retry');",
            "https://test/retry-root.js",
            Some(loader.clone()),
        );
        assert_eq!(
            failed.exception.unwrap().message,
            "TypeError: Failed to load module retry from https://test/retry-root.js: not yet available"
        );
        loader.available.set(true);
        let result = runtime.EvaluateModule(
            &realm,
            "throw Error('cached source must be used')",
            "https://test/retry-root.js",
            Some(loader.clone()),
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        let result = runtime.Evaluate(
            &realm,
            "if(order.join('|')!=='leaf|a|b|retry|root-retry')throw Error(order.join('|'))",
            "retry-check.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            *loader.requests.borrow(),
            ["a", "b", "leaf", "retry", "retry"]
        );
        // The realm's module map (Blink Modulator::From(script_state)) keeps
        // the resolver the last module evaluation installed, so a later
        // import() from any script of the realm reaches it (see
        // JavaScriptRuntime::EnsureModuleResolver). It holds that one
        // resolver only: the next evaluation's loader replaces and releases it.
        let weak = Rc::downgrade(&loader);
        drop(loader);
        assert!(
            weak.upgrade().is_some(),
            "the realm's module map serves import() after the evaluation"
        );
        let result = runtime.EvaluateModule(&realm, "", "https://test/release.js", None);
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(
            weak.upgrade().is_none(),
            "a replaced host loader is retained by nothing else"
        );
        runtime.PerformMicrotaskCheckpoint();
        assert!(runtime.TakePendingExceptions(&realm).is_empty());
    }

    #[test]
    fn checkpoint_reports_uncaught_callbacks_and_only_unhandled_rejections_per_realm() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let other = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(runtime.Evaluate(&realm,
            "var order = []; var handled = Promise.reject('handled');\
             Promise.resolve().then(() => handled.catch(() => {}));\
             Promise.resolve().then(() => { order.push('promise'); throw new Error('unhandled'); });",
            "jobs.js").Succeeded());
        assert!(runtime
            .Evaluate(&other, "Promise.reject('other realm')", "other.js")
            .Succeeded());
        let throwing = runtime.Evaluate(
            &realm,
            "() => { order.push('throwing'); throw new TypeError('callback failure'); }",
            "jobs.js",
        );
        let callback = JavaScriptFunction::new(
            throwing
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        assert!(runtime.EnqueueMicrotask(&realm, &callback).Succeeded());
        let mut foreign_runtime = QuickJsJavaScriptRuntime::new();
        assert!(!foreign_runtime
            .EnqueueMicrotask(&realm, &callback)
            .Succeeded());
        assert!(foreign_runtime.TakePendingExceptions(&realm).is_empty());
        let following = runtime.Evaluate(&realm, "() => order.push('following')", "jobs.js");
        let callback = JavaScriptFunction::new(
            following
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        assert!(runtime.EnqueueMicrotask(&realm, &callback).Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        let errors = runtime.TakePendingExceptions(&realm);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].message.contains("callback failure"));
        assert_eq!(errors[0].kind, JavaScriptExceptionKind::kRuntimeError);
        assert_eq!(errors[1].message, "Unhandled rejection: Error: unhandled");
        assert!(runtime.TakePendingExceptions(&realm).is_empty());
        let errors = runtime.TakePendingExceptions(&other);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "Unhandled rejection: other realm");
        let order = runtime.Evaluate(&realm, "order.join(',')", "jobs.js");
        assert_eq!(
            order
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            "promise,throwing,following"
        );
    }

    #[test]
    fn realm_evaluation_function_call_and_microtask_checkpoint() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let result = runtime.Evaluate(
            &realm,
            "let total = 1; Promise.resolve().then(() => total = 7); total",
            "test.js",
        );
        assert!(result.Succeeded());
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_number(),
            Some(1.0)
        );
        runtime.PerformMicrotaskCheckpoint();
        let result = runtime.Evaluate(&realm, "total", "test.js");
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_number(),
            Some(7.0)
        );
        let function = runtime.Evaluate(&realm, "(x) => x + total", "test.js");
        let object = function
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_object()
            .unwrap();
        let function = JavaScriptFunction::new(object.clone());
        let called = runtime.Call(
            &realm,
            &function,
            &HostValue::Object(HostObjectRef { id: 0 }),
            &[HostValue::Number(5.0)],
        );
        assert_eq!(
            called
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_number(),
            Some(12.0)
        );
        let same_function = JavaScriptFunction::new(object.clone());
        assert!(function == same_function);
    }

    struct TestDom {
        class_name: Rc<RefCell<String>>,
        dynamic_global: Rc<RefCell<String>>,
    }

    impl JavaScriptHostBindings for TestDom {
        fn GlobalNames(&self) -> Vec<String> {
            vec![
                "document".to_owned(),
                "dynamic".to_owned(),
                "fallback".to_owned(),
            ]
        }

        fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
            let value = match (call.receiver, call.operation, call.member) {
                (0, HostOperation::kGet, "document") => HostValue::Object(HostObjectRef { id: 1 }),
                (0, HostOperation::kGet, "dynamic") => {
                    HostValue::String(self.dynamic_global.borrow().clone())
                }
                (1, HostOperation::kGet, "querySelector") => HostValue::Method(HostMethodRef {
                    receiver: 1,
                    name: "querySelector".into(),
                }),
                (1, HostOperation::kCall, "querySelector") => {
                    HostValue::Object(HostObjectRef { id: 2 })
                }
                (2, HostOperation::kGet, "className") => {
                    HostValue::String(self.class_name.borrow().clone())
                }
                (2, HostOperation::kSet, "className") => {
                    if let [HostValue::String(value)] = call.arguments {
                        *self.class_name.borrow_mut() = value.clone();
                    }
                    HostValue::default()
                }
                _ => {
                    return HostResult {
                        handled: false,
                        ..Default::default()
                    };
                }
            };
            HostResult {
                value,
                ..Default::default()
            }
        }
    }

    #[test]
    fn host_objects_keep_identity_and_route_properties_methods_and_expandos() {
        let class_name = Rc::new(RefCell::new(String::from("before")));
        let dynamic_global = Rc::new(RefCell::new(String::from("first")));
        let host = Rc::new(RefCell::new(TestDom {
            class_name: class_name.clone(),
            dynamic_global: dynamic_global.clone(),
        }));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let script = "const a = document.querySelector('#x');\
                      const b = document.querySelector('#x');\
                      a.className = 'after'; a.extra = 7;\
                      a === b && b.className === 'after' && b.extra === 7";
        let result = runtime.Evaluate(&realm, script, "host.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
        assert_eq!(&*class_name.borrow(), "after");
        let long = runtime.Evaluate(
            &realm,
            "document.querySelector('#x').className = 'x'.repeat(4096)+' '+'y'.repeat(4096)",
            "host-rope.js",
        );
        assert!(long.Succeeded(), "{:?}", long.exception);
        assert_eq!(
            &*class_name.borrow(),
            &format!("{} {}", "x".repeat(4096), "y".repeat(4096))
        );
        assert_eq!(
            long.value
                .Implementation::<JsValue>()
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            *class_name.borrow()
        );
        let result = runtime.Evaluate(
            &realm,
            "Reflect = null; const c = document.querySelector('#x'); c.another = 11; c.another",
            "host.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_number(),
            Some(11.0)
        );
        *dynamic_global.borrow_mut() = String::from("second");
        let result = runtime.Evaluate(
            &realm,
            "dynamic === 'second' && (fallback = 5) === 5 && fallback === 5",
            "host.js",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
    }
}

#[cfg(test)]
mod loading_wrapper_timing {
    use super::*;
    struct EmptyHost;
    impl JavaScriptHostBindings for EmptyHost {
        fn GlobalNames(&self) -> Vec<String> {
            vec![]
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult::default()
        }
    }
    #[test]
    #[ignore = "manual Debug DOM wrapper identity scaling"]
    fn profile_loading_wrapper_identity() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        realm.WithImplementation::<QuickJsRealm,_>(|r| {
            let create = std::time::Instant::now();
            for id in 1..=6000 { to_js(&mut r.context,&r.state,&HostValue::Object(HostObjectRef{id})).unwrap(); }
            eprintln!("wrapper-create-bench count=6000 ms={:.3}",create.elapsed().as_secs_f64()*1000.0);
            let started = std::time::Instant::now();
            for i in 0..20000 {
                let id = 1 + (i*997)%6000;
                let js = to_js(&mut r.context,&r.state,&HostValue::Object(HostObjectRef{id})).unwrap();
                assert!(matches!(from_js(&js,&r.context,&r.state),HostValue::Object(HostObjectRef{id: actual}) if actual==id));
            }
            eprintln!("wrapper-identity-bench calls=20000 ms={:.3}",started.elapsed().as_secs_f64()*1000.0);
        }).unwrap();
    }
}

#[cfg(test)]
mod wrapper_identity_tests {
    use super::*;
    struct Host {
        prototypes: Rc<Cell<usize>>,
        source: Option<Rc<dyn HostObjectTraceSource>>,
    }
    impl JavaScriptHostBindings for Host {
        fn ObjectTraceSource(&self) -> Option<Rc<dyn HostObjectTraceSource>> {
            self.source.clone()
        }
        fn GlobalNames(&self) -> Vec<String> {
            vec![]
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult {
                handled: false,
                ..Default::default()
            }
        }
        fn UsesOrdinaryProperties(&self, id: HostObjectId) -> bool {
            id == 17
        }
        fn PrototypeFor(&mut self, _: HostObjectId) -> HostResult {
            self.prototypes.set(self.prototypes.get() + 1);
            HostResult {
                handled: true,
                value: HostValue::Null(Default::default()),
                ..Default::default()
            }
        }
    }
    #[test]
    fn host_identity_survives_fresh_js_handles_and_is_scoped_to_each_realm() {
        let calls = Rc::new(Cell::new(0));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(Host {
            prototypes: calls.clone(),
            source: None,
        })));
        let js = realm
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let expected = to_js(
                    &mut r.context,
                    &r.state,
                    &HostValue::Object(HostObjectRef { id: 17 }),
                )
                .unwrap();
                assert!(
                    !r.context.is_proxy(&expected),
                    "ordinary wrapper needs no host traps"
                );
                for id in 100..1100 {
                    let intercepted = to_js(
                        &mut r.context,
                        &r.state,
                        &HostValue::Object(HostObjectRef { id }),
                    )
                    .unwrap();
                    assert!(
                        r.context.is_proxy(&intercepted),
                        "exotic host semantics stay intercepted"
                    );
                }
                let global = r.context.global();
                r.context
                    .define_value(&global, "wrapper", expected.clone(), PropFlags::C_W_E);
                let fresh = r.context.eval("wrapper").unwrap();
                assert!(Value::strict_equals(&expected, &fresh));
                assert!(matches!(
                    from_js(&fresh, &r.context, &r.state),
                    HostValue::Object(HostObjectRef { id: 17 })
                ));
                for _ in 0..10 {
                    let again = to_js(
                        &mut r.context,
                        &r.state,
                        &HostValue::Object(HostObjectRef { id: 17 }),
                    )
                    .unwrap();
                    assert!(Value::strict_equals(&again, &fresh));
                }
                assert_eq!(
                    calls.get(),
                    1001,
                    "prototype installation occurs once per wrapper"
                );
                expected
            })
            .unwrap();
        let second = runtime.CreateRealm(Rc::new(RefCell::new(Host {
            prototypes: calls.clone(),
            source: None,
        })));
        second
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let local = to_js(
                    &mut r.context,
                    &r.state,
                    &HostValue::Object(HostObjectRef { id: 17 }),
                )
                .unwrap();
                assert!(!Value::strict_equals(&js, &local));
                assert!(
                    matches!(
                        from_js(&js, &r.context, &r.state),
                        HostValue::JavaScriptValue(_)
                    ),
                    "foreign identity must not be treated as a local host object"
                );
                assert!(matches!(
                    from_js(&local, &r.context, &r.state),
                    HostValue::Object(HostObjectRef { id: 17 })
                ));
            })
            .unwrap();

        struct TraceSource(RefCell<Vec<HostObjectTraceChange>>);
        impl HostObjectTraceSource for TraceSource {
            fn TakeChanges(&self) -> Vec<HostObjectTraceChange> {
                std::mem::take(&mut *self.0.borrow_mut())
            }
        }
        use HostObjectTraceChange as C;
        let source = Rc::new(TraceSource(RefCell::new(vec![
            C::Object { id: 17 },
            C::Root {
                id: 17,
                reason: 0,
                rooted: true,
            },
        ])));
        let managed = runtime.CreateRealm(Rc::new(RefCell::new(Host {
            prototypes: calls,
            source: Some(source.clone()),
        })));
        managed
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let value = to_js(
                    &mut r.context,
                    &r.state,
                    &HostValue::Object(HostObjectRef { id: 17 }),
                )
                .unwrap();
                let weak = WeakObject::new(value.as_object().unwrap());
                drop(value);
                source.0.borrow_mut().push(C::Root {
                    id: 17,
                    reason: 0,
                    rooted: false,
                });
                let scope = SynchronizeHostGraph(&mut r.context, &r.state).unwrap();
                assert!(
                    weak.upgrade().is_some(),
                    "former host root died before callback/return conversion"
                );
                drop(scope);
                assert!(
                    weak.upgrade().is_none(),
                    "former host root survived its conversion scope"
                );
                source.0.borrow_mut().extend([
                    C::Root {
                        id: 19,
                        reason: 0,
                        rooted: true,
                    },
                    C::Reference {
                        owner: 19,
                        slot: 1,
                        target: Some(17),
                    },
                ]);
                let value = to_js(
                    &mut r.context,
                    &r.state,
                    &HostValue::Object(HostObjectRef { id: 17 }),
                )
                .unwrap();
                let weak = WeakObject::new(value.as_object().unwrap());
                drop(value);
                source.0.borrow_mut().push(C::Reference {
                    owner: 19,
                    slot: 1,
                    target: None,
                });
                let scope = SynchronizeHostGraph(&mut r.context, &r.state).unwrap();
                assert!(
                    weak.upgrade().is_some(),
                    "removed host edge died before return conversion"
                );
                drop(scope);
                assert!(
                    weak.upgrade().is_none(),
                    "removed host edge survived its conversion scope"
                );
            })
            .unwrap();
    }
}

#[cfg(test)]
mod exception_loading_timing {
    use super::*;
    struct Host;
    impl JavaScriptHostBindings for Host {
        fn GlobalNames(&self) -> Vec<String> {
            vec![]
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult::default()
        }
    }
    #[test]
    #[ignore = "manual Debug caught exception diagnostics on a minified source"]
    fn profile_caught_exceptions_in_large_source() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(Host)));
        let mut source = format!("/*{}*/", "p".repeat(100_000));
        source.push_str("for(let i=0;i<300;i++){try{null.missing()}catch(e){}}");
        let started = std::time::Instant::now();
        assert!(runtime.Evaluate(&realm, &source, "minified.js").Succeeded());
        eprintln!(
            "caught-exception-bench bytes={} throws=300 ms={:.3}",
            source.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
}

#[cfg(test)]
mod vm_loading_timing {
    use super::*;
    struct Host;
    impl JavaScriptHostBindings for Host {
        fn GlobalNames(&self) -> Vec<String> {
            vec![]
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult::default()
        }
    }
    #[test]
    #[ignore = "manual Debug VM straight-line CFG timing"]
    fn profile_vm_basic_blocks() {
        let mut runtime = QuickJsJavaScriptRuntime::default();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(Host)));
        let started = std::time::Instant::now();
        let result=runtime.Evaluate(&realm,"function step(x){return x*3+1;}var sum=0;for(var i=0;i<200000;i++)sum+=step(i%100);if(sum!==29900000)throw Error(sum);","fixture:vm-blocks");
        assert!(result.Succeeded(), "{:?}", result.exception);
        eprintln!(
            "vm-basic-blocks-bench ms={:.3}",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
}
#[cfg(test)]
mod background_module_tests {
    use super::*;
    struct EmptyHost;
    impl JavaScriptHostBindings for EmptyHost {
        fn GlobalNames(&self) -> Vec<String> {
            vec![]
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult::default()
        }
    }
    #[test]
    fn script_preload_is_adopted_once_without_early_execution() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let source = Arc::new("globalThis.runs = (globalThis.runs || 0) + 1;".to_owned());
        runtime.PreloadClassicScript(&realm, &source, "used.js");
        runtime.PreloadClassicScript(&realm, &source, "unused.js");
        assert!(runtime.PrepareSharedClassicScript(&realm, &source, "used.js"));
        runtime.ClearUnusedClassicPreloads(&realm);
        assert_eq!(runtime.prepared_classic_scripts.len(), 1);
        assert!(runtime.Evaluate(&realm, "if ('runs' in globalThis) throw 1", "before.js").Succeeded());
        assert!(runtime.Evaluate(&realm, &source, "used.js").Succeeded());
        assert!(runtime.Evaluate(&realm, "if (runs !== 1) throw 1", "after.js").Succeeded());
        assert!(runtime.prepared_classic_scripts.is_empty());
    }

    #[test]
    fn external_classic_preparation_shares_text_and_distinguishes_replaced_sources() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let name = "external.js";
        let first = Arc::new("globalThis.value=1;".to_owned());
        let second = Arc::new("globalThis.value=2;".to_owned());
        for source in [&first, &second] {
            assert!(!runtime.PrepareSharedClassicScript(&realm, source, name));
            let job = runtime.prepared_classic_scripts.last().unwrap();
            assert!(Arc::ptr_eq(&job.worker.source, source));
            // The default inline executor has completed by the next poll.
            assert!(runtime.PrepareSharedClassicScript(&realm, source, name));
        }
        assert_eq!(runtime.prepared_classic_scripts.len(), 2);
        assert!(runtime.Evaluate(&realm, &second, name).Succeeded());
        assert!(runtime.Evaluate(&realm, "if(value!==2)throw Error(value)", "check.js").Succeeded());
        // A distinct allocation with the same text can consume the first job.
        assert!(runtime.Evaluate(&realm, &first.to_string(), name).Succeeded());
        assert!(runtime.prepared_classic_scripts.is_empty());
    }

    #[test]
    fn external_classic_preparation_preserves_owner_bindings_and_exceptions() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(runtime
            .Evaluate(&realm, "globalThis.counter=0;let existing=41;", "owner.js")
            .Succeeded());
        let prepare = |runtime: &mut QuickJsJavaScriptRuntime, source: &str, name: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !runtime.PrepareClassicScript(&realm, source, name) {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let source = "counter++;globalThis.answer=existing+1;";
        prepare(&mut runtime, source, "external.js");
        assert!(runtime
            .Evaluate(
                &realm,
                "if(counter!==0)throw Error('prepare executed code')",
                "check.js"
            )
            .Succeeded());
        assert!(runtime.Evaluate(&realm, source, "external.js").Succeeded());
        assert!(runtime
            .Evaluate(
                &realm,
                "if(counter!==1||answer!==42)throw Error('owner bindings lost')",
                "check.js"
            )
            .Succeeded());
        let throwing = "counter++;throw new Error('compiled classic failure')";
        prepare(&mut runtime, throwing, "throwing.js");
        let error = runtime
            .Evaluate(&realm, throwing, "throwing.js")
            .exception
            .unwrap();
        assert!(error.message.contains("compiled classic failure"));
        assert_eq!(error.source_name, "throwing.js");
        assert!(runtime
            .Evaluate(
                &realm,
                "if(counter!==2)throw Error('script reran')",
                "check.js"
            )
            .Succeeded());
        let duplicate = "let existing=2;";
        prepare(&mut runtime, duplicate, "duplicate.js");
        assert!(!runtime
            .Evaluate(&realm, duplicate, "duplicate.js")
            .Succeeded());
        let malformed = "const = ;";
        prepare(&mut runtime, malformed, "syntax.js");
        assert!(!runtime.Evaluate(&realm, malformed, "syntax.js").Succeeded());
    }
    fn finish_background_compilation(
        runtime: &mut QuickJsJavaScriptRuntime,
        realm: &JavaScriptRealm,
        job: &mut JavaScriptModuleCompilationJob,
    ) -> Result<JavaScriptModuleCompilation, JavaScriptException> {
        let (sender, receiver) = std::sync::mpsc::channel();
        runtime.SetModuleCompilationWake(Some(std::sync::Arc::new(move || {
            let _ = sender.send(());
        })));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            match runtime.PollCompileModule(realm, job) {
                JavaScriptModuleCompilationPoll::Ready(result) => return result,
                JavaScriptModuleCompilationPoll::Pending => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "compiler worker did not finish"
                    );
                    // The callback may have been installed after completion;
                    // bounded polling also handles that harmless race.
                    let _ = receiver.recv_timeout(std::time::Duration::from_millis(10));
                }
            }
        }
    }
    #[test]
    fn background_module_preserves_compile_only_import_meta_and_microtask_order() {
        let mut runtime = QuickJsJavaScriptRuntime::with_max_stack_size(8 * 1024 * 1024);
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(runtime
            .Evaluate(
                &realm,
                "globalThis.order=[];Promise.resolve().then(()=>order.push('queued'));",
                "classic.js"
            )
            .Succeeded());
        let mut job = runtime.BeginCompileModule(&realm,
            "order.push('module:'+import.meta.url);Promise.resolve().then(()=>order.push('module-job'));",
            "https://test/background.js", ScriptSourceLocationType::kExternalFile).expect("compiler worker");
        let compiled = finish_background_compilation(&mut runtime, &realm, &mut job).unwrap();
        assert!(compiled.requests.is_empty());
        assert_eq!(
            runtime
                .Evaluate(&realm, "order.length", "check.js")
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_f64(),
            Some(0.0)
        );
        assert!(runtime
            .EvaluateCompiledModule(&realm, &compiled.module, "https://test/background.js", None)
            .Succeeded());
        assert!(runtime
            .Evaluate(
                &realm,
                "if(order.join('|')!=='module:https://test/background.js')throw Error(order);",
                "check.js"
            )
            .Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        assert!(runtime.Evaluate(&realm,
            "if(order.join('|')!=='module:https://test/background.js|queued|module-job')throw Error(order);", "check.js").Succeeded());
        assert!(matches!(
            runtime.PollCompileModule(&realm, &mut job),
            JavaScriptModuleCompilationPoll::Ready(Err(_))
        ));
    }
    #[test]
    fn background_module_metadata_survives_worker_heap_disposal_and_nested_throw() {
        let source = "const smile='😀';\nfunction inner(){\n const innerSmile='😀'; throw new Error('nested');\n}\nfunction outer(){inner()}\nglobalThis.throwNested=outer;";
        let name = "https://test/background-location.js";
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let ordinary = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let background = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let direct = runtime.CompileModule(&ordinary, source, name).unwrap();
        let mut job = runtime
            .BeginCompileModule(&background, source, name, ScriptSourceLocationType::kExternalFile)
            .unwrap();
        let transferred =
            finish_background_compilation(&mut runtime, &background, &mut job).unwrap();
        // Outcome is sent only after the fresh worker runtime/context are freed.
        assert!(runtime
            .EvaluateCompiledModule(&ordinary, &direct.module, name, None)
            .Succeeded());
        assert!(runtime
            .EvaluateCompiledModule(&background, &transferred.module, name, None)
            .Succeeded());
        runtime.PerformMicrotaskCheckpoint();
        // Module evaluation returns a promise. Invoke the installed nested
        // function at the same ordinary script boundary in both owner realms.
        let expected = runtime
            .Evaluate(&ordinary, "throwNested()", "nested-call.js")
            .exception
            .unwrap();
        let actual = runtime
            .Evaluate(&background, "throwNested()", "nested-call.js")
            .exception
            .unwrap();
        assert_eq!(
            (
                actual.kind,
                actual.message,
                actual.source_name,
                actual.line,
                actual.column,
                actual.source_line,
                actual.stack
            ),
            (
                expected.kind,
                expected.message,
                expected.source_name,
                expected.line,
                expected.column,
                expected.source_line,
                expected.stack
            )
        );
    }
    #[test]
    fn background_module_invalid_source_formats_error_in_modified_main_realm() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        assert!(runtime.Evaluate(&realm,
            "globalThis.formatted=0;Error.prototype.toString=function(){formatted++;return 'SyntaxError: owner-only';};",
            "setup.js").Succeeded());
        let mut job = runtime
            .BeginCompileModule(&realm, "export const = ;", "bad.js", ScriptSourceLocationType::kExternalFile)
            .unwrap();
        let actual = finish_background_compilation(&mut runtime, &realm, &mut job)
            .err()
            .unwrap();
        assert_eq!(actual.message, "SyntaxError: owner-only");
        assert_eq!(
            runtime
                .Evaluate(&realm, "formatted", "check.js")
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_f64(),
            Some(1.0)
        );
    }
    #[test]
    fn background_module_queue_cancellation_and_realm_identity_are_owned() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let other = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let mut jobs: Vec<_> = (0..8)
            .map(|i| {
                runtime
                    .BeginCompileModule(
                        &realm,
                        "globalThis.mustNotRun=true;export const x=1;",
                        &format!("queued-{i}.js"),
                        ScriptSourceLocationType::kExternalFile,
                    )
                    .unwrap()
            })
            .collect();
        assert!(matches!(
            runtime.PollCompileModule(&other, &mut jobs[0]),
            JavaScriptModuleCompilationPoll::Ready(Err(_))
        ));
        // Dropping queued work must not hydrate or evaluate it.
        jobs.remove(1);
        for mut job in jobs {
            assert!(finish_background_compilation(&mut runtime, &realm, &mut job).is_ok());
        }
        assert!(runtime
            .Evaluate(
                &realm,
                "if(typeof mustNotRun!=='undefined')throw Error('compile evaluated');",
                "check.js"
            )
            .Succeeded());
        let job = runtime
            .BeginCompileModule(&realm, "export let x=1;", "drop.js", ScriptSourceLocationType::kExternalFile)
            .unwrap();
        drop(runtime);
        drop(job); // Runtime drop never joins the compiler thread.
    }
}

#[cfg(test)]
mod proxy_key_name_tests {
    use super::*;
    fn original_key_name(ctx: &mut Context, key: &Value) -> JsResult<Option<(String, HostSymbol)>> {
        let key = ctx.to_property_key(key)?;
        Ok(match key {
            PropKey::Str(s) => Some((s.to_string_lossy(), HostSymbol::kNone)),
            PropKey::Index(n) => Some((n.to_string(), HostSymbol::kNone)),
            PropKey::Sym(s) if same_symbol(&s, &ctx.well_known.get(WellKnownSymbol::Iterator)) => {
                Some((String::new(), HostSymbol::kIterator))
            }
            _ => None,
        })
    }
    #[test]
    fn proxy_key_names_match_original_conversion_for_canonical_and_generic_inputs() {
        let mut ctx = Context::new();
        for input in [
            "''",
            "'0'",
            "'00'",
            "'001'",
            "'-0'",
            "'2147483647'",
            "'4294967295'",
            "'😀'",
            "'\\ud800'",
            "'x\\u0000z'",
            "Symbol.iterator",
            "Symbol.toStringTag",
            "Symbol('x')",
            "0",
            "-0",
            "null",
            "true",
            "undefined",
        ] {
            let key = ctx.eval(input).unwrap();
            let expected = original_key_name(&mut ctx, &key).unwrap();
            let actual = key_name(&mut ctx, &key).unwrap();
            assert_eq!(actual, expected, "{input}");
        }
        let key=ctx.eval("globalThis.conversions=0;({[Symbol.toPrimitive](hint){conversions++;return 'converted';}})").unwrap();
        assert_eq!(
            original_key_name(&mut ctx, &key).unwrap(),
            key_name(&mut ctx, &key).unwrap()
        );
        assert_eq!(
            ctx.eval("conversions").unwrap().as_f64(),
            Some(2.0),
            "generic keys must retain conversion side effects"
        );
        let key = ctx
            .eval("({[Symbol.toPrimitive](){throw new RangeError('conversion failure');}})")
            .unwrap();
        let expected = original_key_name(&mut ctx, &key).err().unwrap();
        let actual = key_name(&mut ctx, &key).err().unwrap();
        assert_eq!(
            ctx.format_exception(&actual),
            ctx.format_exception(&expected)
        );
    }
    #[test]
    fn proxy_key_names_validate_foreign_strings_and_symbols_before_fast_path() {
        let mut source = Context::new();
        let mut target = Context::new();
        for input in ["'foreign'", "Symbol.iterator", "Symbol('foreign')"] {
            let key = source.eval(input).unwrap();
            let expected = original_key_name(&mut target, &key).err().unwrap();
            let actual = key_name(&mut target, &key).err().unwrap();
            assert_eq!(
                target.format_exception(&actual),
                target.format_exception(&expected),
                "{input}"
            );
        }
    }
}

#[cfg(test)]
mod host_record_snapshot_tests {
    use super::*;
    struct Host {
        calls: Rc<Cell<usize>>,
    }
    impl JavaScriptHostBindings for Host {
        fn GlobalNames(&self) -> Vec<String> {
            vec!["echo".into()]
        }
        fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
            if call.operation == HostOperation::kGet && call.member == "echo" {
                return HostResult {
                    value: HostValue::Method(HostMethodRef {
                        receiver: 0,
                        name: "echo".into(),
                    }),
                    ..Default::default()
                };
            }
            if call.operation == HostOperation::kCall && call.member == "echo" {
                self.calls.set(self.calls.get() + 1);
                assert!(
                    matches!(call.arguments.first(), Some(HostValue::JavaScriptValue(_))),
                    "ordinary snapshot callback arguments keep JS identity"
                );
                return HostResult {
                    value: call.arguments[0].clone(),
                    ..Default::default()
                };
            }
            HostResult {
                handled: false,
                ..Default::default()
            }
        }
    }
    #[test]
    fn owned_host_records_are_fresh_gc_values_with_data_fields_and_callback_identity() {
        let calls = Rc::new(Cell::new(0));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(Host {
            calls: calls.clone(),
        })));
        realm.WithImplementation::<QuickJsRealm,_>(|r| {
            r.context.eval("var inheritedSetterCalls=0; Object.defineProperty(Object.prototype,'width',{set(){inheritedSetterCalls++},configurable:true});").unwrap();
            let packet = HostValue::Record(vec![
                ("length".into(), HostValue::Number(1.0)),
                ("0".into(), HostValue::Record(vec![
                    ("x".into(), HostValue::Number(-0.0)),
                    ("width".into(), HostValue::Number(f64::INFINITY)),
                    ("nan".into(), HostValue::Number(f64::NAN)),
                    ("__proto__".into(), HostValue::Number(7.0)),
                    ("nul\0key".into(), HostValue::Number(11.0)),
                ])),
            ]);
            let wrappers = r.state.borrow().wrappers.len();
            let identities = r.state.borrow().wrapper_ids.len();
            let first = to_js(&mut r.context, &r.state, &packet).unwrap();
            let second = to_js(&mut r.context, &r.state, &packet).unwrap();
            assert!(!Value::strict_equals(&first, &second));
            assert!(matches!(from_js(&first, &r.context, &r.state), HostValue::JavaScriptValue(_)));
            let global = r.context.global();
            r.context.define_value(&global,"first",first,PropFlags::C_W_E);
            r.context.define_value(&global,"second",second,PropFlags::C_W_E);
            r.context.eval(r#"
                function check(v,m){if(!v)throw Error(m)}
                check(first!==second && first[0]!==second[0],'fresh nested identities');
                check(Object.getPrototypeOf(first)===Object.prototype,'ordinary snapshot');
                check(Object.is(first[0].x,-0) && first[0].width===Infinity && Number.isNaN(first[0].nan),'exact numeric values');
                check(first[0].__proto__===7 && first[0]['nul\0key']===11 && Object.getPrototypeOf(first[0])===Object.prototype,'own special names');
                const d=Object.getOwnPropertyDescriptor(first[0],'width');
                check(d.writable && d.configurable && d.enumerable && !d.get,'data descriptors');
                check(inheritedSetterCalls===0,'prototype setter never called');
                first[0].width=9;check(second[0].width===Infinity,'independent snapshot mutation');
                check(echo(first)===first,'callback roundtrip retains exact JS identity');
                delete Object.prototype.width;
            "#).unwrap();
            assert_eq!(r.state.borrow().wrappers.len(), wrappers);
            assert_eq!(r.state.borrow().wrapper_ids.len(), identities);
        }).unwrap();
        assert_eq!(calls.get(), 1);
    }
    #[test]
    fn owned_host_record_rejects_foreign_realm_values_without_registering_identity() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let host = || {
            Rc::new(RefCell::new(Host {
                calls: Rc::new(Cell::new(0)),
            }))
        };
        let first = runtime.CreateRealm(host());
        let second = runtime.CreateRealm(host());
        let foreign = second
            .WithImplementation::<QuickJsRealm, _>(|r| {
                JavaScriptValue::new_traced(r.context.eval("({foreign:true})").unwrap())
            })
            .unwrap();
        first
            .WithImplementation::<QuickJsRealm, _>(|r| {
                let before = (
                    r.state.borrow().wrappers.len(),
                    r.state.borrow().wrapper_ids.len(),
                );
                let packet = HostValue::Record(vec![(
                    "foreign".into(),
                    HostValue::JavaScriptValue(foreign),
                )]);
                let error = to_js(&mut r.context, &r.state, &packet)
                    .expect_err("foreign ownership must fail");
                assert!(r.context.format_exception(&error).contains("another realm"));
                assert_eq!(
                    (
                        r.state.borrow().wrappers.len(),
                        r.state.borrow().wrapper_ids.len()
                    ),
                    before
                );
            })
            .unwrap();
    }
}

#[cfg(test)]
mod native_structured_clone_tests {
    use super::*;
    struct EmptyHost;
    impl JavaScriptHostBindings for EmptyHost {
        fn GlobalNames(&self) -> Vec<String> {
            Vec::new()
        }
        fn Invoke(&mut self, _: &HostCall<'_>) -> HostResult {
            HostResult::default()
        }
    }
    #[test]
    fn clone_uses_native_slots_and_no_author_brand_or_collection_hooks() {
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(Rc::new(RefCell::new(EmptyHost)));
        let input=runtime.Evaluate(&realm,r#"(()=>{
            globalThis.cloneHookCalls=0;
            const input={map:new Map([[1,2]]),set:new Set([3]),date:new Date(123)};
            Object.defineProperty(input,Symbol.toStringTag,{get(){cloneHookCalls++;throw Error('brand')}});
            Map.prototype[Symbol.iterator]=Map.prototype.set=function(){cloneHookCalls++;throw Error('map')};
            Set.prototype[Symbol.iterator]=Set.prototype.add=function(){cloneHookCalls++;throw Error('set')};
            Date.prototype.getTime=function(){cloneHookCalls++;throw Error('date')};
            globalThis.Map=globalThis.Set=globalThis.Date=function(){cloneHookCalls++;throw Error('constructor')};
            return input;
        })()"#,"native-clone-input.js");
        assert!(input.Succeeded());
        let cloned = runtime.Clone(&realm, &HostValue::JavaScriptValue(input.value));
        assert!(cloned.Succeeded(), "{:?}", cloned.exception);
        let calls = runtime.Evaluate(&realm, "cloneHookCalls", "clone-hooks.js");
        assert_eq!(
            calls.value.Implementation::<JsValue>().unwrap().as_f64(),
            Some(0.0)
        );
    }
}
