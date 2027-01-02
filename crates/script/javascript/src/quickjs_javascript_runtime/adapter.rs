//! Browser-side ownership and callback adapter over official public QuickJS APIs.
//! This module owns references; it neither reads engine layouts nor implements JS.
use memory_allocator::MemoryAllocator;
use quickjs::quickjs_atom::{JS_ATOM_Symbol_iterator, JS_ATOM_Symbol_toStringTag};
use quickjs::{quickjs::*, quickjs_header::*};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    ffi::{c_char, c_void, CStr, CString},
    fmt, ptr,
    rc::{Rc, Weak},
    sync::{atomic::{AtomicBool, Ordering}, Arc, OnceLock},
};

// Process-local, trusted browser bootstrap bytecode only. QuickJS bytecode is
// engine-version/architecture specific; never persist it or accept it from a page.
// Name AND exact source are checked. At most the two built-in WebIDL programs
// are retained, with 1 MiB per entry and no realm/global object references.
struct BootstrapBytecode {
    name: String,
    source: String,
    bytes: Rc<Vec<u8>>,
}
thread_local! {
    static BOOTSTRAP_BYTECODE: RefCell<Vec<BootstrapBytecode>> = const { RefCell::new(Vec::new()) };
}

pub type JsResult<T> = Result<T, Value>;
#[derive(Clone, Copy)]
pub enum SourceType {
    Script,
    Module,
}
#[derive(Clone, Copy)]
pub enum ErrorKind {
    Syntax,
    Type,
    Range,
}
#[derive(Clone, Copy)]
pub enum WellKnownSymbol {
    Iterator,
    ToStringTag,
}
pub trait HostCallable {
    fn call(
        &self,
        ctx: &mut Context,
        this: &Value,
        args: &[Value],
        data: &[Value],
        new_target: &Value,
    ) -> JsResult<Value>;
}
pub trait RejectionTracker {
    fn on_rejection(
        &mut self,
        ctx: &mut Context,
        promise: &JsObject,
        reason: &Value,
        handled: bool,
    );
}
pub trait ModuleLoader {
    fn resolve(&mut self, base: &str, specifier: &str) -> Result<String, String>;
    fn load(&mut self, specifier: &str) -> Result<String, String>;
    fn compiled(&self, _specifier: &str) -> Option<Value> {
        None
    }
    fn request_dynamic(&mut self, _base: &str, _specifier: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn poll_dynamic(&mut self, _url: &str) -> Result<Option<()>, String> {
        Ok(None)
    }
}

struct PendingDynamicImport {
    resolve: JSValue,
    reject: JSValue,
    attributes: JSValue,
    base: String,
    specifier: String,
    url: String,
}
type HostFunctionHolder = Rc<Holder, MemoryAllocator>;
struct Holder {
    callable: RefCell<Option<Rc<dyn HostCallable, MemoryAllocator>>>,
    data_count: usize,
    /// The Context that created the function: its realm. A host function
    /// runs in its own realm whichever realm calls it, as QuickJS's
    /// js_call_c_function switches to `p->u.cfunc.realm` and V8 enters a
    /// FunctionTemplate callback in the function's creation context
    /// (the current context Blink's bindings read). Weak: the realm owns its
    /// functions, never the reverse.
    realm: Weak<EngineOwner>,
}
static NATIVE_HOLDER_CLASS: OnceLock<JSClassID> = OnceLock::new();
fn holder_class() -> JSClassID {
    *NATIVE_HOLDER_CLASS.get_or_init(|| unsafe {
        let mut id = 0;
        JS_NewClassID(&mut id);
        id
    })
}
unsafe fn holder_finalizer(_: *mut JSRuntime, value: JSValue) {
    let opaque = JS_GetOpaque(value, holder_class()).cast::<HostFunctionHolder>();
    if !opaque.is_null() {
        // The opaque Box and the retained Rc share the exact same owner.
        // Clone it before the last reference (possibly to another realm) drops.
        let owner = Rc::allocator(&*opaque).clone();
        drop(Box::from_raw_in(opaque, owner));
    }
}
// Host-owned edges must be visible to QuickJS's ordinary cycle collector.
// Each slot owns one raw reference and marks that same reference exactly once.
// No runtime/context owner is held here: GC must be able to collect the cycle.
struct TracedObjectData {
    owner: MemoryAllocator,
    references: super::host_graph::GraphMap<u64, JSValue>,
    list: Vec<JSValue, MemoryAllocator>,
    ephemerons: super::host_graph::GraphMap<u64, JSValue>,
    on_release: Option<Box<dyn FnOnce(), MemoryAllocator>>,
}
static TRACED_OBJECT_CLASS: OnceLock<JSClassID> = OnceLock::new();
fn traced_object_class() -> JSClassID {
    *TRACED_OBJECT_CLASS.get_or_init(|| unsafe {
        let mut id = 0;
        JS_NewClassID(&mut id);
        id
    })
}
unsafe fn traced_object_mark(rt: *mut JSRuntime, value: JSValueConst, mark: Option<JS_MarkFunc>) {
    let data = JS_GetOpaque(value, traced_object_class()).cast::<TracedObjectData>();
    if let (Some(data), Some(mark)) = (data.as_ref(), mark) {
        super::bridge_profile::gc_work(
            true,
            data.references.len() + data.list.len() + data.ephemerons.len(),
            data.references.capacity() + data.list.len() + data.ephemerons.capacity(),
        );
        for &reference in data
            .references
            .values()
            .chain(data.list.iter())
            .chain(data.ephemerons.values())
        {
            JS_MarkValue(rt, reference, mark);
        }
    }
}
unsafe fn traced_object_finalizer(rt: *mut JSRuntime, value: JSValue) {
    let data = JS_GetOpaque(value, traced_object_class()).cast::<TracedObjectData>();
    if !data.is_null() {
        JS_SetOpaque(value, ptr::null_mut());
        // The opaque pointer owns one Box. Its allocator stays with the
        // cell even if another realm adopts the wrapper before finalization.
        let mut data = Box::from_raw_in(data, (*data).owner.clone());
        super::bridge_profile::gc_work(
            false,
            data.references.len() + data.list.len() + data.ephemerons.len(),
            data.references.capacity() + data.list.len() + data.ephemerons.capacity(),
        );
        for (_, reference) in data.references.drain() {
            JS_FreeValueRT(rt, reference);
        }
        for reference in data.list.drain(..) {
            JS_FreeValueRT(rt, reference);
        }
        for (_, reference) in data.ephemerons.drain() {
            JS_FreeValueRT(rt, reference);
        }
        // Internal owner notification only. This callback may enqueue released
        // identities; it must not execute JS or inspect another owner's heap.
        if let Some(release) = data.on_release.take() {
            release();
        }
    }
}
/// V8 NamedPropertyHandlerConfiguration callbacks (kOnlyInterceptStrings):
/// a getter/query answering None/false and a setter answering false are
/// "not intercepted", and the ordinary operation proceeds.
pub trait NamedPropertyInterceptor {
    fn indexed(&self) -> bool {
        false
    }
    fn override_builtins(&self) -> bool {
        false
    }
    fn enumerable(&self, _name: &JsString) -> bool {
        true
    }
    fn get(&self, ctx: &mut Context, name: &JsString) -> JsResult<Option<Value>>;
    fn set(&self, ctx: &mut Context, name: &JsString, value: &Value) -> JsResult<bool>;
    fn query(&self, ctx: &mut Context, name: &JsString) -> JsResult<bool>;
    /// NamedPropertyDeleterCallback for a visible named property: `None`
    /// when the interface has no deleter, else whether it deleted.
    fn delete(&self, _ctx: &mut Context, _name: &JsString) -> JsResult<Option<bool>> {
        Ok(None)
    }
    /// NamedPropertyEnumeratorCallback: the supported property names.
    fn names(&self, _ctx: &mut Context) -> JsResult<Vec<JsString>> {
        Ok(Vec::new())
    }
    /// Whether a visible named property is writable (the interface has a
    /// named setter; Web IDL 3.9.5 LegacyPlatformObjectGetOwnProperty).
    fn writable(&self) -> bool {
        true
    }
}
// One platform object with a named-property interceptor. The holder (the
// wrapper whose native object answers the callbacks) is a traced internal
// field, like a V8 embedder field naming the ScriptWrappable's parent.
struct NamedPropertiesData {
    interceptor: Rc<dyn NamedPropertyInterceptor>,
    holder: JSValue,
}
static NAMED_PROPERTIES_CLASS: OnceLock<JSClassID> = OnceLock::new();
fn named_properties_class() -> JSClassID {
    *NAMED_PROPERTIES_CLASS.get_or_init(|| unsafe {
        let mut id = 0;
        JS_NewClassID(&mut id);
        id
    })
}
static NAMED_PROPERTIES_EXOTIC: JSClassExoticMethods = JSClassExoticMethods {
    get_own_property: Some(named_get_own_property),
    get_own_property_names: Some(named_get_own_property_names),
    delete_property: Some(named_delete_property),
    define_own_property: None,
    has_property: Some(named_has_property),
    // No [[Get]] hook: JS_GetPropertyInternal asks get_own_property at
    // this object's place in the lookup and, when it declines, continues
    // to the prototype and finally throws the ReferenceError of an
    // unresolvable global reference. A get_property hook would end the
    // lookup here (QuickJS returns its answer as-is), so a named
    // properties object on the global's prototype chain (WindowProperties)
    // would turn every undeclared global read into `undefined`.
    get_property: None,
    set_property: Some(named_set_property),
    get_prototype: None,
    set_prototype: None,
    is_extensible: None,
    prevent_extensions: None,
};
unsafe fn named_properties_mark(rt: *mut JSRuntime, value: JSValueConst, mark: Option<JS_MarkFunc>) {
    let data = JS_GetOpaque(value, named_properties_class()).cast::<NamedPropertiesData>();
    if let (Some(data), Some(mark)) = (data.as_ref(), mark) {
        JS_MarkValue(rt, data.holder, mark);
    }
}
unsafe fn named_properties_finalizer(rt: *mut JSRuntime, value: JSValue) {
    let data = JS_GetOpaque(value, named_properties_class()).cast::<NamedPropertiesData>();
    if !data.is_null() {
        JS_SetOpaque(value, ptr::null_mut());
        let data = Box::from_raw(data);
        JS_FreeValueRT(rt, data.holder);
        drop(data);
    }
}
unsafe fn named_interceptor(obj: JSValueConst) -> Option<Rc<dyn NamedPropertyInterceptor>> {
    JS_GetOpaque(obj, named_properties_class())
        .cast::<NamedPropertiesData>()
        .as_ref()
        .map(|data| data.interceptor.clone())
}
// kOnlyInterceptStrings: symbols are never offered to the callbacks.
unsafe fn named_key(context: &Context, atom: JSAtom) -> Result<Option<JsString>, ()> {
    let raw = JS_AtomToValue(context.owner.ctx, atom);
    if JS_IsException(raw) != 0 {
        return Err(());
    }
    match Value::take(&context.owner, raw) {
        Value::Str(name) => Ok(Some(name)),
        _ => Ok(None),
    }
}
unsafe fn throw_value(ctx: *mut JSContext, context: &mut Context, error: Value) {
    match error.checked(context) {
        Ok(raw) => JS_Throw(ctx, JS_DupValue(ctx, raw)),
        Err(other) => JS_Throw(ctx, JS_DupValue(ctx, other.raw())),
    };
}
/// kNonMasking: 1 when the prototype chain already has `atom`, 0 when not,
/// -1 on exception. Returns the owned prototype (or JS_NULL).
unsafe fn named_inherited(ctx: *mut JSContext, obj: JSValueConst, atom: JSAtom) -> (i32, JSValue) {
    let proto = JS_GetPrototype(ctx, obj);
    if JS_IsException(proto) != 0 {
        return (-1, JS_NULL);
    }
    if JS_VALUE_GET_TAG(proto) != JS_TAG_OBJECT {
        return (0, proto);
    }
    (JS_HasProperty(ctx, proto, atom), proto)
}
// `val` is borrowed; QuickJS releases it after this returns.
unsafe fn named_set_property(
    ctx: *mut JSContext,
    obj: JSValueConst,
    atom: JSAtom,
    val: JSValueConst,
    receiver: JSValueConst,
    flags: i32,
) -> i32 {
    let (inherited, proto) = named_inherited(ctx, obj, atom);
    if inherited < 0 {
        JS_FreeValue(ctx, proto);
        return -1;
    }
    if inherited == 0 {
        if let Some(interceptor) = named_interceptor(obj) {
            let mut context = Context::borrowed(ctx);
            let name = match named_key(&context, atom) {
                Ok(name) => name,
                Err(()) => {
                    JS_FreeValue(ctx, proto);
                    return -1;
                }
            };
            if let Some(name) = name {
                let value = Value::take(&context.owner, JS_DupValue(ctx, val));
                match interceptor.set(&mut context, &name, &value) {
                    Ok(true) => {
                        JS_FreeValue(ctx, proto);
                        return 1;
                    }
                    Ok(false) => {}
                    Err(error) => {
                        throw_value(ctx, &mut context, error);
                        JS_FreeValue(ctx, proto);
                        return -1;
                    }
                }
            }
        }
    }
    // Not intercepted: OrdinarySet continues on the prototype with the
    // original receiver, which creates the receiver's own data property.
    if JS_VALUE_GET_TAG(proto) == JS_TAG_OBJECT {
        let ret = JS_SetPropertyInternal(ctx, proto, atom, JS_DupValue(ctx, val), receiver, flags);
        JS_FreeValue(ctx, proto);
        return ret;
    }
    JS_FreeValue(ctx, proto);
    if JS_VALUE_GET_TAG(receiver) != JS_TAG_OBJECT {
        return 0;
    }
    JS_DefinePropertyValue(ctx, receiver, atom, JS_DupValue(ctx, val), JS_PROP_C_W_E)
}
// JS_HasProperty hands the whole lookup to this hook: own, then inherited,
// then the query callback.
unsafe fn named_has_property(ctx: *mut JSContext, obj: JSValueConst, atom: JSAtom) -> i32 {
    let own = JS_GetOwnProperty(ctx, ptr::null_mut(), obj, atom);
    if own != 0 {
        return own;
    }
    let (inherited, proto) = named_inherited(ctx, obj, atom);
    JS_FreeValue(ctx, proto);
    if inherited != 0 {
        return inherited;
    }
    let Some(interceptor) = named_interceptor(obj) else {
        return 0;
    };
    let mut context = Context::borrowed(ctx);
    let name = match named_key(&context, atom) {
        Ok(Some(name)) => name,
        Ok(None) => return 0,
        Err(()) => return -1,
    };
    match interceptor.query(&mut context, &name) {
        Ok(found) => found as i32,
        Err(error) => {
            throw_value(ctx, &mut context, error);
            -1
        }
    }
}
// Web IDL 3.9.5 LegacyPlatformObjectGetOwnProperty for a named property
// (V8 NamedPropertyDescriptor via the getter, kNonMasking): QuickJS asks
// only after the own shape missed. A visible named property is an
// enumerable, configurable data property, writable when a named setter
// exists.
unsafe fn named_get_own_property(
    ctx: *mut JSContext,
    desc: *mut JSPropertyDescriptor,
    obj: JSValueConst,
    atom: JSAtom,
) -> i32 {
    let Some(interceptor) = named_interceptor(obj) else {
        return 0;
    };
    // bind_gen/interface.py:6003. [LegacyOverrideBuiltIns] omits
    // kNonMasking. Only an own shape can hide such a named getter.
    if !interceptor.override_builtins() {
        let (inherited, proto) = named_inherited(ctx, obj, atom);
        JS_FreeValue(ctx, proto);
        if inherited != 0 {
            return if inherited < 0 { -1 } else { 0 };
        }
    }
    let mut context = Context::borrowed(ctx);
    let name = match named_key(&context, atom) {
        Ok(Some(name)) => name,
        Ok(None) => return 0,
        Err(()) => return -1,
    };
    match interceptor.get(&mut context, &name) {
        Ok(Some(value)) => match value.checked(&mut context) {
            Ok(raw) => {
                if !desc.is_null() {
                    (*desc).flags = JS_PROP_CONFIGURABLE
                        | if interceptor.enumerable(&name) { JS_PROP_ENUMERABLE } else { 0 }
                        | if interceptor.writable() { JS_PROP_WRITABLE } else { 0 };
                    (*desc).value = JS_DupValue(ctx, raw);
                    (*desc).getter = JS_UNDEFINED;
                    (*desc).setter = JS_UNDEFINED;
                }
                1
            }
            Err(error) => {
                throw_value(ctx, &mut context, error);
                -1
            }
        },
        Ok(None) => 0,
        Err(error) => {
            throw_value(ctx, &mut context, error);
            -1
        }
    }
}
// Web IDL 3.9.6 LegacyPlatformObjectOwnPropertyKeys: the supported property
// names that are visible (not shadowed by the prototype chain); QuickJS
// appends them after the own shape's keys and asks each one's enumerability
// through named_get_own_property.
unsafe fn named_get_own_property_names(
    ctx: *mut JSContext,
    ptab: *mut *mut JSPropertyEnum,
    plen: *mut u32,
    obj: JSValueConst,
) -> i32 {
    *ptab = ptr::null_mut();
    *plen = 0;
    let Some(interceptor) = named_interceptor(obj) else {
        return 0;
    };
    let mut context = Context::borrowed(ctx);
    let names = match interceptor.names(&mut context) {
        Ok(names) => names,
        Err(error) => {
            throw_value(ctx, &mut context, error);
            return -1;
        }
    };
    let mut atoms = Vec::with_capacity(names.len());
    for name in &names {
        let atom = JS_ValueToAtom(ctx, name.0.raw);
        if atom == quickjs::quickjs_atom::JS_ATOM_NULL {
            for atom in atoms {
                JS_FreeAtom(ctx, atom);
            }
            return -1;
        }
        let (inherited, proto) = named_inherited(ctx, obj, atom);
        JS_FreeValue(ctx, proto);
        if inherited != 0 {
            JS_FreeAtom(ctx, atom);
            if inherited < 0 {
                for atom in atoms {
                    JS_FreeAtom(ctx, atom);
                }
                return -1;
            }
            continue;
        }
        atoms.push(atom);
    }
    if atoms.is_empty() {
        return 0;
    }
    let tab = js_malloc(ctx, std::mem::size_of::<JSPropertyEnum>() * atoms.len())
        .cast::<JSPropertyEnum>();
    if tab.is_null() {
        for atom in atoms {
            JS_FreeAtom(ctx, atom);
        }
        return -1;
    }
    for (index, atom) in atoms.iter().enumerate() {
        tab.add(index).write(JSPropertyEnum {
            is_enumerable: 0,
            atom: *atom,
        });
    }
    *ptab = tab;
    *plen = atoms.len() as u32;
    0
}
// Web IDL 3.9.4 LegacyPlatformObject [[Delete]] (V8 NamedPropertyDeleter,
// kNonMasking): QuickJS asks only after the own shape missed. An inherited
// or invisible name is an ordinary (successful) deletion; a visible named
// property runs the deleter, and without one the deletion fails.
unsafe fn named_delete_property(ctx: *mut JSContext, obj: JSValueConst, atom: JSAtom) -> i32 {
    let (inherited, proto) = named_inherited(ctx, obj, atom);
    JS_FreeValue(ctx, proto);
    if inherited != 0 {
        return if inherited < 0 { -1 } else { 1 };
    }
    let Some(interceptor) = named_interceptor(obj) else {
        return 1;
    };
    let mut context = Context::borrowed(ctx);
    let name = match named_key(&context, atom) {
        Ok(Some(name)) => name,
        Ok(None) => return 1,
        Err(()) => return -1,
    };
    match interceptor.query(&mut context, &name) {
        Ok(false) => return 1,
        Ok(true) => {}
        Err(error) => {
            throw_value(ctx, &mut context, error);
            return -1;
        }
    }
    match interceptor.delete(&mut context, &name) {
        Ok(Some(true)) => 1,
        Ok(Some(false)) | Ok(None) => 0,
        Err(error) => {
            throw_value(ctx, &mut context, error);
            -1
        }
    }
}
/// V8 IndexedPropertyHandlerConfiguration getter of a realm's global object
/// (Blink's V8Window installs one on the global's instance template for
/// window.idl `[NotEnumerable, CrossOrigin] getter Window (unsigned long
/// index)`): `None` is "not intercepted", and the ordinary lookup proceeds
/// to the prototype chain.
pub trait IndexedPropertyInterceptor {
    fn get(&self, ctx: &mut Context, index: u32) -> JsResult<Option<Value>>;
}
thread_local! {
    // The indexed interceptor of each live global object, by its JSObject
    // address. QuickJS passes the calling context to an exotic hook, which
    // differs from the global's own context when another realm reads a
    // same-origin Window (`iframe.contentWindow[0]`), so the hook finds the
    // interceptor from the object it was asked about.
    static GLOBAL_INDEXED_INTERCEPTORS: RefCell<foundation::IdMap<usize, Rc<dyn IndexedPropertyInterceptor>>> =
        RefCell::new(foundation::IdMap::new());
}
static GLOBAL_OBJECT_EXOTIC: JSClassExoticMethods = JSClassExoticMethods {
    get_own_property: Some(global_get_own_property),
    get_own_property_names: None,
    delete_property: None,
    define_own_property: None,
    has_property: None,
    get_property: None,
    set_property: None,
    get_prototype: None,
    set_prototype: None,
    is_extensible: None,
    prevent_extensions: None,
};
// QuickJS's tagged integer atoms (quickjs.c JS_ATOM_TAG_INT): array indices
// below 2^31 are atoms with this bit set.
const ATOM_TAG_INT: JSAtom = 1 << 31;
// HTML WindowProxy [[GetOwnProperty]] step 2 (Blink V8Window's indexed
// property descriptor callback): an index that names a child browsing
// context is a configurable, enumerable, non-writable data property whose
// value is that context's WindowProxy. QuickJS asks only after the own shape
// missed, so this is the global's own property ahead of its prototype chain.
unsafe fn global_get_own_property(
    ctx: *mut JSContext,
    desc: *mut JSPropertyDescriptor,
    obj: JSValueConst,
    atom: JSAtom,
) -> i32 {
    // Every ordinary global binding that missed the own shape (an
    // undeclared global read, a prototype member) declines here.
    if atom & ATOM_TAG_INT == 0 {
        return 0;
    }
    let index = atom & !ATOM_TAG_INT;
    let key = JS_VALUE_GET_PTR(obj) as usize;
    let Some(interceptor) =
        GLOBAL_INDEXED_INTERCEPTORS.with(|interceptors| interceptors.borrow().get(&key).cloned())
    else {
        return 0;
    };
    if JS_GetContextOpaque(ctx).is_null() {
        return 0;
    }
    let mut context = Context::borrowed(ctx);
    match interceptor.get(&mut context, index) {
        Ok(Some(value)) => match value.checked(&mut context) {
            Ok(raw) => {
                if !desc.is_null() {
                    (*desc).flags = JS_PROP_ENUMERABLE | JS_PROP_CONFIGURABLE;
                    (*desc).value = JS_DupValue(ctx, raw);
                    (*desc).getter = JS_UNDEFINED;
                    (*desc).setter = JS_UNDEFINED;
                }
                1
            }
            Err(error) => {
                throw_value(ctx, &mut context, error);
                -1
            }
        },
        Ok(None) => 0,
        Err(error) => {
            throw_value(ctx, &mut context, error);
            -1
        }
    }
}
type JobExceptionHandler = Rc<dyn Fn(&mut Context, &Value) -> bool>;

struct CallbackState {
    job_exception_handler: std::cell::OnceCell<JobExceptionHandler>,
    owner: Weak<EngineOwner>,
    functions: RefCell<Vec<Weak<Holder, MemoryAllocator>, MemoryAllocator>>,
    native_jobs: RefCell<foundation::IdMap<u64, Rc<dyn HostCallable>>>,
    next_native_job: Cell<u64>,
    function_sweep_threshold: Cell<usize>,
    tracker: RefCell<Option<Box<dyn RejectionTracker>>>,
    tracker_generation: Cell<u64>,
    tracker_running: Cell<bool>,
    rejection_events: RefCell<VecDeque<(Value, Value, bool)>>,
    loader: RefCell<Option<Box<dyn ModuleLoader>>>,
    pending_dynamic_imports: RefCell<Vec<PendingDynamicImport>>,
    modules: RefCell<HashMap<String, Value>>,
    prepared_modules: RefCell<foundation::IdMap<usize, Value>>,
    last_exception_location: RefCell<Option<JSExceptionLocation>>,
    intrinsics: HashMap<&'static str, JSValue>,
    proxy_class: JSClassID,
    array_buffer_class: JSClassID,
}
// A Window Agent owns one heap/job queue and multiple independent Contexts.
// Values may cross those Contexts by identity; unrelated Agents stay isolated.
pub(super) mod heap;

// Like V8 Isolate::TerminateExecution (Blink worker_thread.cc:551-568),
// request termination from outside the blocked sequence. QuickJS polls at
// calls and back edges, and unwinds with an uncatchable interruption.
unsafe fn interrupt_on_close(_: *mut JSRuntime, opaque: *mut c_void) -> i32 {
    // AgentOwner keeps this Arc allocation alive through JS_FreeRuntime.
    unsafe { &*opaque.cast::<AtomicBool>() }.load(Ordering::Acquire) as i32
}

struct AgentOwner {
    // A host function may belong to another realm of the calling runtime.
    // The VM exception and the panic that caused it have the same scope.
    host_panic: RefCell<Option<Box<dyn std::any::Any + Send>>>,
    gc_target_bytes: Cell<usize>,
    termination: Option<Arc<AtomicBool>>,
    host_functions: MemoryAllocator,
    host_graph: MemoryAllocator,
    module_sources: MemoryAllocator,
    // Stable JSMallocState::opaque through the last free in JS_FreeRuntime.
    _heap: Option<Rc<memory_allocator::MemoryAllocator>>,
    rt: *mut JSRuntime,
    task_tracker: Rc<dom_values::task_attribution::TaskAttributionTracker>,
}
impl Drop for AgentOwner {
    fn drop(&mut self) {
        unsafe { JS_FreeRuntime(self.rt) };
    }
}
struct EngineOwner {
    agent: Rc<AgentOwner>,
    callback_context: crate::javascript_runtime::JavaScriptCallbackContext,
    task_tracker: Rc<dom_values::task_attribution::TaskAttributionTracker>,
    rt: *mut JSRuntime,
    ctx: *mut JSContext,
    callbacks: *mut CallbackState,
}
impl Drop for EngineOwner {
    fn drop(&mut self) {
        unsafe {
            // The global's indexed interceptor dies with its context: a
            // global another realm still holds answers no index (Blink's
            // DOMWindow::AnonymousIndexedGetter without a frame).
            let global = JS_GetGlobalObject(self.ctx);
            let key = JS_VALUE_GET_PTR(global) as usize;
            JS_FreeValue(self.ctx, global);
            let _ = GLOBAL_INDEXED_INTERCEPTORS
                .try_with(|interceptors| interceptors.borrow_mut().remove(&key));
            JS_SetContextOpaque(self.ctx, ptr::null_mut());
            let data = Box::from_raw(self.callbacks);
            for pending in data.pending_dynamic_imports.borrow_mut().drain(..) {
                JS_FreeValue(self.ctx, pending.resolve);
                JS_FreeValue(self.ctx, pending.reject);
                JS_FreeValue(self.ctx, pending.attributes);
            }
            for value in data.intrinsics.values() {
                JS_FreeValue(self.ctx, *value);
            }
            drop(data);
            JS_FreeContext(self.ctx);
        }
    }
}
pub struct OwnedRaw {
    raw: JSValue,
    owner: Rc<EngineOwner>,
}
impl Clone for OwnedRaw {
    fn clone(&self) -> Self {
        Self {
            raw: unsafe { JS_DupValueRT(self.owner.rt, self.raw) },
            owner: self.owner.clone(),
        }
    }
}
impl Drop for OwnedRaw {
    fn drop(&mut self) {
        unsafe { JS_FreeValueRT(self.owner.rt, self.raw) }
    }
}
#[derive(Clone)]
pub struct JsString(Rc<OwnedRaw>);
#[derive(Clone)]
pub struct JsSymbol(Rc<OwnedRaw>);
// Public QuickJS values are owned handles. Clone duplicates the engine
// reference directly; returning or locking an object never allocates a Rust
// Rc box per handle. Identity remains the engine's object identity.
#[derive(Clone)]
pub struct JsObject(OwnedRaw);
impl JsObject {
    pub(super) fn host_function_allocator(&self) -> MemoryAllocator {
        self.0.owner.agent.host_functions.clone()
    }
    pub(super) fn trace_location(&self) -> Option<browser_tracing::js_profile::CallFrame> {
        unsafe { JS_CaptureFunctionLocation(self.0.owner.ctx, self.0.raw) }
    }
    pub(super) fn identity(&self) -> (usize, usize) {
        (
            self.0.owner.rt as usize,
            JS_VALUE_GET_PTR(self.0.raw) as usize,
        )
    }
}
/// A runtime-owned weak identity slot. It never exposes a freed object's
/// payload: QuickJS retains the tombstone until the last weak slot is dropped.
/// Acquiring a live slot immediately produces a normal owned JS reference.
pub(super) struct WeakObject {
    raw: JSValue,
    owner: Rc<EngineOwner>,
}
impl WeakObject {
    pub(super) fn new(object: &JsObject) -> Self {
        let owner = object.0.owner.clone();
        let raw = unsafe { JS_DupWeakValue(owner.ctx, object.0.raw) };
        Self { raw, owner }
    }
    pub(super) fn upgrade(&self) -> Option<JsObject> {
        let raw = unsafe { JS_LockWeakValue(self.owner.ctx, self.raw) };
        if unsafe { JS_IsUndefined(raw) } != 0 {
            None
        } else {
            Some(JsObject(OwnedRaw {
                raw,
                owner: self.owner.clone(),
            }))
        }
    }
    pub(super) fn identity(&self) -> (usize, usize) {
        (self.owner.rt as usize, JS_VALUE_GET_PTR(self.raw) as usize)
    }
}
impl Drop for WeakObject {
    fn drop(&mut self) {
        unsafe { JS_FreeWeakValue(self.owner.rt, self.raw) }
    }
}
impl PartialEq for JsObject {
    fn eq(&self, rhs: &Self) -> bool {
        self.0.owner.rt == rhs.0.owner.rt
            && JS_VALUE_GET_PTR(self.0.raw) == JS_VALUE_GET_PTR(rhs.0.raw)
    }
}
impl Eq for JsObject {}
// Latin-1 code units are exactly the scalar values U+0000..U+00FF.
fn latin1_to_string(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) if text.is_ascii() => text.to_owned(),
        _ => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}
impl JsString {
    pub fn to_utf16(&self) -> Vec<u16> {
        unsafe { JS_CopyString16(self.0.raw) }
    }
    /// One conversion from the engine's own code units: a well-formed string
    /// becomes UTF-8 directly; a string with lone surrogates keeps its exact
    /// UTF-16 code units. Never copies through an intermediate UTF-16 vector
    /// for flat strings (V8 bindings' NativeValueTraits<IDLString> analogue).
    pub fn to_host_string(&self) -> Result<String, Vec<u16>> {
        match unsafe { JS_FlatStringCodeUnits(self.0.raw) } {
            Some(JSStringCodeUnits::Latin1(bytes)) => Ok(latin1_to_string(bytes)),
            Some(JSStringCodeUnits::Utf16(units)) => {
                String::from_utf16(units).map_err(|_| units.to_vec())
            }
            None => {
                let units = self.to_utf16();
                String::from_utf16(&units).map_err(|_| units)
            }
        }
    }
    pub fn to_string_lossy(&self) -> String {
        // Well-formed strings convert exactly from their code units. Only a
        // string with lone surrogates takes the engine's CString projection.
        match unsafe { JS_FlatStringCodeUnits(self.0.raw) } {
            Some(JSStringCodeUnits::Latin1(bytes)) => return latin1_to_string(bytes),
            Some(JSStringCodeUnits::Utf16(units)) => {
                if let Ok(text) = String::from_utf16(units) {
                    return text;
                }
            }
            None => {}
        }
        unsafe {
            let mut len = 0;
            let bytes = JS_ToCStringLen2(self.0.owner.ctx, &mut len, self.0.raw, 0);
            if bytes.is_null() {
                let error = JS_GetException(self.0.owner.ctx);
                JS_FreeValue(self.0.owner.ctx, error);
                return String::new();
            }
            let text =
                String::from_utf8_lossy(std::slice::from_raw_parts(bytes.cast(), len)).into_owned();
            JS_FreeCString(self.0.owner.ctx, bytes);
            text
        }
    }
}
#[derive(Clone)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Int(i32),
    Float(f64),
    Str(JsString),
    Object(JsObject),
    Symbol(JsSymbol),
    Other(Rc<OwnedRaw>),
}
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undefined => f.write_str("undefined"),
            Self::Null => f.write_str("null"),
            Self::Bool(v) => v.fmt(f),
            Self::Int(v) => v.fmt(f),
            Self::Float(v) => v.fmt(f),
            Self::Str(v) => v.to_string_lossy().fmt(f),
            Self::Object(_) => f.write_str("[object]"),
            Self::Symbol(_) => f.write_str("[symbol]"),
            Self::Other(_) => f.write_str("[value]"),
        }
    }
}
impl Default for Value {
    fn default() -> Self {
        Self::Undefined
    }
}
impl Value {
    pub fn number(n: f64) -> Self {
        if n.is_finite() && n == n as i32 as f64 && !(n == 0.0 && n.is_sign_negative()) {
            Self::Int(n as i32)
        } else {
            Self::Float(n)
        }
    }
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Int(v) => Some(*v as f64),
            Self::Float(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        self.as_number()
    }
    pub fn as_boolean(&self) -> Option<bool> {
        if let Self::Bool(v) = self {
            Some(*v)
        } else {
            None
        }
    }
    pub fn as_string(&self) -> Option<&JsString> {
        if let Self::Str(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_object(&self) -> Option<&JsObject> {
        if let Self::Object(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }
    pub fn is_symbol(&self) -> bool {
        matches!(self, Self::Symbol(_))
    }
    fn owned(&self) -> Option<&OwnedRaw> {
        match self {
            Self::Str(v) => Some(&v.0),
            Self::Object(v) => Some(&v.0),
            Self::Symbol(v) => Some(&v.0),
            Self::Other(v) => Some(v),
            _ => None,
        }
    }
    fn raw(&self) -> JSValue {
        match self {
            Self::Undefined => JS_UNDEFINED,
            Self::Null => JS_NULL,
            Self::Bool(v) => JS_NewBool(ptr::null_mut(), *v as i32),
            Self::Int(v) => JS_NewInt32(ptr::null_mut(), *v),
            Self::Float(v) => JS_NewFloat64(ptr::null_mut(), *v),
            _ => self.owned().unwrap().raw,
        }
    }
    fn checked(&self, ctx: &mut Context) -> JsResult<JSValue> {
        if self.owned().is_some_and(|v| v.owner.rt != ctx.owner.rt) {
            Err(ctx.type_error("Value belongs to another realm"))
        } else {
            Ok(self.raw())
        }
    }
    unsafe fn take(owner: &Rc<EngineOwner>, raw: JSValue) -> Self {
        match JS_VALUE_GET_NORM_TAG(raw) {
            JS_TAG_UNDEFINED => Self::Undefined,
            JS_TAG_NULL => Self::Null,
            JS_TAG_BOOL => Self::Bool(JS_VALUE_GET_BOOL(raw) != 0),
            JS_TAG_INT => Self::Int(JS_VALUE_GET_INT(raw)),
            JS_TAG_FLOAT64 => Self::Float(JS_VALUE_GET_FLOAT64(raw)),
            JS_TAG_OBJECT => Self::Object(JsObject(OwnedRaw {
                raw,
                owner: owner.clone(),
            })),
            tag => {
                let owned = Rc::new(OwnedRaw {
                    raw,
                    owner: owner.clone(),
                });
                // Public JS_IsString includes both flat strings and the
                // official rope representation used by long concatenations.
                if JS_IsString(raw) != 0 {
                    return Self::Str(JsString(owned));
                }
                match tag {
                    JS_TAG_SYMBOL => Self::Symbol(JsSymbol(owned)),
                    _ => Self::Other(owned),
                }
            }
        }
    }
    pub fn to_boolean(&self) -> bool {
        unsafe {
            JS_ToBool(
                self.owned().map_or(ptr::null_mut(), |v| v.owner.ctx),
                self.raw(),
            ) != 0
        }
    }
    pub fn strict_equals(a: &Self, b: &Self) -> bool {
        if let (Some(x), Some(y)) = (a.owned(), b.owned()) {
            if x.owner.rt != y.owner.rt {
                return false;
            }
        }
        unsafe {
            JS_StrictEq(
                a.owned()
                    .or(b.owned())
                    .map_or(ptr::null_mut(), |v| v.owner.ctx),
                a.raw(),
                b.raw(),
            ) != 0
        }
    }
}
#[derive(Clone)]
pub enum PropKey {
    Str(JsString),
    Index(u32),
    Sym(JsSymbol),
}
impl PropKey {
    pub fn from_string(s: &JsString) -> Self {
        Self::Str(s.clone())
    }
}
#[derive(Clone, Copy)]
pub struct PropFlags(i32);
impl PropFlags {
    pub const CONFIGURABLE: Self = Self(JS_PROP_CONFIGURABLE);
    pub const ENUMERABLE: Self = Self(JS_PROP_ENUMERABLE);
    pub const C_W: Self = Self(JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE);
    pub const C_W_E: Self = Self(JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE | JS_PROP_ENUMERABLE);
    pub fn union(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
#[derive(Clone)]
pub enum Property {
    Data(Value, PropFlags),
    Accessor(Option<Value>, Option<Value>, PropFlags),
}
impl Property {
    pub fn data(v: Value, flags: PropFlags) -> Self {
        Self::Data(v, flags)
    }
    pub fn accessor(get: Option<Value>, set: Option<Value>, flags: PropFlags) -> Self {
        Self::Accessor(get, set, flags)
    }
}
pub struct WellKnown {
    owner: Rc<EngineOwner>,
}
impl WellKnown {
    pub fn get(&self, which: WellKnownSymbol) -> JsSymbol {
        unsafe {
            let raw = JS_AtomToValue(
                self.owner.ctx,
                match which {
                    WellKnownSymbol::Iterator => JS_ATOM_Symbol_iterator,
                    WellKnownSymbol::ToStringTag => JS_ATOM_Symbol_toStringTag,
                },
            );
            match Value::take(&self.owner, raw) {
                Value::Symbol(s) => s,
                _ => panic!("well-known symbol"),
            }
        }
    }
}
pub fn same_symbol(a: &JsSymbol, b: &JsSymbol) -> bool {
    Value::strict_equals(&Value::Symbol(a.clone()), &Value::Symbol(b.clone()))
}

pub struct Context {
    owner: Rc<EngineOwner>,
    primary: bool,
    pub well_known: WellKnown,
}
#[derive(Clone)]
pub struct WeakContext {
    owner: Weak<EngineOwner>,
}
impl WeakContext {
    pub fn Upgrade(&self) -> Option<Context> {
        let owner = self.owner.upgrade()?;
        if !owner.callback_context.ContextIsValid() {
            return None;
        }
        Some(Context {
            well_known: WellKnown {
                owner: owner.clone(),
            },
            owner,
            primary: false,
        })
    }
}
impl Drop for Context {
    fn drop(&mut self) {
        if self.primary {
            self.owner.callback_context.Invalidate();
            unsafe {
                let data = &*self.owner.callbacks;
                data.tracker.borrow_mut().take();
                data.native_jobs.borrow_mut().clear();
                data.rejection_events.borrow_mut().clear();
                // Public opaque finalizers release captures when JS functions
                // die. Retire still-live closures here to break host-owned
                // values retaining this runtime during realm teardown.
                for holder in data
                    .functions
                    .borrow_mut()
                    .drain(..)
                    .filter_map(|v| v.upgrade())
                {
                    holder.callable.borrow_mut().take();
                }
                data.modules.borrow_mut().clear();
                data.prepared_modules.borrow_mut().clear();
                data.loader.borrow_mut().take();
            }
        }
    }
}
impl Context {
    pub(super) fn task_attribution_tracker(
        &self,
    ) -> Rc<dom_values::task_attribution::TaskAttributionTracker> {
        self.owner.task_tracker.clone()
    }
    pub(super) fn is_in_context(&self) -> bool {
        unsafe { JS_IsInContext(self.owner.ctx) }
    }
    pub(super) fn callback_context(&self) -> crate::javascript_runtime::JavaScriptCallbackContext {
        self.owner.callback_context.clone()
    }
    pub(super) fn is_execution_terminating(&self) -> bool {
        if unsafe { JS_IsUncatchableException(self.owner.ctx) } != 0 {
            self.owner.callback_context.SetTerminating();
        }
        self.owner.callback_context.IsExecutionTerminating()
    }
    pub(super) fn Identity(&self) -> u64 {
        self.owner.ctx as usize as u64
    }
    /// The Identity of the incumbent realm of the host call in progress
    /// (`JS_GetIncumbentRealm`).
    pub(super) fn IncumbentIdentity(&self) -> u64 {
        unsafe { JS_GetIncumbentRealm(self.owner.ctx) as usize as u64 }
    }
    pub fn Downgrade(&self) -> WeakContext {
        WeakContext {
            owner: Rc::downgrade(&self.owner),
        }
    }
    /// Copies an ECMAScript ArrayBuffer through QuickJS's public embedding API.
    /// TypedArray/DataView byte ranges are sliced by Web IDL before crossing
    /// this boundary, so the host never inspects engine object layouts.
    pub fn array_buffer_copy(&self, value: &Value) -> Option<Vec<u8>> {
        let Value::Object(object) = value else {
            return None;
        };
        // V8's Value::IsArrayBuffer is a non-throwing class test. QuickJS's
        // JS_GetArrayBuffer instead throws (and builds an Error with its
        // backtrace) for every other object (quickjs.c:56852-56865
        // js_get_array_buffer), which every callback argument such as a
        // requestAnimationFrame function reached. Test the class first; that
        // C function accepts exactly JS_CLASS_ARRAY_BUFFER and the adjacent
        // JS_CLASS_SHARED_ARRAY_BUFFER of the same JSClassEnum.
        let class = unsafe { JS_GetClassID(object.0.raw) };
        let buffer = self.data().array_buffer_class;
        if class != buffer && class != buffer + 1 {
            return None;
        }
        let mut length = 0;
        let data = unsafe { JS_GetArrayBuffer(self.owner.ctx, &mut length, object.0.raw) };
        if data.is_null() {
            return None;
        }
        Some(unsafe { core::slice::from_raw_parts(data, length) }.to_vec())
    }

    /// The element type name and byte length of a TypedArray `value`
    /// (Blink's DOMArrayBufferView::GetType / byteLength), `None` for any
    /// other value (a DataView among them). quickjs.c's JSClassEnum lists
    /// JS_CLASS_UINT8C_ARRAY .. JS_CLASS_FLOAT64_ARRAY right after
    /// JS_CLASS_ARRAY_BUFFER and JS_CLASS_SHARED_ARRAY_BUFFER, whose class
    /// this context probed (`array_buffer_class`), as `array_buffer_copy`
    /// relies on.
    pub fn typed_array_info(&self, value: &Value) -> Option<(&'static str, usize)> {
        const NAMES: [&str; 12] = TYPED_ARRAY_NAMES;
        let Value::Object(object) = value else {
            return None;
        };
        let class = unsafe { JS_GetClassID(object.0.raw) };
        let first = self.data().array_buffer_class + 2;
        let name = *NAMES.get(class.checked_sub(first)? as usize)?;
        let (_, length) = self.typed_array_range(object.0.raw)?;
        Some((name, length))
    }
    /// JS_GetTypedArrayBuffer's (offset, length) of typed array `raw`;
    /// `None` when it is out of bounds (a detached or shrunk buffer), whose
    /// TypeError is discarded.
    fn typed_array_range(&self, raw: JSValue) -> Option<(usize, usize)> {
        let ctx = self.owner.ctx;
        let (mut offset, mut length) = (0usize, 0usize);
        let buffer = unsafe {
            JS_GetTypedArrayBuffer(ctx, raw, &mut offset, &mut length, ptr::null_mut())
        };
        if JS_IsException(buffer) != 0 {
            unsafe { JS_FreeValue(ctx, JS_GetException(ctx)) };
            return None;
        }
        unsafe { JS_FreeValue(ctx, buffer) };
        Some((offset, length))
    }
    /// Writes `bytes` into TypedArray `value` from its first byte (Blink's
    /// implementations fill a DOMArrayBufferView's BaseAddress in place).
    /// False when `value` is not a typed array, is out of bounds, or
    /// `bytes` exceeds its byte length.
    /// The bytes of TypedArray `value` (its byte range in its buffer), the
    /// read counterpart of `write_typed_array`. None when `value` is not a
    /// typed array or is out of bounds.
    pub fn read_typed_array(&self, value: &Value) -> Option<Vec<u8>> {
        self.typed_array_info(value)?;
        let Value::Object(object) = value else {
            return None;
        };
        let ctx = self.owner.ctx;
        let (mut offset, mut length) = (0usize, 0usize);
        let buffer = unsafe {
            JS_GetTypedArrayBuffer(ctx, object.0.raw, &mut offset, &mut length, ptr::null_mut())
        };
        if JS_IsException(buffer) != 0 {
            unsafe { JS_FreeValue(ctx, JS_GetException(ctx)) };
            return None;
        }
        let mut size = 0usize;
        let data = unsafe { JS_GetArrayBuffer(ctx, &mut size, buffer) };
        let bytes = (!data.is_null() && offset + length <= size)
            .then(|| unsafe { core::slice::from_raw_parts(data.add(offset), length) }.to_vec());
        if data.is_null() {
            unsafe { JS_FreeValue(ctx, JS_GetException(ctx)) };
        }
        unsafe { JS_FreeValue(ctx, buffer) };
        bytes
    }
    pub fn write_typed_array(&self, value: &Value, bytes: &[u8]) -> bool {
        if self.typed_array_info(value).is_none() {
            return false;
        }
        let Value::Object(object) = value else {
            return false;
        };
        let ctx = self.owner.ctx;
        let (mut offset, mut length) = (0usize, 0usize);
        let buffer = unsafe {
            JS_GetTypedArrayBuffer(ctx, object.0.raw, &mut offset, &mut length, ptr::null_mut())
        };
        if JS_IsException(buffer) != 0 {
            unsafe { JS_FreeValue(ctx, JS_GetException(ctx)) };
            return false;
        }
        let mut size = 0usize;
        let data = unsafe { JS_GetArrayBuffer(ctx, &mut size, buffer) };
        let written = !data.is_null() && bytes.len() <= length && offset + length <= size;
        if written {
            unsafe { core::slice::from_raw_parts_mut(data.add(offset), bytes.len()) }
                .copy_from_slice(bytes);
        } else if data.is_null() {
            unsafe { JS_FreeValue(ctx, JS_GetException(ctx)) };
        }
        unsafe { JS_FreeValue(ctx, buffer) };
        written
    }

    pub(super) fn memory_usage(&self) -> JSMemoryUsage {
        let mut usage: JSMemoryUsage = unsafe { std::mem::zeroed() };
        unsafe { JS_ComputeMemoryUsage(self.owner.rt, &mut usage) };
        usage
    }
    /// Browser embedders run cycle collection as a background event-loop task.
    /// Reference counting still releases acyclic values immediately; only the
    /// stop-the-world cycle scan moves out of author callbacks.
    pub(super) fn defer_cycle_collection(&self) {
        // Installing a child context must not raise the allocation target
        // of an existing heap or postpone a collection already requested.
        if self.owner.agent.gc_target_bytes.get() != usize::MAX {
            return;
        }
        unsafe { JS_SetGCThreshold(self.owner.rt, usize::MAX) };
        self.update_gc_target();
    }

    pub(super) fn cycle_collection_requested(&self) -> bool {
        (unsafe { JS_GetAllocatedMemory(self.owner.rt) }) >= self.owner.agent.gc_target_bytes.get()
    }

    pub(super) fn collect_cycles(&self) {
        unsafe { JS_RunGC(self.owner.rt) };
        self.update_gc_target();
    }

    fn update_gc_target(&self) {
        let allocated = unsafe { JS_GetAllocatedMemory(self.owner.rt) };
        // Preserve QuickJS's post-GC 1.5x growth policy. The floor avoids
        // scheduling collection while a fresh realm installs its built-ins.
        self.owner.agent.gc_target_bytes.set(
            allocated
                .saturating_add(allocated >> 1)
                .max(8 * 1024 * 1024),
        );
    }
    /// One legacy RegExp static recorded by the native matcher
    /// (`JS_GetRegExpLegacyStatic`: 0 input, 1 lastMatch, 2 lastParen,
    /// 3 leftContext, 4 rightContext, 5..=13 $1..$9).
    pub(super) fn regexp_legacy_static(&mut self, which: usize) -> JsResult<Value> {
        let raw = unsafe { JS_GetRegExpLegacyStatic(self.owner.ctx, which as i32) };
        self.accept(raw)
    }
    /// RegExp.input / RegExp.$_ setter (`JS_SetRegExpLegacyInput`).
    pub(super) fn set_regexp_legacy_input(&mut self, value: &Value) -> JsResult<()> {
        let raw = value.checked(self)?;
        if unsafe { JS_SetRegExpLegacyInput(self.owner.ctx, raw) } < 0 {
            self.accept(JS_EXCEPTION)?;
        }
        Ok(())
    }
    pub fn new() -> Self {
        Self::with_max_stack_size(1024 * 1024)
    }
    pub fn with_max_stack_size(bytes: usize) -> Self {
        Self::with_allocator(bytes, Default::default())
    }
    pub(super) fn with_allocator(bytes: usize, allocator: memory_allocator::MemoryAllocator) -> Self {
        Self::with_agent_options(bytes, allocator, None)
    }
    pub(super) fn with_agent_options(
        bytes: usize,
        allocator: MemoryAllocator,
        termination: Option<Arc<AtomicBool>>,
    ) -> Self {
        assert!(
            bytes > 0,
            "the maximum stack size must retain overflow protection"
        );
        unsafe {
            let heap = allocator.is_enabled().then(|| Rc::new(allocator));
            let rt = match &heap {
                Some(owner) => JS_NewRuntime2(&heap::FUNCTIONS, Rc::as_ptr(owner).cast_mut().cast()),
                None => JS_NewRuntime(),
            };
            assert!(!rt.is_null(), "QuickJS runtime allocation");
            JS_SetMaxStackSize(rt, bytes);
            let metadata = heap.as_ref().map(|a| a.child("SourceMetadata")).unwrap_or_default();
            JS_EnableExceptionMetadataIn(rt, true, metadata);
            JS_SetExceptionMetadataStackReadPolicy(rt, true);
            // Pages read `error.stack` as V8 formats it: String(error), then
            // the frames; Error.captureStackTrace exists.
            JS_SetV8ErrorStack(rt, true);
            let class = JSClassDef {
                class_name: c"BrowserCapture".as_ptr(),
                finalizer: Some(holder_finalizer),
                gc_mark: None,
                call: None,
                exotic: ptr::null_mut(),
            };
            assert_eq!(
                JS_NewClass(rt, holder_class(), &class),
                0,
                "host capture class"
            );
            let traced_class = JSClassDef {
                class_name: c"BrowserTracedObject".as_ptr(),
                finalizer: Some(traced_object_finalizer),
                gc_mark: Some(traced_object_mark),
                call: None,
                exotic: ptr::null_mut(),
            };
            assert_eq!(
                JS_NewClass(rt, traced_object_class(), &traced_class),
                0,
                "traced host class"
            );
            let named_class = JSClassDef {
                class_name: c"BrowserNamedPropertiesObject".as_ptr(),
                finalizer: Some(named_properties_finalizer),
                gc_mark: Some(named_properties_mark),
                call: None,
                // QuickJS only reads the exotic table; it is never written.
                exotic: ptr::addr_of!(NAMED_PROPERTIES_EXOTIC).cast_mut(),
            };
            assert_eq!(
                JS_NewClass(rt, named_properties_class(), &named_class),
                0,
                "named properties host class"
            );
            // Every context of this runtime has an exotic global object, so
            // a Window realm can install its indexed property interceptor
            // (`set_global_indexed_interceptor`); a global without one
            // declines every lookup.
            JS_SetGlobalObjectExoticMethods(rt, ptr::addr_of!(GLOBAL_OBJECT_EXOTIC));
            let slot = Rc::new(RefCell::new(None));
            let agent = Rc::new(AgentOwner {
                host_panic: RefCell::new(None),
                gc_target_bytes: Cell::new(usize::MAX),
                termination,
                host_graph: heap.as_ref().map(|a| a.child("HostGraph")).unwrap_or_default(),
                host_functions: heap.as_ref().map(|a| a.child("HostFunctions")).unwrap_or_default(),
                module_sources: heap.as_ref().map(|a| a.child("ModuleLoader")).unwrap_or_default(),
                _heap: heap,
                rt,
                task_tracker: dom_values::task_attribution::TaskAttributionTracker::new(slot),
            });
            Self::in_agent(agent)
        }
    }
    /// LocalWindowProxy::CreateContext uses the frame Agent's existing isolate.
    /// Creation is safe during a host callback: it never reborrows the executing
    /// Context and installs only the new Context's intrinsic and binding state.
    pub(super) fn new_child(&self) -> Self {
        unsafe { Self::in_agent(self.owner.agent.clone()) }
    }
    pub(super) fn AgentIdentity(&self) -> usize {
        self.owner.rt as usize
    }
    pub(super) fn same_agent(&self, other: &Context) -> bool {
        Rc::ptr_eq(&self.owner.agent, &other.owner.agent)
    }
    pub(super) fn enable_termination(&self) {
        let agent = &self.owner.agent;
        if let Some(signal) = &agent.termination {
            unsafe {
                JS_SetInterruptHandler(
                    agent.rt,
                    Some(interrupt_on_close),
                    Arc::as_ptr(signal).cast_mut().cast(),
                );
            }
        }
    }
    unsafe fn in_agent(agent: Rc<AgentOwner>) -> Self {
        let rt = agent.rt;
        // Blink LocalWindowProxy::Initialize (local_window_proxy.cc:242-310)
        // creates the context and installs user-agent bindings as one unit.
        // A child shares its parent's interrupt handler. Defer termination
        // through native realm setup, including calls to pristine intrinsics
        // (e.g. the Proxy probe). Like V8's PostponeInterruptsScope, this
        // leaves the external termination request pending for author code.
        if agent.termination.is_some() {
            JS_SetInterruptHandler(rt, None, ptr::null_mut());
        }
        let ctx = JS_NewContext(rt);
        assert!(!ctx.is_null(), "QuickJS context allocation");
        assert!(JS_InstallBrowserFunctionToString(ctx) > 0, "Function.prototype.toString");
        assert!(JS_InstallLegacyFunctionCaller(ctx) > 0, "Function.prototype.caller");
        JS_EnableBrowserArraySort(ctx);
        // V8 CompilationCache::LookupRegExp / PutRegExp: repeated RegExp
        // construction from the same source and flags reuses its bytecode.
        JS_EnableRegExpCompileCache(ctx, true);
        let ordinary = JS_NewObject(ctx);
        let object_prototype = JS_GetPrototype(ctx, ordinary);
        JS_FreeValue(ctx, ordinary);
        JS_SetClassProto(ctx, named_properties_class(), JS_DupValue(ctx, object_prototype));
        JS_SetClassProto(ctx, traced_object_class(), object_prototype);
        let callbacks = Box::into_raw(Box::new(CallbackState {
            owner: Weak::new(),
            functions: RefCell::new(Vec::new_in(agent.host_functions.clone())),
            native_jobs: RefCell::new(foundation::IdMap::new()),
            next_native_job: Cell::new(1),
            function_sweep_threshold: Cell::new(64),
            job_exception_handler: Default::default(),
            tracker: RefCell::new(None),
            tracker_generation: Cell::new(0),
            tracker_running: Cell::new(false),
            rejection_events: RefCell::new(VecDeque::new()),
            loader: RefCell::new(None),
            pending_dynamic_imports: RefCell::new(Vec::new()),
            modules: RefCell::new(HashMap::new()),
            prepared_modules: RefCell::new(foundation::IdMap::new()),
            last_exception_location: RefCell::new(None),
            intrinsics: HashMap::new(),
            proxy_class: 0,
            array_buffer_class: 0,
        }));
        let task_tracker = agent.task_tracker.clone();
        JS_SetContinuationPreservedDataSlot(ctx, task_tracker.Slot());
        let owner = Rc::new(EngineOwner {
            agent,
            callback_context: crate::javascript_runtime::JavaScriptCallbackContext::new(
                ctx as usize as u64,
                0,
            ),
            task_tracker,
            rt,
            ctx,
            callbacks,
        });
        (*callbacks).owner = Rc::downgrade(&owner);
        JS_SetContextOpaque(ctx, callbacks.cast());
        JS_SetModuleEmbeddingHooks(
            rt,
            Some(dynamic_import),
            Some(consume_internal_module_promise),
            callbacks.cast(),
        );
        let global = JS_GetGlobalObject(ctx);
        for name in [
            "Proxy",
            "Error",
            "SyntaxError",
            "TypeError",
            "RangeError",
            "WeakMap",
        ] {
            let key = CString::new(name).unwrap();
            let value = JS_GetPropertyStr(ctx, global, key.as_ptr());
            assert_eq!(JS_IsException(value), 0);
            (*callbacks).intrinsics.insert(name, value);
        }
        for (constructor, key) in [("Error", "Error.toString"), ("Object", "Object.toString")] {
            let constructor_key = CString::new(constructor).unwrap();
            let constructor = JS_GetPropertyStr(ctx, global, constructor_key.as_ptr());
            let prototype = JS_GetPropertyStr(ctx, constructor, c"prototype".as_ptr());
            let to_string = JS_GetPropertyStr(ctx, prototype, c"toString".as_ptr());
            assert_eq!(JS_IsException(to_string), 0);
            (*callbacks).intrinsics.insert(key, to_string);
            JS_FreeValue(ctx, prototype);
            JS_FreeValue(ctx, constructor);
        }
        let weakmap = (&(*callbacks).intrinsics)["WeakMap"];
        let prototype = JS_GetPropertyStr(ctx, weakmap, c"prototype".as_ptr());
        assert_eq!(JS_IsException(prototype), 0);
        let set = JS_GetPropertyStr(ctx, prototype, c"set".as_ptr());
        assert_eq!(JS_IsException(set), 0);
        (*callbacks).intrinsics.insert("WeakMap.set", set);
        JS_FreeValue(ctx, prototype);
        // Web IDL "create a frozen array" freezes with the realm's original
        // Object.freeze.
        let object = JS_GetPropertyStr(ctx, global, c"Object".as_ptr());
        let freeze = JS_GetPropertyStr(ctx, object, c"freeze".as_ptr());
        assert_eq!(JS_IsException(freeze), 0);
        (*callbacks).intrinsics.insert("Object.freeze", freeze);
        // Blink's GetOwnPropertyNames (own enumerable string keys) with the
        // realm's original Object.keys.
        let keys = JS_GetPropertyStr(ctx, object, c"keys".as_ptr());
        assert_eq!(JS_IsException(keys), 0);
        (*callbacks).intrinsics.insert("Object.keys", keys);
        JS_FreeValue(ctx, object);
        JS_FreeValue(ctx, global);
        let mut context = Self {
            well_known: WellKnown {
                owner: owner.clone(),
            },
            owner,
            primary: true,
        };
        let target = context.new_object();
        let handler = context.new_object();
        let probe = context
            .new_proxy(target, handler)
            .expect("proxy class probe");
        (*callbacks).proxy_class = JS_GetClassID(probe.0.raw);
        let buffer = context
            .new_array_buffer_copy(&[])
            .expect("array buffer class probe");
        (*callbacks).array_buffer_class = JS_GetClassID(buffer.raw());
        drop(buffer);
        context
    }
    unsafe fn borrowed(ctx: *mut JSContext) -> Self {
        let data = &*(JS_GetContextOpaque(ctx) as *const CallbackState);
        let owner = data.owner.upgrade().expect("live host context");
        Self {
            well_known: WellKnown {
                owner: owner.clone(),
            },
            owner,
            primary: false,
        }
    }
    fn data(&self) -> &CallbackState {
        unsafe { &*self.owner.callbacks }
    }
    // JS_CallInternal and JS_ExecutePendingJob release their arguments and
    // restore VM state on normal return, including JS_EXCEPTION. Resume the
    // original Rust failure only after the call has returned to the adapter.
    fn resume_host_panic(&self) {
        if self.owner.agent.host_panic.borrow().is_none() {
            return;
        }
        if let Some(payload) = self.owner.agent.host_panic.take() {
            unsafe {
                let ctx = self.owner.ctx;
                if JS_HasException(ctx) != 0 {
                    JS_FreeValue(ctx, JS_GetException(ctx));
                }
                JS_SetUncatchableException(ctx, 0);
            }
            std::panic::resume_unwind(payload);
        }
    }

    fn accept(&mut self, raw: JSValue) -> JsResult<Value> {
        unsafe {
            if JS_IsException(raw) != 0 {
                Err(self.take_exception())
            } else {
                // An async function may return a promise even on failure.
                let value = Value::take(&self.owner, raw);
                self.resume_host_panic();
                Ok(value)
            }
        }
    }
    pub fn validate_value(&mut self, value: &Value) -> JsResult<()> {
        value.checked(self).map(|_| ())
    }
    fn take_exception(&mut self) -> Value {
        self.resume_host_panic();
        unsafe {
            self.data()
                .last_exception_location
                .replace(JS_GetExceptionMetadata(self.owner.ctx));
            Value::take(&self.owner, JS_GetException(self.owner.ctx))
        }
    }
    pub fn capture_current_source_location(
        &self,
        skip_script_frames: usize,
    ) -> Option<JSExceptionLocation> {
        unsafe { JS_CaptureCurrentSourceLocation(self.owner.ctx, skip_script_frames) }
    }
    pub fn take_exception_location(&mut self) -> Option<JSExceptionLocation> {
        self.data().last_exception_location.borrow_mut().take()
    }
    pub fn error_creation_location(&self, value: &Value) -> Option<JSExceptionLocation> {
        if value
            .owned()
            .is_some_and(|owned| !Rc::ptr_eq(&owned.owner, &self.owner))
        {
            return None;
        }
        unsafe { JS_GetErrorCreationMetadata(self.owner.ctx, value.raw()) }
    }
    fn key_atom(&mut self, key: &PropKey) -> JsResult<JSAtom> {
        unsafe {
            let raw = match key {
                PropKey::Str(s) => Value::Str(s.clone()).checked(self)?,
                PropKey::Sym(s) => Value::Symbol(s.clone()).checked(self)?,
                PropKey::Index(n) => JS_NewUint32(self.owner.ctx, *n),
            };
            let atom = JS_ValueToAtom(self.owner.ctx, raw);
            if atom == JS_ATOM_NULL as u32 {
                Err(self.take_exception())
            } else {
                Ok(atom)
            }
        }
    }
    pub fn intern_utf16(&mut self, units: &[u16]) -> JsString {
        unsafe {
            match self
                .accept(JS_NewString16(self.owner.ctx, units))
                .expect("host string allocation")
            {
                Value::Str(value) => value,
                _ => unreachable!(),
            }
        }
    }
    pub fn intern(&mut self, text: &str) -> JsString {
        unsafe {
            let raw = JS_NewStringLen(self.owner.ctx, text.as_ptr().cast(), text.len());
            match self.accept(raw).expect("host string allocation") {
                Value::Str(v) => v,
                _ => unreachable!(),
            }
        }
    }
    /// A new TypedArray of element type `name` ("Int32Array", ... as
    /// `typed_array_info` names them) over a new ArrayBuffer holding a copy
    /// of `bytes` (Blink's DOMTypedArray<T>::Create(span) + ToV8):
    /// JS_NewTypedArray over JS_NewArrayBufferCopy, with the realm's
    /// intrinsic prototype whatever author code did to the global.
    pub fn new_typed_array_copy(&mut self, name: &str, bytes: &[u8]) -> JsResult<Value> {
        const ELEMENT_SIZE_LOG2: [u8; 12] = [0, 0, 0, 1, 1, 2, 2, 3, 3, 1, 2, 3];
        let Some(kind) = TYPED_ARRAY_NAMES.iter().position(|candidate| *candidate == name) else {
            return Err(self.type_error("unknown typed array type"));
        };
        if bytes.len() % (1usize << ELEMENT_SIZE_LOG2[kind]) != 0 {
            return Err(self.type_error("byte length is not a multiple of the element size"));
        }
        let buffer = self.new_array_buffer_copy(bytes)?;
        let Value::Object(object) = &buffer else {
            return Err(self.type_error("ArrayBuffer allocation failed"));
        };
        let mut arguments = [object.0.raw, JS_UNDEFINED, JS_UNDEFINED];
        unsafe {
            self.accept(JS_NewTypedArray(
                self.owner.ctx,
                1,
                arguments.as_mut_ptr(),
                kind as u32,
            ))
        }
    }
    pub fn new_array_buffer_copy(&mut self, bytes: &[u8]) -> JsResult<Value> {
        unsafe {
            self.accept(JS_NewArrayBufferCopy(
                self.owner.ctx,
                bytes.as_ptr(),
                bytes.len(),
            ))
        }
    }
    /// An ArrayBuffer over `len` host-owned bytes at `data`, which QuickJS
    /// never frees (JS_NewArrayBuffer with a no-op free function; V8's
    /// ArrayBuffer over a shared BackingStore, as WasmMemoryObject's
    /// buffer aliases the linear memory).
    ///
    /// # Safety
    /// `data..data + len` must stay valid until the buffer is detached
    /// (`detach_array_buffer`) or collected.
    pub unsafe fn new_external_array_buffer(&mut self, data: *mut u8, len: usize) -> JsResult<Value> {
        unsafe fn keep(_rt: *mut JSRuntime, _opaque: *mut c_void, _data: *mut c_void) {}
        self.accept(JS_NewArrayBuffer(
            self.owner.ctx,
            data,
            len,
            Some(keep as JSFreeArrayBufferDataFunc),
            ptr::null_mut(),
            0,
        ))
    }
    /// DetachArrayBuffer (V8 ArrayBuffer::Detach): zero length, typed
    /// arrays over it go out of bounds. No-op for any other value.
    pub fn detach_array_buffer(&mut self, value: &Value) {
        let Value::Object(object) = value else {
            return;
        };
        if object.0.owner.rt != self.owner.rt {
            return;
        }
        let class = unsafe { JS_GetClassID(object.0.raw) };
        if class != self.data().array_buffer_class {
            return;
        }
        unsafe { JS_DetachArrayBuffer(self.owner.ctx, object.0.raw) }
    }
    /// A BigInt (V8 BigInt::New).
    pub fn new_bigint64(&mut self, value: i64) -> JsResult<Value> {
        unsafe { self.accept(JS_NewBigInt64(self.owner.ctx, value)) }
    }
    /// ToBigInt64 (ECMA-262 7.1.15 over ToBigInt, which throws a TypeError
    /// for Numbers), with the VM's original conversion.
    pub fn to_bigint64(&mut self, value: &Value) -> JsResult<i64> {
        let raw = value.checked(self)?;
        let mut result = 0i64;
        unsafe {
            if JS_ToBigInt64(self.owner.ctx, &mut result, raw) < 0 {
                self.accept(JS_EXCEPTION)?;
                unreachable!();
            }
        }
        Ok(result)
    }
    pub fn is_bigint(&self, value: &Value) -> bool {
        if value.owned().is_some_and(|v| v.owner.rt != self.owner.rt) {
            return false;
        }
        JS_IsBigInt(self.owner.ctx, value.raw()) != 0
    }
    pub fn global(&mut self) -> JsObject {
        unsafe {
            match self.accept(JS_GetGlobalObject(self.owner.ctx)).unwrap() {
                Value::Object(o) => o,
                _ => unreachable!(),
            }
        }
    }
    pub fn global_value(&mut self, name: &str) -> Value {
        let global = Value::Object(self.global());
        let key = PropKey::from_string(&self.intern(name));
        self.get_property(&global, &key).unwrap_or(Value::Undefined)
    }
    pub fn new_object(&mut self) -> JsObject {
        unsafe {
            match self
                .accept(JS_NewObject(self.owner.ctx))
                .expect("host object allocation")
            {
                Value::Object(o) => o,
                _ => unreachable!(),
            }
        }
    }
    // Fresh data snapshots use fallible public QuickJS operations. Defining
    // own data properties bypasses inherited setters, including __proto__.
    pub fn try_new_object(&mut self) -> JsResult<JsObject> {
        unsafe {
            match self.accept(JS_NewObject(self.owner.ctx))? {
                Value::Object(object) => Ok(object),
                _ => unreachable!(),
            }
        }
    }
    pub fn try_new_array(&mut self) -> JsResult<JsObject> {
        unsafe {
            match self.accept(JS_NewArray(self.owner.ctx))? {
                Value::Object(array) => Ok(array),
                _ => unreachable!(),
            }
        }
    }
    pub fn define_data_value(
        &mut self,
        object: &JsObject,
        name: &str,
        value: Value,
        flags: PropFlags,
    ) -> JsResult<()> {
        self.validate_value(&Value::Object(object.clone()))?;
        self.validate_value(&value)?;
        unsafe {
            let atom = JS_NewAtomLen(self.owner.ctx, name.as_ptr().cast(), name.len());
            if atom == JS_ATOM_NULL as u32 {
                return Err(self.take_exception());
            }
            let result = JS_DefinePropertyValue(
                self.owner.ctx,
                object.0.raw,
                atom,
                JS_DupValue(self.owner.ctx, value.raw()),
                flags.0,
            );
            JS_FreeAtom(self.owner.ctx, atom);
            if result < 0 {
                Err(self.take_exception())
            } else if result == 0 {
                Err(self.type_error("Cannot define snapshot property"))
            } else {
                Ok(())
            }
        }
    }
    pub fn is_callable(&self, value: &Value) -> bool {
        if value.owned().is_some_and(|v| v.owner.rt != self.owner.rt) {
            return false;
        }
        unsafe { JS_IsFunction(self.owner.ctx, value.raw()) != 0 }
    }
    #[cfg(feature = "inspector")]
    pub(super) fn inspector_json(&mut self, value: &Value) -> JsResult<String> {
        let raw = value.checked(self)?;
        let undefined = Value::Undefined.raw();
        // JS_JSONStringify borrows its arguments. accept takes ownership of
        // the result and clears a thrown exception (including cyclic data).
        let result = self.accept(unsafe {
            JS_JSONStringify(self.owner.ctx, raw, undefined, undefined)
        })?;
        result.as_string().map(|s| s.to_string_lossy()).ok_or(Value::Undefined)
    }
    /// Snapshot own descriptors without evaluating getters or consulting a
    /// page-defined iterator. Only a real array has an intrinsic length.
    #[cfg(feature = "inspector")]
    pub(super) fn inspector_properties<T>(
        &mut self,
        value: &Value,
        limit: usize,
        mut map: impl FnMut(&mut Self, String, Option<Value>, i32) -> T,
    ) -> Option<crate::javascript_runtime::InspectorProperties<T>> {
        if !value.is_object() || self.is_proxy(value) {
            return None;
        }
        let raw = value.checked(self).ok()?;
        let array_length = if unsafe { JS_CloneKind(self.owner.ctx, raw) } == JSCloneKind::Array {
            let key = self.intern("length");
            Some(self.read_own(value, &key, false, &mut 0).ok()??.as_f64()? as u32)
        } else {
            None
        };
        let mut entries = Vec::new();
        for key in self.clone_keys(value, false).ok()?.into_iter().take(limit) {
            let mut flags = 0;
            let child = self.read_own(value, &key, false, &mut flags).ok()?;
            entries.push(map(self, key.to_string_lossy(), child, flags));
        }
        Some(crate::javascript_runtime::InspectorProperties { array_length, entries })
    }
    pub fn is_proxy(&self, value: &Value) -> bool {
        value.is_object()
            && !value.owned().is_some_and(|v| v.owner.rt != self.owner.rt)
            && unsafe { JS_GetClassID(value.raw()) == self.data().proxy_class }
    }
    /// SetIntegrityLevel(frozen) through the realm's original Object.freeze.
    pub fn freeze(&mut self, object: &JsObject) -> JsResult<()> {
        let freeze = self.data().intrinsics["Object.freeze"];
        let freeze = unsafe { Value::take(&self.owner, JS_DupValue(self.owner.ctx, freeze)) };
        self.call(freeze, Value::Undefined, &[Value::Object(object.clone())])?;
        Ok(())
    }
    /// The own enumerable string-keyed property names of `value` through
    /// the realm's original Object.keys (an Array of strings).
    pub fn own_enumerable_keys(&mut self, value: &Value) -> JsResult<Value> {
        let keys = self.data().intrinsics["Object.keys"];
        let keys = unsafe { Value::take(&self.owner, JS_DupValue(self.owner.ctx, keys)) };
        self.call(keys, Value::Undefined, std::slice::from_ref(value))
    }
    /// Whether `object`'s [[Prototype]] is still the realm's
    /// %Object.prototype% a new wrapper starts with (no interface or author
    /// prototype has been set).
    pub fn has_default_prototype(&self, object: &JsObject) -> bool {
        unsafe {
            let ordinary = JS_NewObject(self.owner.ctx);
            if JS_IsException(ordinary) != 0 {
                return false;
            }
            let default = JS_GetPrototype(self.owner.ctx, ordinary);
            let current = JS_GetPrototype(self.owner.ctx, object.0.raw);
            let same = JS_VALUE_GET_PTR(default) == JS_VALUE_GET_PTR(current)
                && JS_VALUE_GET_TAG(default) == JS_VALUE_GET_TAG(current);
            JS_FreeValue(self.owner.ctx, default);
            JS_FreeValue(self.owner.ctx, current);
            JS_FreeValue(self.owner.ctx, ordinary);
            same
        }
    }
    /// ECMAScript IsConstructor: no author code runs.
    pub fn is_constructor(&self, value: &Value) -> bool {
        if value.owned().is_some_and(|v| v.owner.rt != self.owner.rt) {
            return false;
        }
        unsafe { JS_IsConstructor(self.owner.ctx, value.raw()) != 0 }
    }
    /// ECMAScript Construct(function, args, new_target).
    pub fn construct(&mut self, function: &Value, new_target: &Value, args: &[Value]) -> JsResult<Value> {
        let f = function.checked(self)?;
        let new_target = new_target.checked(self)?;
        let mut raw_args = args
            .iter()
            .map(|v| v.checked(self))
            .collect::<JsResult<Vec<_>>>()?;
        unsafe {
            self.accept(JS_CallConstructor2(
                self.owner.ctx,
                f,
                new_target,
                raw_args.len() as i32,
                raw_args.as_mut_ptr(),
            ))
        }
    }
    pub fn get_property(&mut self, obj: &Value, key: &PropKey) -> JsResult<Value> {
        let raw = obj.checked(self)?;
        let atom = self.key_atom(key)?;
        unsafe {
            let result = JS_GetProperty(self.owner.ctx, raw, atom);
            JS_FreeAtom(self.owner.ctx, atom);
            self.accept(result)
        }
    }
    pub fn get_inherited(&mut self, holder: &JsObject, name: &str) -> JsResult<Value> {
        let key = PropKey::from_string(&self.intern(name));
        let atom = self.key_atom(&key)?;
        unsafe {
            let ctx = self.owner.ctx;
            let proto = JS_GetPrototype(ctx, holder.0.raw);
            let value = if JS_IsNull(proto) != 0 {
                JS_UNDEFINED
            } else {
                JS_GetPropertyInternal(ctx, proto, atom, holder.0.raw, 0)
            };
            JS_FreeValue(ctx, proto);
            JS_FreeAtom(ctx, atom);
            self.accept(value)
        }
    }
    pub fn delete_own(&mut self, holder: &JsObject, key: PropKey) -> JsResult<()> {
        let atom = self.key_atom(&key)?;
        unsafe {
            let ctx = self.owner.ctx;
            let status = JS_DeleteProperty(ctx, holder.0.raw, atom, 0);
            JS_FreeAtom(ctx, atom);
            if status < 0 {
                return Err(self.take_exception());
            }
        }
        Ok(())
    }
    pub fn define_native_data_property(
        &mut self, holder: &JsObject, key: PropKey, getter: Value, setter: Value,
    ) -> JsResult<()> {
        let atom = self.key_atom(&key)?;
        unsafe {
            let ctx = self.owner.ctx;
            JS_SetNativeDataGetter(ctx, getter.raw());
            // A non-configurable own member (such as location) wins.
            let status = JS_DefinePropertyGetSet(
                ctx, holder.0.raw, atom,
                JS_DupValue(ctx, getter.raw()), JS_DupValue(ctx, setter.raw()),
                JS_PROP_CONFIGURABLE | JS_PROP_ENUMERABLE,
            );
            JS_FreeAtom(ctx, atom);
            if status < 0 {
                return Err(self.take_exception());
            }
        }
        Ok(())
    }
    pub fn has_property(&mut self, obj: &JsObject, key: &PropKey) -> JsResult<bool> {
        self.validate_value(&Value::Object(obj.clone()))?;
        let atom = self.key_atom(key)?;
        unsafe {
            let n = JS_HasProperty(self.owner.ctx, obj.0.raw, atom);
            JS_FreeAtom(self.owner.ctx, atom);
            if n < 0 {
                Err(self.take_exception())
            } else {
                Ok(n != 0)
            }
        }
    }
    /// ECMAScript HasOwnProperty(obj, key) on an ordinary object: its
    /// [[GetOwnProperty]] without walking the prototype chain.
    pub fn has_own_property(&mut self, obj: &JsObject, key: &PropKey) -> JsResult<bool> {
        self.validate_value(&Value::Object(obj.clone()))?;
        let atom = self.key_atom(key)?;
        unsafe {
            let n = JS_GetOwnProperty(self.owner.ctx, ptr::null_mut(), obj.0.raw, atom);
            JS_FreeAtom(self.owner.ctx, atom);
            if n < 0 {
                Err(self.take_exception())
            } else {
                Ok(n != 0)
            }
        }
    }
    pub fn to_property_key(&mut self, key: &Value) -> JsResult<PropKey> {
        let raw = key.checked(self)?;
        unsafe {
            match self.accept(JS_ToPropertyKey(self.owner.ctx, raw))? {
                Value::Str(s) => Ok(PropKey::Str(s)),
                Value::Symbol(s) => Ok(PropKey::Sym(s)),
                _ => unreachable!(),
            }
        }
    }
    pub fn to_js_string(&mut self, value: &Value) -> JsResult<JsString> {
        let raw = value.checked(self)?;
        unsafe {
            match self.accept(JS_ToString(self.owner.ctx, raw))? {
                Value::Str(s) => Ok(s),
                _ => unreachable!(),
            }
        }
    }
    /// Web IDL long conversion uses the VM's original ToInt32, including
    /// observable valueOf/toString and the original thrown value.
    pub fn to_int32(&mut self, value: &Value) -> JsResult<i32> {
        let raw = value.checked(self)?;
        let mut result = 0;
        unsafe {
            if JS_ToInt32(self.owner.ctx, &mut result, raw) < 0 {
                self.accept(JS_EXCEPTION)?;
                unreachable!();
            }
        }
        Ok(result)
    }
    /// ECMAScript ToNumber with the VM's original conversion (observable
    /// valueOf / toString, the original thrown value).
    pub fn to_number(&mut self, value: &Value) -> JsResult<f64> {
        let raw = value.checked(self)?;
        let mut result = 0.0;
        unsafe {
            if JS_ToFloat64(self.owner.ctx, &mut result, raw) < 0 {
                self.accept(JS_EXCEPTION)?;
                unreachable!();
            }
        }
        Ok(result)
    }
    pub fn to_rust_string(&mut self, value: &Value) -> JsResult<String> {
        self.to_js_string(value).map(|s| s.to_string_lossy())
    }
    /// V8 Exception::CreateMessage runs in a NoScriptNoException scope.
    pub fn exception_message(&mut self, value: &Value) -> Vec<u16> {
        let raw = value.checked(self).expect("same VM exception value");
        unsafe {
            let raw = JS_NoSideEffectsToString(
                self.owner.ctx,
                raw,
                self.data().intrinsics["Error.toString"],
                self.data().intrinsics["Object.toString"],
            );
            let string = self
                .accept(raw)
                .expect("native exception message allocation");
            let Value::Str(string) = string else {
                unreachable!("native diagnostic string")
            };
            let mut units: Vec<u16> = "Uncaught ".encode_utf16().collect();
            units.extend(string.to_utf16());
            units
        }
    }
    pub fn format_exception(&mut self, value: &Value) -> String {
        self.to_rust_string(value)
            .unwrap_or_else(|_| format!("{value:?}"))
    }
    pub fn set_prototype_of(&mut self, obj: &JsObject, proto: Option<JsObject>) -> JsResult<bool> {
        self.validate_value(&Value::Object(obj.clone()))?;
        if let Some(value) = &proto {
            self.validate_value(&Value::Object(value.clone()))?;
        }
        unsafe {
            let n = JS_SetPrototype(
                self.owner.ctx,
                obj.0.raw,
                proto.as_ref().map_or(JS_NULL, |v| v.0.raw),
            );
            if n < 0 {
                Err(self.take_exception())
            } else {
                Ok(n != 0)
            }
        }
    }
    pub fn define_value(&mut self, obj: &JsObject, name: &str, value: Value, flags: PropFlags) {
        let key = PropKey::from_string(&self.intern(name));
        self.define_own(obj, key, Property::Data(value, flags));
    }
    pub fn define_own(&mut self, obj: &JsObject, key: PropKey, property: Property) -> bool {
        if self.validate_value(&Value::Object(obj.clone())).is_err() {
            return false;
        }
        let valid = match &property {
            Property::Data(value, _) => self.validate_value(value),
            Property::Accessor(get, set, _) => get
                .as_ref()
                .map_or(Ok(()), |value| self.validate_value(value))
                .and_then(|_| {
                    set.as_ref()
                        .map_or(Ok(()), |value| self.validate_value(value))
                }),
        };
        if valid.is_err() {
            return false;
        }
        let Ok(atom) = self.key_atom(&key) else {
            return false;
        };
        unsafe {
            let n = match property {
                Property::Data(v, flags) => JS_DefinePropertyValue(
                    self.owner.ctx,
                    obj.0.raw,
                    atom,
                    JS_DupValue(self.owner.ctx, v.raw()),
                    flags.0,
                ),
                Property::Accessor(g, s, flags) => JS_DefinePropertyGetSet(
                    self.owner.ctx,
                    obj.0.raw,
                    atom,
                    JS_DupValue(self.owner.ctx, g.as_ref().map_or(JS_UNDEFINED, Value::raw)),
                    JS_DupValue(self.owner.ctx, s.as_ref().map_or(JS_UNDEFINED, Value::raw)),
                    flags.0,
                ),
            };
            JS_FreeAtom(self.owner.ctx, atom);
            if n < 0 {
                let _ = self.take_exception();
            }
            n > 0
        }
    }
    // An HTMLAllCollection has [[Call]] but no own Function name/length.
    // Start with the cell's ordinary prototype for interface installation.
    pub fn prepare_html_dda(&mut self, target: &JsObject, cell: &JsObject) -> JsResult<()> {
        unsafe {
            let ctx = self.owner.ctx;
            let prototype = JS_GetPrototype(ctx, cell.0.raw);
            let result = JS_SetPrototype(ctx, target.0.raw, prototype);
            JS_FreeValue(ctx, prototype);
            if result < 0 || JS_DeleteProperty(ctx, target.0.raw, quickjs::quickjs_atom::JS_ATOM_name, 0) < 0
                || JS_DeleteProperty(ctx, target.0.raw, quickjs::quickjs_atom::JS_ATOM_length, 0) < 0
            {
                return Err(self.take_exception());
            }
        }
        Ok(())
    }
    pub fn mark_html_dda(&self, object: &JsObject) {
        unsafe { JS_SetIsHTMLDDA(self.owner.ctx, object.0.raw) }
    }
    pub fn new_proxy(&mut self, target: JsObject, handler: JsObject) -> JsResult<JsObject> {
        self.validate_value(&Value::Object(target.clone()))?;
        self.validate_value(&Value::Object(handler.clone()))?;
        unsafe {
            let ctor = self.data().intrinsics["Proxy"];
            let mut args = [target.0.raw, handler.0.raw];
            let value = JS_CallConstructor(self.owner.ctx, ctor, 2, args.as_mut_ptr());
            match self.accept(value)? {
                Value::Object(o) => Ok(o),
                _ => unreachable!(),
            }
        }
    }
    pub fn new_promise_capability(&mut self) -> JsResult<(Value, Value, Value)> {
        unsafe {
            let mut resolving = [JS_UNDEFINED; 2];
            let promise = JS_NewPromiseCapability(self.owner.ctx, resolving.as_mut_ptr());
            if JS_IsException(promise) != 0 {
                for value in resolving {
                    JS_FreeValue(self.owner.ctx, value);
                }
                return self.accept(promise).map(|_| unreachable!());
            }
            Ok((
                Value::take(&self.owner, promise),
                Value::take(&self.owner, resolving[0]),
                Value::take(&self.owner, resolving[1]),
            ))
        }
    }
    /// Blink ScriptPromise::FromV8Value (script_promise.h:211-227): an actual
    /// Promise is accepted directly, without reading its constructor. Other
    /// values are adopted by a new native Promise resolver in this realm.
    pub fn promise_resolve(&mut self, value: &Value) -> JsResult<Value> {
        let raw = value.checked(self)?;
        if unsafe { JS_PromiseState(self.owner.ctx, raw) } >= 0 {
            return Ok(value.clone());
        }
        let (promise, resolve, _reject) = self.new_promise_capability()?;
        self.call(resolve, Value::Undefined, &[value.clone()])?;
        Ok(promise)
    }
    pub fn perform_promise_then(
        &mut self,
        promise: &Value,
        fulfilled: &Value,
        rejected: &Value,
    ) -> JsResult<()> {
        let promise = promise.checked(self)?;
        let fulfilled = fulfilled.checked(self)?;
        let rejected = rejected.checked(self)?;
        unsafe {
            if JS_PerformPromiseThen(self.owner.ctx, promise, fulfilled, rejected) < 0 {
                self.accept(JS_EXCEPTION).map(|_| ())
            } else {
                Ok(())
            }
        }
    }
    #[cfg(feature = "inspector")]
    pub fn inspector_promise(&mut self, value: &Value) -> Option<(bool,Option<Value>)> {
        let raw = value.checked(self).ok()?;
        let state = unsafe { JS_PromiseState(self.owner.ctx,raw) };
        if state < 0 { return None; }
        self.mark_promise_handled(value).ok()?;
        let result = (state != JS_PROMISE_PENDING).then(|| unsafe {
            Value::take(&self.owner, JS_PromiseResult(self.owner.ctx,raw))
        });
        Some((state == JS_PROMISE_REJECTED, result))
    }
    pub fn mark_promise_handled(&mut self, promise: &Value) -> JsResult<()> {
        let promise = promise.checked(self)?;
        unsafe {
            if JS_MarkPromiseHandled(self.owner.ctx, promise) < 0 {
                self.accept(JS_EXCEPTION).map(|_| ())
            } else {
                Ok(())
            }
        }
    }
    pub fn call(&mut self, function: Value, this: Value, args: &[Value]) -> JsResult<Value> {
        let f = function.checked(self)?;
        let this = this.checked(self)?;
        // Proxy Reflect fallbacks and browser callbacks usually have only a
        // few arguments. Keep their borrowed raw values on this call's stack;
        // larger calls retain the original checked, ordered Vec path.
        let mut inline_args = [JS_UNDEFINED; 8];
        let mut heap_args;
        let raw_args = if args.len() <= inline_args.len() {
            for (slot, value) in inline_args.iter_mut().zip(args) {
                *slot = value.checked(self)?;
            }
            &mut inline_args[..args.len()]
        } else {
            heap_args = args
                .iter()
                .map(|v| v.checked(self))
                .collect::<JsResult<Vec<_>>>()?;
            heap_args.as_mut_slice()
        };
        unsafe {
            self.accept(JS_Call(
                self.owner.ctx,
                f,
                this,
                raw_args.len() as i32,
                raw_args.as_mut_ptr(),
            ))
        }
    }
    pub fn eval(&mut self, source: &str) -> JsResult<Value> {
        self.eval_named(source, SourceType::Script, "<eval>")
    }
    /// qjsc.c output_object_code / quickjs-libc.c js_std_eval_binary contract.
    /// Compilation may be reused; every realm still executes the entire script.
    pub fn eval_bootstrap_named(&mut self, source: &str, name: &str) -> JsResult<Value> {
        if !matches!(name, "browser:dom-webidl" | "browser:window-webidl") {
            return self.eval_named(source, SourceType::Script, name);
        }
        let profile = browser_tracing::profile_input();
        let started = profile.then(std::time::Instant::now);
        let cached = BOOTSTRAP_BYTECODE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|entry| entry.name == name && entry.source == source)
                .map(|entry| entry.bytes.clone())
        });
        let hit = cached.is_some();
        // These API calls own their JSValue. JS_EvalFunction consumes exactly
        // the compiled reference, and serialized bytes are copied before free.
        let compiled = unsafe {
            if let Some(bytes) = cached {
                let raw = JS_ReadObject(
                    self.owner.ctx,
                    bytes.as_ptr(),
                    bytes.len(),
                    JS_READ_OBJ_BYTECODE,
                );
                if JS_IsException(raw) != 0 {
                    return Err(self.take_exception());
                }
                raw
            } else {
                let mut code = source.as_bytes().to_vec();
                code.push(0);
                let filename = CString::new(name).expect("static bootstrap name");
                // V8 js-function.cc:1449-1468. Platform bindings do not
                // expose their implementation as author JavaScript. Keep
                // debug locations but omit the generated WebIDL source.
                // Restore the runtime flags before any code can execute,
                // including on a compile error.
                let rt = JS_GetRuntime(self.owner.ctx);
                let saved = JS_GetStripInfo(rt);
                JS_SetStripInfo(rt, saved | JS_STRIP_SOURCE);
                let raw = JS_Eval(
                    self.owner.ctx,
                    code.as_ptr().cast(),
                    source.len(),
                    filename.as_ptr(),
                    JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY,
                );
                JS_SetStripInfo(rt, saved);
                if JS_IsException(raw) != 0 {
                    return Err(self.take_exception());
                }
                if source.len() <= 256 * 1024 {
                    let mut length = 0;
                    let buffer =
                        JS_WriteObject(self.owner.ctx, &mut length, raw, JS_WRITE_OBJ_BYTECODE);
                    if !buffer.is_null() {
                        if length <= 1024 * 1024 {
                            let bytes = Rc::new(std::slice::from_raw_parts(buffer, length).to_vec());
                            BOOTSTRAP_BYTECODE.with(|cache| {
                                let mut cache = cache.borrow_mut();
                                cache.retain(|entry| entry.name != name);
                                cache.push(BootstrapBytecode {
                                    name: name.into(),
                                    source: source.into(),
                                    bytes,
                                });
                            });
                        }
                        js_free(self.owner.ctx, buffer.cast());
                    } else {
                        // Caching is optional; an unsupported serialized feature
                        // must not turn a valid bootstrap into a page error.
                        JS_FreeValue(self.owner.ctx, JS_GetException(self.owner.ctx));
                    }
                }
                raw
            }
        };
        if let Some(start) = started {
            eprintln!(
                "javascript-bootstrap-code-profile name={name} hit={hit} prepare_ms={:.3}",
                start.elapsed().as_secs_f64() * 1000.
            );
        }
        unsafe { self.accept(JS_EvalFunction(self.owner.ctx, compiled)) }
    }

    pub fn eval_named(&mut self, source: &str, kind: SourceType, name: &str) -> JsResult<Value> {
        let profile = browser_tracing::profile_input();
        self.eval_named_profiled(source, kind, name, profile)
    }
    /// Compile a real global classic script, retaining UTF-16 (including lone
    /// surrogates) through QuickJS's own string codec. This is not indirect eval.
    pub(super) fn eval_classic_utf16(&mut self, source: &[u16], base_url: &str) -> JsResult<Value> {
        let source = Value::Str(self.intern_utf16(source));
        unsafe {
            let mut length = 0;
            let bytes = JS_ToCStringLen2(self.owner.ctx, &mut length, source.raw(), 0);
            if bytes.is_null() {
                return Err(self.take_exception());
            }
            let compiled = JS_Eval(
                self.owner.ctx,
                bytes,
                length,
                c"".as_ptr(),
                JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY,
            );
            JS_FreeCString(self.owner.ctx, bytes);
            let compiled = self.accept(compiled)?;
            assert_eq!(
                JS_SetCompiledScriptBaseURL(self.owner.ctx, compiled.raw(), base_url),
                0
            );
            let result =
                JS_EvalFunction(self.owner.ctx, JS_DupValue(self.owner.ctx, compiled.raw()));
            self.accept(result)
        }
    }
    fn eval_named_profiled(
        &mut self,
        source: &str,
        kind: SourceType,
        name: &str,
        profile: bool,
    ) -> JsResult<Value> {
        let started = profile.then(std::time::Instant::now);
        if profile && source.len() > 100_000 {
            eprintln!(
                "javascript-evaluate-start source={name:?} bytes={}",
                source.len()
            );
        }
        let mut code = source.as_bytes().to_vec();
        code.push(0);
        let name = CString::new(name).map_err(|_| self.type_error("Source name contains NUL"))?;
        let result = unsafe {
            // Official quickjs.c __JS_EvalInternal and JS_EvalFunction use the
            // same global this/closure inputs for global scripts. Splitting
            // those calls only attributes time; it retains the entire compile
            // and execution cost and does not cache, postpone or cancel work.
            // Modules retain their ordinary resolution/evaluation path.
            let split = profile && matches!(kind, SourceType::Script);
            let compile_started = split.then(std::time::Instant::now);
            let compiled_or_result = JS_Eval(
                self.owner.ctx,
                code.as_ptr().cast(),
                source.len(),
                name.as_ptr(),
                match kind {
                    SourceType::Script => JS_EVAL_TYPE_GLOBAL,
                    SourceType::Module => JS_EVAL_TYPE_MODULE,
                } | if split { JS_EVAL_FLAG_COMPILE_ONLY } else { 0 },
            );
            if let Some(compile_started) = compile_started {
                let compile_ms = compile_started.elapsed().as_secs_f64() * 1000.0;
                let execute_started = std::time::Instant::now();
                let compile_failed = JS_IsException(compiled_or_result) != 0;
                // JS_EvalFunction consumes the successful compiled reference.
                let value = if compile_failed {
                    compiled_or_result
                } else {
                    JS_EvalFunction(self.owner.ctx, compiled_or_result)
                };
                let execute_ms = if compile_failed {
                    0.0
                } else {
                    execute_started.elapsed().as_secs_f64() * 1000.0
                };
                eprintln!(
                    "javascript-evaluate-phase-profile source={:?} bytes={} compile_ms={compile_ms:.3} execute_ms={execute_ms:.3} compile_failed={compile_failed}",
                    name.to_string_lossy(),
                    source.len()
                );
                self.accept(value)
            } else {
                self.accept(compiled_or_result)
            }
        };
        if let Some(started) = started {
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            if elapsed > 50.0 {
                eprintln!(
                    "javascript-evaluate-profile source={:?} bytes={} ms={elapsed:.3}",
                    name.to_string_lossy(),
                    source.len()
                );
            }
        }
        result
    }
    pub fn make_error(&mut self, kind: ErrorKind, message: &str) -> Value {
        self.make_named_error(
            match kind {
                ErrorKind::Syntax => "SyntaxError",
                ErrorKind::Type => "TypeError",
                ErrorKind::Range => "RangeError",
            },
            message,
        )
    }
    pub fn make_plain_error(&mut self, message: &str) -> Value {
        self.make_named_error("Error", message)
    }
    pub(super) fn make_error_value(&mut self, message: Value) -> JsResult<Value> {
        self.make_intrinsic_error_value("Error", message)
    }
    pub(super) fn make_intrinsic_error_value(
        &mut self,
        name: &'static str,
        message: Value,
    ) -> JsResult<Value> {
        let raw = self.data().intrinsics[name];
        let function = unsafe { Value::take(&self.owner, JS_DupValue(self.owner.ctx, raw)) };
        self.call(function, Value::Undefined, &[message])
    }
    fn make_named_error(&mut self, name: &'static str, message: &str) -> Value {
        let raw = self.data().intrinsics[name];
        let function = unsafe { Value::take(&self.owner, JS_DupValue(self.owner.ctx, raw)) };
        let message = Value::Str(self.intern(message));
        self.call(function, Value::Undefined, &[message])
            .unwrap_or_else(|e| e)
    }
    pub fn type_error(&mut self, message: &str) -> Value {
        self.make_error(ErrorKind::Type, message)
    }
    pub fn range_error(&mut self, message: &str) -> Value {
        self.make_error(ErrorKind::Range, message)
    }
    /// An ordinary object with private, GC-traced host edges. The values in
    /// those slots are not JS properties and cannot be observed or overwritten
    /// through reflection. This is the host ownership half of a host wrapper.
    /// A platform object with a named-property interceptor (V8 instance
    /// template SetHandler). `holder` is retained and traced by the object.
    pub(super) fn new_named_properties_object(
        &mut self,
        prototype: Option<&JsObject>,
        holder: &Value,
        interceptor: Rc<dyn NamedPropertyInterceptor>,
    ) -> JsResult<JsObject> {
        let holder = holder.checked(self)?;
        if let Some(prototype) = prototype {
            self.validate_value(&Value::Object(prototype.clone()))?;
        }
        unsafe {
            // A wrapper created with its handlers takes the generated
            // prototype in install_prototype, like an ordinary traced cell.
            let raw = if interceptor.indexed() {
                JS_NewObjectClass(self.owner.ctx, named_properties_class() as i32)
            } else {
                JS_NewObjectProtoClass(
                    self.owner.ctx,
                    prototype.map_or(JS_NULL, |prototype| prototype.0.raw),
                    named_properties_class(),
                )
            };
            if JS_IsException(raw) != 0 {
                return Err(self.take_exception());
            }
            JS_SetOpaque(
                raw,
                Box::into_raw(Box::new(NamedPropertiesData {
                    interceptor,
                    holder: JS_DupValue(self.owner.ctx, holder),
                }))
                .cast(),
            );
            self.accept(raw)
                .map(|value| value.as_object().expect("named properties object").clone())
        }
    }
    /// Install the indexed property interceptor of this context's global
    /// object (V8 SetHandler(IndexedPropertyHandlerConfiguration) on the
    /// global's instance template).
    pub(super) fn set_global_indexed_interceptor(
        &mut self,
        interceptor: Rc<dyn IndexedPropertyInterceptor>,
    ) {
        unsafe {
            let global = JS_GetGlobalObject(self.owner.ctx);
            let key = JS_VALUE_GET_PTR(global) as usize;
            JS_FreeValue(self.owner.ctx, global);
            GLOBAL_INDEXED_INTERCEPTORS
                .with(|interceptors| interceptors.borrow_mut().insert(key, interceptor));
        }
    }
    pub(super) fn new_traced_object(
        &mut self,
        on_release: Option<Box<dyn FnOnce(), MemoryAllocator>>,
    ) -> JsResult<JsObject> {
        unsafe {
            let raw = JS_NewObjectClass(self.owner.ctx, traced_object_class() as i32);
            if JS_IsException(raw) != 0 {
                return Err(self.take_exception());
            }
            let owner = self.host_graph_allocator();
            let data = Box::new_in(
                TracedObjectData {
                    owner: owner.clone(),
                    references: HashMap::new_in(owner.clone()),
                    list: Vec::new_in(owner.clone()),
                    ephemerons: HashMap::new_in(owner.clone()),
                    on_release,
                },
                owner.clone(),
            );
            // traced_object_finalizer uses the allocator retained by data.
            let (ptr, _) = Box::into_raw_with_allocator(data);
            JS_SetOpaque(raw, ptr.cast());
            self.accept(raw)
                .map(|value| value.as_object().expect("traced object").clone())
        }
    }
    pub(super) fn set_traced_references(
        &mut self,
        object: &JsObject,
        values: &[Value],
    ) -> JsResult<Vec<Value>> {
        let object = Value::Object(object.clone()).checked(self)?;
        // Validate the whole update before acquiring ownership or changing the
        // old graph. Foreign-realm rejection cannot leave half an edge update.
        let raw = values
            .iter()
            .map(|value| value.checked(self))
            .collect::<JsResult<Vec<_>>>()?;
        unsafe {
            let data = JS_GetOpaque2(self.owner.ctx, object, traced_object_class())
                .cast::<TracedObjectData>();
            if data.is_null() {
                return Err(self.take_exception());
            }
            let mut replacement = Vec::with_capacity_in(raw.len(), (*data).owner.clone());
            replacement.extend(raw.into_iter().map(|value| JS_DupValue(self.owner.ctx, value)));
            let old = std::mem::replace(&mut (*data).list, replacement);
            // Transfer removed references to the caller's host stack scope;
            // a returned HostValue still needs to acquire its JS wrapper.
            Ok(old
                .into_iter()
                .map(|value| Value::take(&self.owner, value))
                .collect())
        }
    }
    /// Host write barrier for a single named reference slot. Updating one
    /// child edge never copies an owner's entire child list.
    pub(super) fn set_traced_reference(
        &mut self,
        object: &JsObject,
        slot: u64,
        value: Option<&JsObject>,
    ) -> JsResult<Option<JsObject>> {
        self.set_traced_value_reference(
            object,
            slot,
            value.map(|v| Value::Object(v.clone())).as_ref(),
        )
        .map(|old| old.map(|v| v.as_object().expect("host object edge").clone()))
    }
    pub(super) fn set_traced_value_reference(
        &mut self,
        object: &JsObject,
        slot: u64,
        value: Option<&Value>,
    ) -> JsResult<Option<Value>> {
        let raw = Value::Object(object.clone()).checked(self)?;
        let target = value.map(|value| value.checked(self)).transpose()?;
        unsafe {
            let data = JS_GetOpaque2(self.owner.ctx, raw, traced_object_class())
                .cast::<TracedObjectData>();
            if data.is_null() {
                return Err(self.take_exception());
            }
            let old = if let Some(target) = target {
                (*data)
                    .references
                    .insert(slot, JS_DupValue(self.owner.ctx, target))
            } else {
                (*data).references.remove(&slot)
            };
            Ok(old.map(|value| Value::take(&self.owner, value)))
        }
    }
    /// A private intrinsic WeakMap carries the ephemeron into QuickJS's own
    /// weak-map cycle collector. Neither key nor value is retained in Rust.
    /// Prepare allocates before the host graph's no-allocation commit phase.
    pub(super) fn new_ephemeron(&mut self, key: &JsObject, value: &JsObject) -> JsResult<JsObject> {
        let key = Value::Object(key.clone());
        let value = Value::Object(value.clone());
        self.validate_value(&key)?;
        self.validate_value(&value)?;
        let constructor = self.data().intrinsics["WeakMap"];
        let map = unsafe {
            self.accept(JS_CallConstructor(
                self.owner.ctx,
                constructor,
                0,
                ptr::null_mut(),
            ))?
        };
        let set = self.data().intrinsics["WeakMap.set"];
        let set = unsafe { Value::take(&self.owner, JS_DupValue(self.owner.ctx, set)) };
        self.call(set, map.clone(), &[key, value])?;
        Ok(map.as_object().expect("intrinsic WeakMap object").clone())
    }
    pub(super) fn set_traced_ephemeron(
        &mut self,
        object: &JsObject,
        slot: u64,
        map: Option<&JsObject>,
    ) -> JsResult<Option<JsObject>> {
        let raw = Value::Object(object.clone()).checked(self)?;
        let map = map
            .map(|map| Value::Object(map.clone()).checked(self))
            .transpose()?;
        unsafe {
            let data = JS_GetOpaque2(self.owner.ctx, raw, traced_object_class())
                .cast::<TracedObjectData>();
            if data.is_null() {
                return Err(self.take_exception());
            }
            let old = if let Some(map) = map {
                (*data)
                    .ephemerons
                    .insert(slot, JS_DupValue(self.owner.ctx, map))
            } else {
                (*data).ephemerons.remove(&slot)
            };
            Ok(old.map(|value| {
                Value::take(&self.owner, value)
                    .as_object()
                    .expect("private WeakMap")
                    .clone()
            }))
        }
    }
    #[cfg(test)]
    pub(super) fn collect_garbage(&mut self) {
        unsafe {
            JS_RunGC(self.owner.rt);
        }
    }

    pub(super) fn host_function_allocator(&self) -> &MemoryAllocator {
        &self.owner.agent.host_functions
    }
    pub(super) fn host_graph_allocator(&self) -> &MemoryAllocator {
        &self.owner.agent.host_graph
    }
    pub(super) fn module_source_allocator(&self) -> &MemoryAllocator {
        &self.owner.agent.module_sources
    }

    pub fn new_host_function(
        &mut self,
        callable: impl HostCallable + 'static,
        data: Vec<Value>,
        name: &str,
        length: u32,
    ) -> JsObject {
        let callable = Rc::new_in(callable, self.owner.agent.host_functions.clone());
        self.register_host_function(callable, data, name, length)
    }

    fn register_host_function(
        &mut self,
        callable: Rc<dyn HostCallable, MemoryAllocator>,
        data: Vec<Value>,
        name: &str,
        length: u32,
    ) -> JsObject {
        for value in &data {
            value.checked(self).expect("host capture realm");
        }
        let holder = Rc::new_in(Holder {
            callable: RefCell::new(Some(callable)),
            data_count: data.len(),
            realm: Rc::downgrade(&self.owner),
        }, self.owner.agent.host_functions.clone());
        {
            let mut registry = self.data().functions.borrow_mut();
            let threshold = &self.data().function_sweep_threshold;
            if registry.len() >= threshold.get() {
                registry.retain(|entry| entry.strong_count() != 0);
                // Scanning every 64 registrations is quadratic when thousands
                // of DOM proxy traps stay alive. Amortize against live entries;
                // dead-only churn retains the original 64-entry bound.
                threshold.set(registry.len().saturating_mul(2).max(64));
            }
            registry.push(Rc::downgrade(&holder));
        }
        unsafe {
            let capture = JS_NewObjectClass(self.owner.ctx, holder_class() as i32);
            if JS_IsException(capture) != 0 {
                panic!("host capture allocation: {:?}", self.take_exception());
            }
            let owner = Rc::allocator(&holder).clone();
            let (ptr, _) = Box::into_raw_with_allocator(Box::new_in(holder, owner));
            JS_SetOpaque(capture, ptr.cast());
            // Store JS captures in the engine's real CFunctionData array, whose
            // GC marker and finalizer already own and trace those references.
            let mut values = Vec::with_capacity(data.len() + 1);
            values.push(capture);
            for value in &data {
                values.push(value.checked(self).expect("host capture realm"));
            }
            let raw = JS_NewCFunctionData(
                self.owner.ctx,
                Some(dispatch),
                length as i32,
                0,
                values.len() as i32,
                values.as_mut_ptr(),
            );
            JS_FreeValue(self.owner.ctx, capture);
            let object = match self.accept(raw).expect("host callback allocation") {
                Value::Object(o) => o,
                _ => unreachable!(),
            };
            let value = Value::Str(self.intern(name));
            self.define_value(&object, "name", value, PropFlags::CONFIGURABLE);
            object
        }
    }
    pub fn new_callback_function(
        &mut self,
        callback: fn(&mut Context, &Value, &[Value], i32) -> JsResult<Value>,
        name: &str,
        length: u32,
        magic: i32,
    ) -> JsObject {
        self.new_host_function(
            Callback { callback, magic },
            Vec::new(),
            name,
            length,
        )
    }
    pub fn set_rejection_tracker(&mut self, tracker: Option<Box<dyn RejectionTracker>>) {
        self.data()
            .tracker_generation
            .set(self.data().tracker_generation.get().wrapping_add(1));
        self.data().tracker.replace(tracker);
        unsafe {
            JS_SetHostPromiseRejectionTracker(
                self.owner.rt,
                Some(rejection_dispatch),
                self.owner.callbacks.cast(),
            );
        }
    }
    pub(super) fn set_job_exception_handler(&mut self, handler: JobExceptionHandler) {
        assert!(self.data().job_exception_handler.set(handler).is_ok());
    }
    pub fn enqueue_job(&mut self, function: Value, args: Vec<Value>) -> JsResult<()> {
        let mut raw = vec![function.checked(self)?];
        // JS_EnqueueJob duplicates the raw arguments. Keep their owning values
        // alive until that duplication has finished.
        for value in &args {
            raw.push(value.checked(self)?);
        }
        unsafe {
            if JS_EnqueueJob(
                self.owner.ctx,
                Some(host_job),
                raw.len() as i32,
                raw.as_mut_ptr(),
            ) < 0
            {
                Err(self.take_exception())
            } else {
                Ok(())
            }
        }
    }
    /// Native Agent jobs carry only an immutable numeric payload in the same
    /// QuickJS job queue. Creating this envelope cannot run JS/GC while DOM
    /// still owns the primitive mutation borrow.
    pub fn enqueue_native_job(&mut self, callable: Rc<dyn HostCallable>) -> JsResult<()> {
        let id = self.data().next_native_job.get();
        self.data()
            .next_native_job
            .set(id.checked_add(1).expect("native job identity"));
        self.data().native_jobs.borrow_mut().insert(id, callable);
        let mut args = unsafe {
            [
                JS_NewUint32(self.owner.ctx, id as u32),
                JS_NewUint32(self.owner.ctx, (id >> 32) as u32),
            ]
        };
        let result =
            unsafe { JS_EnqueueJob(self.owner.ctx, Some(native_host_job), 2, args.as_mut_ptr()) };
        if result < 0 {
            self.data().native_jobs.borrow_mut().remove(&id);
            Err(self.take_exception())
        } else {
            Ok(())
        }
    }
    /// A Promise/native job or a dynamic import awaiting resumption.
    pub(super) fn has_pending_jobs(&self) -> bool {
        (unsafe { JS_IsJobPending(self.owner.rt) != 0 })
            || !self.data().pending_dynamic_imports.borrow().is_empty()
    }
    pub fn run_jobs_errors(&mut self) -> Vec<Value> {
        self.run_jobs_errors_profiled(browser_tracing::profile_input())
    }
    fn run_jobs_errors_profiled(&mut self, profile: bool) -> Vec<Value> {
        self.resume_dynamic_imports();
        let tracing = browser_tracing::enabled();
        let mut trace = browser_tracing::span("javascript", "JobDrain");
        let mut traced_jobs = 0usize;
        let started = profile.then(std::time::Instant::now);
        let mut jobs = 0usize;
        let mut execute_ms = 0.0f64;
        let mut max_ms = 0.0f64;
        let mut over_16ms = 0usize;
        let mut errors = Vec::new();
        unsafe {
            // A self-reposting Promise chain can keep the checkpoint alive
            // even when each job finishes before the next VM poll.
            let termination = self.owner.agent.termination.as_ref();
            while !termination.is_some_and(|signal| signal.load(Ordering::Acquire)) {
                let mut ctx = ptr::null_mut();
                let job_started = profile.then(std::time::Instant::now);
                // Use the same opt-in boundary accounting as callbacks. The
                // host job owns this scope; a reentrant host call is still
                // attributed to its enclosing entry. No per-binding spans.
                let boundary = super::bridge_profile::Measurement::start();
                let mut boundary_trace = boundary
                    .as_ref()
                    .map(|_| browser_tracing::span("javascript", "JobBoundary"));
                let n = JS_ExecutePendingJob(self.owner.rt, &mut ctx);
                self.resume_host_panic();
                if let Some(trace) = boundary_trace.as_mut() {
                    trace.set("executed", (n != 0) as u8 as f64);
                    trace.set("failed", (n < 0) as u8 as f64);
                    super::bridge_profile::Measurement::finish(boundary, trace);
                }
                drop(boundary_trace);
                let elapsed = job_started.map(|time| time.elapsed().as_secs_f64() * 1000.0);
                if n == 0 {
                    break;
                }
                if tracing {
                    traced_jobs += 1;
                }
                if n < 0 {
                    // The agent drains jobs for multiple realms. Report a failed
                    // callback in its own context before running the next job.
                    // QuickJS returns a null context if the job was its last owner.
                    if ctx.is_null() {
                        JS_FreeValue(self.owner.ctx, JS_GetException(self.owner.ctx));
                        continue;
                    }
                    let mut job = Context::borrowed(ctx);
                    let thrown = Value::take(&job.owner, JS_GetException(ctx));
                    let handler = job.data().job_exception_handler.get().cloned();
                    if !handler.is_some_and(|report| report(&mut job, &thrown)) {
                        errors.push(thrown);
                    }
                }
                if let Some(elapsed) = elapsed {
                    jobs += 1;
                    execute_ms += elapsed;
                    max_ms = max_ms.max(elapsed);
                    over_16ms += usize::from(elapsed >= 16.0);
                    // Every job is executed and included in sum/max/count. Bound
                    // diagnostic output by logging only jobs taking at least 1 ms.
                    if elapsed >= 1.0 {
                        eprintln!(
                            "javascript-pending-job-profile index={jobs} execute_ms={elapsed:.3} failed={}",
                            n < 0
                        );
                    }
                }
            }
        }
        trace.set("jobs", traced_jobs as f64);
        trace.set("errors", errors.len() as f64);
        if let Some(started) = started {
            if jobs > 0 {
                // Drain total includes per-job logs, exception ownership and
                // the final empty-queue check. The enclosing checkpoint timer
                // also includes this summary's output and error conversion.
                eprintln!(
                    "javascript-job-drain-profile jobs={jobs} errors={} execute_sum_ms={execute_ms:.3} max_ms={max_ms:.3} over_16ms={over_16ms} total_ms={:.3}",
                    errors.len(),
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
        errors
    }

    fn resume_dynamic_imports(&mut self) {
        let data = self.data();
        let pending = std::mem::take(&mut *data.pending_dynamic_imports.borrow_mut());
        let mut remaining = Vec::new();
        for import in pending {
            let state = data
                .loader
                .borrow_mut()
                .as_mut()
                .ok_or_else(|| "No module loader".to_owned())
                .and_then(|loader| loader.poll_dynamic(&import.url));
            match state {
                Ok(None) => remaining.push(import),
                Ok(Some(())) => unsafe {
                    let base = CString::new(import.base.as_str()).unwrap();
                    let specifier = CString::new(import.specifier.as_str()).unwrap();
                    JS_HostResumeDynamicImport(
                        self.owner.ctx,
                        import.resolve,
                        import.reject,
                        base.as_ptr(),
                        specifier.as_ptr(),
                        import.attributes,
                    );
                    JS_FreeValue(self.owner.ctx, import.resolve);
                    JS_FreeValue(self.owner.ctx, import.reject);
                    JS_FreeValue(self.owner.ctx, import.attributes);
                },
                Err(message) => unsafe {
                    let mut context = Context::borrowed(self.owner.ctx);
                    let error = context.make_plain_error(&message);
                    let mut reason = error.raw();
                    let result =
                        JS_Call(self.owner.ctx, import.reject, JS_UNDEFINED, 1, &mut reason);
                    JS_FreeValue(self.owner.ctx, result);
                    JS_FreeValue(self.owner.ctx, import.resolve);
                    JS_FreeValue(self.owner.ctx, import.reject);
                    JS_FreeValue(self.owner.ctx, import.attributes);
                },
            }
        }
        data.pending_dynamic_imports.borrow_mut().extend(remaining);
    }
    /// Install `loader` as the realm's module loader unless one is installed
    /// (a module evaluation's loader stays: it carries that graph's caches).
    pub fn ensure_module_loader(&mut self, loader: impl FnOnce() -> Box<dyn ModuleLoader>) {
        if self.data().loader.borrow().is_some() {
            return;
        }
        self.data().loader.replace(Some(loader()));
        unsafe {
            JS_SetModuleLoaderFunc(
                self.owner.rt,
                Some(module_normalize),
                Some(module_load),
                self.owner.callbacks.cast(),
            );
        }
    }
    pub fn with_module_loader<R>(
        &mut self,
        loader: Box<dyn ModuleLoader>,
        operation: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.data().loader.replace(Some(loader));
        unsafe {
            JS_SetModuleLoaderFunc(
                self.owner.rt,
                Some(module_normalize),
                Some(module_load),
                self.owner.callbacks.cast(),
            );
        }
        operation(self)
    }
    /// Requests come from QuickJS's compiled record, never a source scanner.
    pub fn module_requests(&mut self, module: &Value) -> JsResult<Vec<String>> {
        module.checked(self)?;
        if JS_VALUE_GET_TAG(module.raw()) != JS_TAG_MODULE {
            return Err(self.type_error("Invalid module"));
        }
        let pointer = JS_VALUE_GET_PTR(module.raw()).cast::<JSModuleDef>();
        let count = unsafe { JS_GetModuleRequestCount(self.owner.ctx, pointer) };
        if count < 0 {
            return Err(self.take_exception());
        }
        let mut requests = Vec::new();
        for index in 0..count {
            let atom = unsafe { JS_GetModuleRequestName(self.owner.ctx, pointer, index) };
            if atom == JS_ATOM_NULL as JSAtom {
                return Err(self.take_exception());
            }
            let raw = unsafe { JS_AtomToString(self.owner.ctx, atom) };
            unsafe {
                JS_FreeAtom(self.owner.ctx, atom);
            }
            let value = self.accept(raw)?;
            requests.push(self.to_rust_string(&value)?);
        }
        Ok(requests)
    }
    pub fn prepare_module_graph(&mut self, root_name: &str, root: &Value) -> JsResult<Vec<Value>> {
        fn visit(
            ctx: &mut Context,
            name: &str,
            module: &Value,
            seen: &mut foundation::IdMap<usize, Value>,
        ) -> JsResult<()> {
            module.checked(ctx)?;
            if JS_VALUE_GET_TAG(module.raw()) != JS_TAG_MODULE {
                return Err(ctx.type_error("Invalid module"));
            }
            let identity = JS_VALUE_GET_PTR(module.raw()) as usize;
            if ctx.data().prepared_modules.borrow().contains_key(&identity)
                || seen.contains_key(&identity)
            {
                return Ok(());
            }
            seen.insert(identity, module.clone());
            let mut children = Vec::new();
            for specifier in ctx.module_requests(module)? {
                let resolved = ctx
                    .data()
                    .loader
                    .borrow_mut()
                    .as_mut()
                    .ok_or_else(|| "Module resolver is unavailable".to_owned())
                    .and_then(|loader| loader.resolve(name, &specifier));
                let url = resolved.map_err(|message| ctx.type_error(&message))?;
                let compiled = ctx
                    .data()
                    .loader
                    .borrow()
                    .as_ref()
                    .and_then(|loader| loader.compiled(&url));
                let child = match compiled.or_else(|| ctx.lookup_module(&url)) {
                    Some(module) => {
                        module.checked(ctx)?;
                        ctx.data()
                            .modules
                            .borrow_mut()
                            .insert(url.clone(), module.clone());
                        module
                    }
                    None => {
                        let source = ctx
                            .data()
                            .loader
                            .borrow_mut()
                            .as_mut()
                            .ok_or_else(|| "Module resolver is unavailable".to_owned())
                            .and_then(|loader| loader.load(&url));
                        let source = source.map_err(|message| ctx.type_error(&message))?;
                        ctx.compile_module(&url, &source)?
                    }
                };
                children.push((url, child));
            }
            for (url, module) in children {
                visit(ctx, &url, &module, seen)?;
            }
            Ok(())
        }
        let mut seen = foundation::IdMap::new();
        visit(self, root_name, root, &mut seen)?;
        Ok(seen.into_values().collect())
    }
    pub fn mark_module_graph_prepared(&mut self, modules: Vec<Value>) {
        let mut prepared = self.data().prepared_modules.borrow_mut();
        for module in modules {
            prepared.insert(JS_VALUE_GET_PTR(module.raw()) as usize, module);
        }
    }
    pub fn lookup_module(&self, name: &str) -> Option<Value> {
        self.data().modules.borrow().get(name).cloned()
    }
    pub fn compile_module(&mut self, name: &str, source: &str) -> JsResult<Value> {
        let value = self.compile_module_unregistered(name, source)?;
        self.data()
            .modules
            .borrow_mut()
            .insert(name.to_owned(), value.clone());
        Ok(value)
    }
    pub fn compile_module_unregistered(&mut self, name: &str, source: &str) -> JsResult<Value> {
        let profile = browser_tracing::profile_input();
        let started = profile.then(std::time::Instant::now);
        if profile {
            eprintln!(
                "javascript-module-compile-start source={name:?} bytes={}",
                source.len()
            );
        }
        let result = unsafe {
            let mut code = source.as_bytes().to_vec();
            code.push(0);
            let filename =
                CString::new(name).map_err(|_| self.type_error("Module URL contains NUL"))?;
            let raw = JS_Eval(
                self.owner.ctx,
                code.as_ptr().cast(),
                source.len(),
                filename.as_ptr(),
                JS_EVAL_TYPE_MODULE | JS_EVAL_FLAG_COMPILE_ONLY | JS_EVAL_FLAG_HOST_NO_RESOLVE,
            );
            let value = self.accept(raw)?;
            set_import_meta(self.owner.ctx, JS_VALUE_GET_PTR(value.raw()).cast(), name)?;
            Ok(value)
        };
        if let Some(started) = started {
            eprintln!(
                "javascript-module-compile-profile source={name:?} bytes={} ms={:.3}",
                source.len(),
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        result
    }
    pub fn hydrate_classic_script(
        &mut self,
        bytes: &[u8],
        metadata: &JSCompiledSourceMetadata,
    ) -> JsResult<Value> {
        unsafe {
            let raw = JS_ReadObject(
                self.owner.ctx,
                bytes.as_ptr(),
                bytes.len(),
                JS_READ_OBJ_BYTECODE,
            );
            let value = self.accept(raw)?;
            if JS_VALUE_GET_TAG(value.raw()) != JS_TAG_FUNCTION_BYTECODE {
                return Err(self.type_error("Compiler output is not a classic script"));
            }
            if !JS_ImportCompiledSourceMetadata(self.owner.ctx, value.raw(), metadata) {
                return Err(self.type_error("Compiler source metadata is unavailable"));
            }
            Ok(value)
        }
    }
    pub fn evaluate_classic_script(&mut self, script: &Value) -> JsResult<Value> {
        script.checked(self)?;
        unsafe {
            self.accept(JS_EvalFunction(
                self.owner.ctx,
                JS_DupValue(self.owner.ctx, script.raw()),
            ))
        }
    }
    /// Hydrate only trusted in-process compiler output on this context owner.
    /// The module remains unresolved and unevaluated, as in CompileModule.
    pub fn hydrate_module_unregistered(
        &mut self,
        name: &str,
        bytes: &[u8],
        metadata: &JSCompiledSourceMetadata,
    ) -> JsResult<Value> {
        let profile = browser_tracing::profile_input();
        let started = profile.then(std::time::Instant::now);
        let result = unsafe {
            let raw = JS_ReadObject(
                self.owner.ctx,
                bytes.as_ptr(),
                bytes.len(),
                JS_READ_OBJ_BYTECODE,
            );
            let value = self.accept(raw)?;
            if JS_VALUE_GET_TAG(value.raw()) != JS_TAG_MODULE {
                return Err(self.type_error("Compiler output is not a module"));
            }
            if !JS_ImportCompiledSourceMetadata(self.owner.ctx, value.raw(), metadata) {
                return Err(self.type_error("Compiler source metadata is unavailable"));
            }
            set_import_meta(self.owner.ctx, JS_VALUE_GET_PTR(value.raw()).cast(), name)?;
            Ok(value)
        };
        if let Some(started) = started {
            eprintln!(
                "javascript-module-hydrate-profile source={name:?} bytes={} ms={:.3}",
                bytes.len(),
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        result
    }
    pub fn resolve_module(&mut self, module: &Value) -> JsResult<()> {
        module.checked(self)?;
        unsafe {
            if JS_ResolveModule(self.owner.ctx, module.raw()) < 0 {
                Err(self.take_exception())
            } else {
                Ok(())
            }
        }
    }
    pub fn evaluate_module(&mut self, module: &Value) -> JsResult<Value> {
        module.checked(self)?;
        unsafe {
            self.accept(JS_EvalFunction(
                self.owner.ctx,
                JS_DupValue(self.owner.ctx, module.raw()),
            ))
        }
    }
}
struct Callback {
    callback: fn(&mut Context, &Value, &[Value], i32) -> JsResult<Value>,
    magic: i32,
}
impl HostCallable for Callback {
    fn call(
        &self,
        ctx: &mut Context,
        this: &Value,
        args: &[Value],
        _: &[Value],
        _: &Value,
    ) -> JsResult<Value> {
        (self.callback)(ctx, this, args, self.magic)
    }
}

#[cold]
unsafe fn throw_host_panic(ctx: *mut JSContext) -> JSValue {
    let result = JS_Throw(ctx, JS_UNDEFINED);
    JS_SetUncatchableException(ctx, 1);
    result
}

impl Context {
    // The native caller owns the panic. JavaScript must unwind its frames
    // without exposing that failure to script catch handlers.
    unsafe fn invoke_host(
        &mut self,
        caller: *mut JSContext,
        callable: &dyn HostCallable,
        this: &Value,
        args: &[Value],
        captures: &[Value],
    ) -> JSValue {
        // An async function can reject its promise and return control to JS.
        // Do not reenter a host that is still unwinding the first failure.
        if self.owner.agent.host_panic.borrow().is_some() {
            return throw_host_panic(caller);
        }
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callable.call(self, this, args, captures, &Value::Undefined)
        }));
        match outcome {
            Ok(Ok(value)) => match value.checked(self) {
                Ok(raw) => JS_DupValue(caller, raw),
                Err(error) => JS_Throw(caller, JS_DupValue(caller, error.raw())),
            },
            Ok(Err(error)) => {
                throw_value(caller, self, error);
                JS_EXCEPTION
            }
            Err(payload) => {
                self.owner.agent.host_panic.replace(Some(payload));
                throw_host_panic(caller)
            }
        }
    }
}

unsafe fn dispatch(
    ctx: *mut JSContext,
    this: JSValueConst,
    argc: i32,
    argv: *mut JSValueConst,
    _magic: i32,
    data: *mut JSValue,
) -> JSValue {
    let opaque = JS_GetOpaque(*data, holder_class()).cast::<HostFunctionHolder>();
    if opaque.is_null() {
        return JS_ThrowTypeError(ctx, c"Invalid host capture".as_ptr());
    }
    let holder = &*opaque;
    // js_c_function_data_call passes the caller's Context; enter the
    // function's own realm (quickjs.c js_call_c_function: `ctx =
    // p->u.cfunc.realm`) while it is alive in this runtime. Values, the
    // pending exception and the stack frames are runtime-wide.
    let mut context = match holder.realm.upgrade() {
        Some(owner) if owner.rt == JS_GetRuntime(ctx) && owner.callback_context.ContextIsValid() => {
            Context {
                well_known: WellKnown {
                    owner: owner.clone(),
                },
                owner,
                primary: false,
            }
        }
        _ => Context::borrowed(ctx),
    };
    let function = holder.callable.borrow().as_ref().cloned();
    let Some(function) = function else {
        return JS_ThrowTypeError(ctx, c"Host realm has been released".as_ptr());
    };
    let captures = (0..holder.data_count)
        .map(|i| Value::take(&context.owner, JS_DupValue(ctx, *data.add(i + 1))))
        .collect::<Vec<_>>();
    let this = Value::take(&context.owner, JS_DupValue(ctx, this));
    // These are still owned, duplicated values for the entire host call,
    // including reentry. Only the temporary argument container is inline.
    let mut inline_args: [Value; 8] = std::array::from_fn(|_| Value::Undefined);
    let heap_args;
    let args = if argc as usize <= inline_args.len() {
        for (i, slot) in inline_args.iter_mut().take(argc as usize).enumerate() {
            *slot = Value::take(&context.owner, JS_DupValue(ctx, *argv.add(i)));
        }
        &inline_args[..argc as usize]
    } else {
        heap_args = (0..argc as usize)
            .map(|i| Value::take(&context.owner, JS_DupValue(ctx, *argv.add(i))))
            .collect::<Vec<_>>();
        heap_args.as_slice()
    };
    context.invoke_host(ctx, function.as_ref(), &this, args, &captures)
}
unsafe fn rejection_dispatch(
    ctx: *mut JSContext,
    promise: JSValueConst,
    reason: JSValueConst,
    handled: JS_BOOL,
    _opaque: *mut c_void,
) {
    let data = &*(JS_GetContextOpaque(ctx) as *const CallbackState);
    let mut context = Context::borrowed(ctx);
    // A rejected promise from a native failure must not call a tracker
    // that can synchronously enter script while the VM is unwinding.
    if context.owner.agent.host_panic.borrow().is_some() {
        return;
    }
    let promise = Value::take(&context.owner, JS_DupValue(ctx, promise));
    let reason = Value::take(&context.owner, JS_DupValue(ctx, reason));
    data.rejection_events
        .borrow_mut()
        .push_back((promise, reason, handled != 0));
    // A tracker may evaluate JS and synchronously trigger another rejection.
    // Release registry borrows before calling it and drain nested notifications
    // after the current call returns, preserving their order.
    if data.tracker_running.replace(true) {
        return;
    }
    struct Reset<'a>(&'a Cell<bool>);
    impl Drop for Reset<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }
    let _reset = Reset(&data.tracker_running);
    loop {
        let event = data.rejection_events.borrow_mut().pop_front();
        let Some((promise, reason, handled)) = event else {
            break;
        };
        let generation = data.tracker_generation.get();
        let tracker = data.tracker.borrow_mut().take();
        if let (Some(mut tracker), Some(promise)) = (tracker, promise.as_object()) {
            tracker.on_rejection(&mut context, promise, &reason, handled);
            if data.tracker_generation.get() == generation {
                data.tracker.replace(Some(tracker));
            }
        }
    }
}
unsafe fn host_job(ctx: *mut JSContext, argc: i32, argv: *mut JSValueConst) -> JSValue {
    JS_Call(ctx, *argv, JS_UNDEFINED, argc - 1, argv.add(1))
}
unsafe fn native_host_job(ctx: *mut JSContext, _: i32, argv: *mut JSValueConst) -> JSValue {
    let mut context = Context::borrowed(ctx);
    let mut low = 0u32;
    let mut high = 0u32;
    if JS_ToUint32(ctx, &mut low, *argv) < 0 || JS_ToUint32(ctx, &mut high, *argv.add(1)) < 0 {
        return JS_EXCEPTION;
    }
    let id = u64::from(low) | (u64::from(high) << 32);
    let callable = context.data().native_jobs.borrow_mut().remove(&id);
    let Some(callable) = callable else {
        return JS_UNDEFINED;
    }; // Realm teardown retired the payload.
    context.invoke_host(ctx, callable.as_ref(), &Value::Undefined, &[], &[])
}
unsafe fn dynamic_import(
    ctx: *mut JSContext,
    resolve: JSValueConst,
    reject: JSValueConst,
    base: JSValueConst,
    specifier: JSValueConst,
    attributes: JSValueConst,
    _opaque: *mut c_void,
) -> i32 {
    let data = &*JS_GetContextOpaque(ctx).cast::<CallbackState>();
    let base_ptr = JS_ToCString(ctx, base);
    let specifier_ptr = JS_ToCString(ctx, specifier);
    if base_ptr.is_null() || specifier_ptr.is_null() {
        if !base_ptr.is_null() {
            JS_FreeCString(ctx, base_ptr);
        }
        if !specifier_ptr.is_null() {
            JS_FreeCString(ctx, specifier_ptr);
        }
        return -1;
    }
    let base_string = CStr::from_ptr(base_ptr).to_string_lossy().into_owned();
    let specifier_string = CStr::from_ptr(specifier_ptr).to_string_lossy().into_owned();
    JS_FreeCString(ctx, base_ptr);
    JS_FreeCString(ctx, specifier_ptr);
    let request = data
        .loader
        .borrow_mut()
        .as_mut()
        .ok_or_else(|| "Not supported".to_owned())
        .and_then(|loader| loader.request_dynamic(&base_string, &specifier_string));
    match request {
        Ok(Some(url)) => {
            data.pending_dynamic_imports
                .borrow_mut()
                .push(PendingDynamicImport {
                    resolve: JS_DupValue(ctx, resolve),
                    reject: JS_DupValue(ctx, reject),
                    attributes: JS_DupValue(ctx, attributes),
                    base: base_string,
                    specifier: specifier_string,
                    url,
                });
            0
        }
        Ok(None) => {
            let message = format!("Unresolved dynamic module import: {specifier_string}");
            let mut context = Context::borrowed(ctx);
            let error = context.make_plain_error(&message);
            let mut reason = error.raw();
            let result = JS_Call(ctx, reject, JS_UNDEFINED, 1, &mut reason);
            if JS_IsException(result) != 0 {
                return -1;
            }
            JS_FreeValue(ctx, result);
            0
        }
        Err(message) => {
            let mut context = Context::borrowed(ctx);
            let error = context.make_plain_error(&message);
            let mut reason = error.raw();
            let result = JS_Call(ctx, reject, JS_UNDEFINED, 1, &mut reason);
            if JS_IsException(result) != 0 {
                return -1;
            }
            JS_FreeValue(ctx, result);
            0
        }
    }
}
unsafe fn consume_internal_module_promise(
    ctx: *mut JSContext,
    _: *mut JSModuleDef,
    promise: JSValueConst,
    _: *mut c_void,
) {
    let _ = JS_MarkPromiseHandled(ctx, promise);
}
unsafe fn module_normalize(
    ctx: *mut JSContext,
    base: *const c_char,
    specifier: *const c_char,
    _opaque: *mut c_void,
) -> *mut c_char {
    let data = &*(JS_GetContextOpaque(ctx) as *const CallbackState);
    let base = CStr::from_ptr(base).to_string_lossy();
    let specifier = CStr::from_ptr(specifier).to_string_lossy();
    let resolved = data
        .loader
        .borrow_mut()
        .as_mut()
        .ok_or_else(|| "Module loader is unavailable".to_owned())
        .and_then(|loader| loader.resolve(&base, &specifier));
    match resolved {
        Ok(url) => match CString::new(url) {
            Ok(url) => js_strdup(ctx, url.as_ptr()),
            Err(_) => {
                JS_ThrowTypeError(ctx, c"Module URL contains NUL".as_ptr());
                ptr::null_mut()
            }
        },
        Err(message) => {
            JS_ThrowTypeError(ctx, format_args!("{message}"));
            ptr::null_mut()
        }
    }
}
unsafe fn set_import_meta(
    ctx: *mut JSContext,
    module: *mut JSModuleDef,
    url: &str,
) -> JsResult<()> {
    let mut context = Context::borrowed(ctx);
    let meta = JS_GetImportMeta(ctx, module);
    if JS_IsException(meta) != 0 {
        return Err(context.take_exception());
    }
    let value = JS_NewStringLen(ctx, url.as_ptr().cast(), url.len());
    let ret = JS_DefinePropertyValueStr(
        ctx,
        meta,
        c"url".as_ptr(),
        value,
        JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE | JS_PROP_ENUMERABLE,
    );
    JS_FreeValue(ctx, meta);
    if ret < 0 {
        Err(context.take_exception())
    } else {
        Ok(())
    }
}
unsafe fn module_load(
    ctx: *mut JSContext,
    name: *const c_char,
    _opaque: *mut c_void,
) -> *mut JSModuleDef {
    let data = &*(JS_GetContextOpaque(ctx) as *const CallbackState);
    let name = CStr::from_ptr(name).to_string_lossy().into_owned();
    if let Some(module) = data.modules.borrow().get(&name) {
        return JS_VALUE_GET_PTR(module.raw()).cast();
    }
    let source = data
        .loader
        .borrow_mut()
        .as_mut()
        .ok_or_else(|| "Module loader is unavailable".to_owned())
        .and_then(|loader| loader.load(&name));
    match source {
        Ok(source) => {
            let mut code = source.as_bytes().to_vec();
            code.push(0);
            let filename = CString::new(name.as_bytes()).unwrap();
            let raw = JS_Eval(
                ctx,
                code.as_ptr().cast(),
                source.len(),
                filename.as_ptr(),
                JS_EVAL_TYPE_MODULE | JS_EVAL_FLAG_COMPILE_ONLY | JS_EVAL_FLAG_HOST_NO_RESOLVE,
            );
            if JS_IsException(raw) != 0 {
                return ptr::null_mut();
            }
            let module = JS_VALUE_GET_PTR(raw).cast();
            if let Err(error) = set_import_meta(ctx, module, &name) {
                JS_FreeValue(ctx, raw);
                JS_Throw(ctx, JS_DupValue(ctx, error.raw()));
                return ptr::null_mut();
            }
            let context = Context::borrowed(ctx);
            data.modules
                .borrow_mut()
                .insert(name.clone(), Value::take(&context.owner, raw));
            module
        }
        Err(message) => {
            JS_ThrowTypeError(ctx, format_args!("{message}"));
            ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_compile_execute_profile_matches_ordinary_eval() {
        for source in [
            "this === globalThis && (function(){return this})() === globalThis",
            "'use strict'; this === globalThis && (function(){return this})() === undefined",
            "var audit=0; let lexical=7; function update(){audit+=lexical}; update(); audit",
            "globalThis.audit=1; Promise.resolve().then(()=>audit++); audit",
            "globalThis.audit=2; eval('audit+=3'); audit",
            "globalThis.audit=1;\nthrow new TypeError('phase failure')",
            "globalThis.audit=1;\nlet broken = ;",
        ] {
            let mut outcomes = Vec::new();
            for profile in [false, true] {
                let mut context = Context::new();
                let result = context.eval_named_profiled(
                    source,
                    SourceType::Script,
                    "phase-test.js",
                    profile,
                );
                let outcome = match result {
                    Ok(value) => (true, context.to_rust_string(&value).unwrap(), None),
                    Err(error) => {
                        let location = context.take_exception_location();
                        let key = PropKey::from_string(&context.intern("stack"));
                        let value = context.get_property(&error, &key).unwrap();
                        (false, context.to_rust_string(&value).unwrap(), location)
                    }
                };
                let before_jobs = context
                    .eval("typeof audit === 'undefined' ? 'unset' : String(audit)")
                    .unwrap();
                let before_jobs = context.to_rust_string(&before_jobs).unwrap();
                assert!(context.run_jobs_errors().is_empty());
                let after_jobs = context
                    .eval("typeof audit === 'undefined' ? 'unset' : String(audit)")
                    .unwrap();
                let after_jobs = context.to_rust_string(&after_jobs).unwrap();
                outcomes.push((outcome, before_jobs, after_jobs));
            }
            assert_eq!(outcomes[0], outcomes[1], "phase split changed {source:?}");
        }
        // SourceType::Module remains on JS_Eval's normal module path.
        let mut outcomes = Vec::new();
        for profile in [false, true] {
            let mut context = Context::new();
            let value = context
                .eval_named_profiled(
                    "globalThis.audit = this === undefined; export const answer=42;",
                    SourceType::Module,
                    "phase-module.js",
                    profile,
                )
                .unwrap();
            let returned = context.to_rust_string(&value).unwrap();
            assert!(context.run_jobs_errors().is_empty());
            let value = context.eval("audit").unwrap();
            outcomes.push((returned, value.as_boolean()));
        }
        assert_eq!(outcomes[0], outcomes[1]);
        assert_eq!(outcomes[0].1, Some(true));
    }

    #[test]
    fn pending_job_profile_preserves_fifo_nested_jobs_and_failure_continuation() {
        let mut outcomes = Vec::new();
        for profile in [false, true] {
            let mut context = Context::new();
            context.eval("globalThis.order=[]").unwrap();
            for source in [
                "()=>{order.push('first'); Promise.resolve().then(()=>order.push('nested'))}",
                "()=>{order.push('throw'); throw new TypeError('job failure')}",
                "()=>order.push('last')",
            ] {
                let callback = context.eval(source).unwrap();
                context.enqueue_job(callback, Vec::new()).unwrap();
            }
            let errors = context.run_jobs_errors_profiled(profile);
            assert_eq!(errors.len(), 1);
            let failure = context.to_rust_string(&errors[0]).unwrap();
            let value = context.eval("order.join(',')").unwrap();
            let order = context.to_rust_string(&value).unwrap();
            assert_eq!(order, "first,throw,last,nested");
            assert_eq!(failure, "TypeError: job failure");
            assert!(context.run_jobs_errors_profiled(profile).is_empty());
            outcomes.push((order, failure));
        }
        assert_eq!(outcomes[0], outcomes[1]);
    }

    #[test]
    fn rope_concatenation_is_a_string_at_the_public_host_boundary() {
        let mut context = Context::new();
        let value = context.eval("'a'.repeat(600)+'b'.repeat(600)").unwrap();
        assert_eq!(
            value.as_string().unwrap().to_string_lossy(),
            format!("{}{}", "a".repeat(600), "b".repeat(600))
        );
    }

    #[test]
    fn exported_values_keep_their_runtime_alive_until_last_release() {
        let (value, owner) = {
            let mut context = Context::new();
            let value = context.eval("'kept value'").unwrap();
            (value, Rc::downgrade(&context.owner))
        };
        assert!(owner.upgrade().is_some());
        assert_eq!(value.as_string().unwrap().to_string_lossy(), "kept value");
        drop(value);
        assert!(owner.upgrade().is_none());
    }

    struct NestedTracker {
        seen: Rc<RefCell<Vec<String>>>,
    }
    impl RejectionTracker for NestedTracker {
        fn on_rejection(&mut self, ctx: &mut Context, _: &JsObject, reason: &Value, _: bool) {
            self.seen
                .borrow_mut()
                .push(ctx.to_rust_string(reason).unwrap());
            if self.seen.borrow().len() == 1 {
                ctx.eval("Promise.reject('nested')").unwrap();
            }
        }
    }
    #[test]
    fn rejection_tracker_can_reenter_js_without_losing_nested_notifications() {
        let mut context = Context::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        context.set_rejection_tracker(Some(Box::new(NestedTracker { seen: seen.clone() })));
        context.eval("Promise.reject('outer')").unwrap();
        assert_eq!(&*seen.borrow(), &["outer", "nested"]);
    }

    #[test]
    fn queued_arguments_keep_their_only_reference_until_enqueue_duplicates_them() {
        let mut context = Context::new();
        let function = context
            .eval("value=>{globalThis.audit=value.secret}")
            .unwrap();
        let value = context.eval("({secret:'must survive'})").unwrap();
        context.enqueue_job(function, vec![value]).unwrap();
        for _ in 0..100 {
            context.eval("({secret:'reuse'})").unwrap();
        }
        assert!(context.run_jobs_errors().is_empty());
        assert_eq!(
            context
                .eval("audit")
                .unwrap()
                .as_string()
                .unwrap()
                .to_string_lossy(),
            "must survive"
        );
    }

    struct DropTracked(Rc<std::cell::Cell<usize>>);
    impl Drop for DropTracked {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    impl HostCallable for DropTracked {
        fn call(
            &self,
            _: &mut Context,
            _: &Value,
            _: &[Value],
            _: &[Value],
            _: &Value,
        ) -> JsResult<Value> {
            Ok(Value::Undefined)
        }
    }
    #[test]
    fn traced_references_follow_their_agent_and_release_their_backing_storage() {
        let root = MemoryAllocator::new("QuickJS");
        let mut ctx = Context::with_allocator(1024 * 1024, root.clone());
        let owner = ctx.host_graph_allocator().clone();
        let live = || owner.stats().unwrap().live_bytes;
        let before = live();
        let object = ctx.new_traced_object(None).unwrap();
        let cell = live();
        assert!(cell > before);
        let target = ctx.new_object();
        ctx.set_traced_reference(&object, 7, Some(&target)).unwrap();
        let slots = live();
        assert!(slots > cell);
        ctx.set_traced_references(&object, &[Value::Object(target)]).unwrap();
        assert!(live() > slots);
        ctx.set_traced_references(&object, &[]).unwrap();
        assert_eq!(live(), slots);
        drop(object);
        assert_eq!(live(), before);
        drop(ctx);
        assert_eq!(root.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn host_function_allocations_are_isolated_and_released_with_the_agent() {
        let root = MemoryAllocator::new("QuickJS");
        let mut context = Context::with_allocator(1024 * 1024, root.clone());
        let owner = context.owner.agent.host_functions.clone();
        let before = owner.stats().unwrap().live_bytes;
        let function = context.new_host_function(
            DropTracked(Rc::new(std::cell::Cell::new(0))), vec![], "owned", 0,
        );
        let active = owner.stats().unwrap().live_bytes;
        assert!(active > before);
        drop(function);
        assert!(owner.stats().unwrap().live_bytes < active);
        drop(context);
        assert_eq!(root.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn collected_host_functions_release_their_host_captures_before_realm_teardown() {
        let count = Rc::new(std::cell::Cell::new(0));
        let mut context = Context::new();
        for _ in 0..1000 {
            let function = context.new_host_function(
                DropTracked(count.clone()),
                vec![],
                "temporary",
                0,
            );
            drop(function);
        }
        assert_eq!(count.get(), 1000);
        assert!(context.data().functions.borrow().len() <= 64);
        drop(context);
        assert_eq!(count.get(), 1000);
    }
    #[test]
    fn capture_registry_remains_bounded_with_live_functions_and_dead_churn() {
        let count = Rc::new(Cell::new(0));
        let mut context = Context::new();
        let retained: Vec<_> = (0..1024)
            .map(|_| {
                context.new_host_function(
                    DropTracked(count.clone()),
                    vec![],
                    "retained",
                    0,
                )
            })
            .collect();
        for _ in 0..10000 {
            drop(context.new_host_function(
                DropTracked(count.clone()),
                vec![],
                "temporary",
                0,
            ));
            assert!(context.data().functions.borrow().len() <= 2 * 1024 + 64);
        }
        assert_eq!(count.get(), 10000);
        assert!(context
            .call(Value::Object(retained[0].clone()), Value::Undefined, &[])
            .is_ok());
        drop(retained);
        for _ in 0..3000 {
            drop(context.new_host_function(
                DropTracked(count.clone()),
                vec![],
                "retire",
                0,
            ));
        }
        assert!(context.data().functions.borrow().len() <= 64);
        assert_eq!(count.get(), 14024);
        drop(context);
        assert_eq!(count.get(), 14024);
    }

    #[test]
    fn engine_marks_host_capture_values_in_an_unreachable_js_cycle() {
        let count = Rc::new(std::cell::Cell::new(0));
        let mut context = Context::new();
        let immediate = context.new_object();
        let weak_immediate = WeakObject::new(&immediate);
        drop(immediate);
        assert!(
            weak_immediate.upgrade().is_none(),
            "weak slot retained an acyclic object"
        );
        drop(weak_immediate);
        let weak;
        {
            let object = context.new_object();
            weak = WeakObject::new(&object);
            assert_eq!(weak.identity(), object.identity());
            assert!(weak.upgrade().as_ref() == Some(&object));
            let function = context.new_host_function(
                DropTracked(count.clone()),
                vec![Value::Object(object.clone())],
                "cyclic",
                0,
            );
            context.define_value(
                &object,
                "callback",
                Value::Object(function),
                PropFlags::C_W_E,
            );
        }
        assert_eq!(count.get(), 0);
        unsafe {
            JS_RunGC(context.owner.rt);
        }
        assert_eq!(count.get(), 1);
        assert!(weak.upgrade().is_none());
        // A collected slot cannot alias another allocation, and the slot's
        // runtime ownership also permits release after its Context is dropped.
        for _ in 0..1000 {
            drop(context.new_object());
        }
        assert!(weak.upgrade().is_none());
        let released = Rc::new(Cell::new(0));
        let first = context.new_traced_object(None).unwrap();
        let count = released.clone();
        let second = context
            .new_traced_object(Some(Box::new_in(move || count.set(count.get() + 1), MemoryAllocator::default())))
            .unwrap();
        let weak_first = WeakObject::new(&first);
        let weak_second = WeakObject::new(&second);
        context
            .set_traced_references(&first, &[Value::Object(second.clone())])
            .unwrap();
        context
            .set_traced_references(&second, &[Value::Object(first.clone())])
            .unwrap();
        drop(second);
        let mut foreign = Context::new();
        let foreign_object = foreign.new_object();
        assert!(
            context
                .set_traced_references(
                    &first,
                    &[Value::Object(first.clone()), Value::Object(foreign_object),]
                )
                .is_err(),
            "foreign realm edge was admitted"
        );
        drop(foreign);
        unsafe {
            JS_RunGC(context.owner.rt);
        }
        assert!(
            weak_second.upgrade().is_some(),
            "reachable host edge was dropped"
        );
        assert_eq!(released.get(), 0);
        drop(first);
        unsafe {
            JS_RunGC(context.owner.rt);
        }
        assert!(weak_first.upgrade().is_none() && weak_second.upgrade().is_none());
        assert_eq!(released.get(), 1, "host-only cycle was retained");
        drop(context);
        assert!(weak.upgrade().is_none());
        drop(weak);
        drop(weak_first);
        drop(weak_second);
    }

    #[test]
    fn public_host_seam_rejects_foreign_objects_at_all_ownership_entry_points() {
        let mut source = Context::new();
        let foreign = source.eval("({secret:17})").unwrap();
        let foreign_object = foreign.as_object().unwrap().clone();
        let mut target = Context::new();
        let local = target.new_object();
        let key = PropKey::from_string(&target.intern("foreign"));
        assert!(!target.define_own(
            &local,
            key.clone(),
            Property::Data(foreign.clone(), PropFlags::C_W_E)
        ));
        assert!(target.has_property(&foreign_object, &key).is_err());
        assert!(target
            .set_prototype_of(&local, Some(foreign_object.clone()))
            .is_err());
        assert!(target.set_prototype_of(&foreign_object, None).is_err());
        assert!(target
            .new_proxy(foreign_object.clone(), local.clone())
            .is_err());
        assert!(target.new_proxy(local.clone(), foreign_object).is_err());
        assert!(target.resolve_module(&foreign).is_err());
        assert!(target.evaluate_module(&foreign).is_err());
        drop(source);
        assert_eq!(target.eval("1+2").unwrap().as_number(), Some(3.0));
    }

    #[test]
    #[cfg(panic = "unwind")]
    fn host_failure_unwinds_the_calling_realm_and_job_before_resuming() {
        struct Fail(Rc<Cell<u32>>);
        impl HostCallable for Fail {
            fn call(
                &self,
                _: &mut Context,
                _: &Value,
                _: &[Value],
                _: &[Value],
                _: &Value,
            ) -> JsResult<Value> {
                self.0.set(self.0.get() + 1);
                std::panic::panic_any(73u32)
            }
        }

        let mut caller = Context::new();
        let mut child = caller.new_child();
        let calls = Rc::new(Cell::new(0));
        let fail = child.new_host_function(Fail(calls.clone()), Vec::new(), "fail", 0);
        let global = caller.global();
        caller.define_value(&global, "fail", Value::Object(fail), PropFlags::C_W_E);
        for script in [
            Some("try { fail() } catch (_) { globalThis.caught = true }"),
            Some("(async () => { fail() })(); fail()"),
            None,
        ] {
            calls.set(0);
            let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if let Some(script) = script {
                    let _ = caller.eval(script);
                } else {
                    child.enqueue_native_job(Rc::new(Fail(calls.clone()))).unwrap();
                    caller.run_jobs_errors();
                }
            }))
            .unwrap_err();
            assert_eq!(payload.downcast_ref::<u32>(), Some(&73));
            assert_eq!(calls.get(), 1);
            assert!(!caller.is_in_context());
            assert!(!caller.is_execution_terminating());
            assert!(!caller.has_pending_jobs());
            let value = caller
                .eval("try { throw 1 } catch (e) { e === 1 && !globalThis.caught }")
                .unwrap();
            assert_eq!(value.as_boolean(), Some(true));
        }
    }

    #[test]
    fn inline_callback_arguments_preserve_reentry_order_receiver_and_exceptions() {
        struct Forward(Value);
        impl HostCallable for Forward {
            fn call(
                &self,
                ctx: &mut Context,
                this: &Value,
                args: &[Value],
                _: &[Value],
                _: &Value,
            ) -> JsResult<Value> {
                ctx.call(self.0.clone(), this.clone(), args)
            }
        }
        let mut ctx = Context::new();
        let receiver = ctx.eval("({marker:17})").unwrap();
        let callback = ctx
            .eval(
                r#"(function(){
            if(this.marker!==17)throw Error('receiver');
            for(let i=0;i<arguments.length;i++){
                if(arguments[i].marker!==i)throw Error('argument order');
            }
            if(arguments.length===9)throw new RangeError('nine');
            return arguments.length;
        })"#,
            )
            .unwrap();
        let forward =
            Value::Object(ctx.new_host_function(Forward(callback), vec![], "forward", 0));
        for len in [0, 8, 9] {
            let args: Vec<_> = (0..len)
                .map(|i| ctx.eval(&format!("({{marker:{i}}})")).unwrap())
                .collect();
            let result = ctx.call(forward.clone(), receiver.clone(), &args);
            if len == 9 {
                assert_eq!(
                    ctx.format_exception(&result.unwrap_err()),
                    "RangeError: nine"
                );
            } else {
                assert_eq!(result.unwrap().as_number(), Some(len as f64));
            }
        }
        assert_eq!(ctx.eval("1+2").unwrap().as_number(), Some(3.0));
    }

    struct ForeignReturn(Value);
    impl HostCallable for ForeignReturn {
        fn call(
            &self,
            _: &mut Context,
            _: &Value,
            _: &[Value],
            _: &[Value],
            _: &Value,
        ) -> JsResult<Value> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn callback_cannot_transfer_an_object_between_runtimes() {
        let mut source = Context::new();
        let foreign = source.eval("({secret: 17})").unwrap();
        let mut target = Context::new();
        let callback =
            target.new_host_function(ForeignReturn(foreign), Vec::new(), "foreign", 0);
        let global = target.global();
        target.define_value(
            &global,
            "foreign",
            Value::Object(callback),
            PropFlags::C_W_E,
        );
        let result = target
            .eval("try { foreign(); 'bad' } catch(e) { e.name+':'+e.message }")
            .unwrap();
        assert_eq!(
            result.as_string().unwrap().to_string_lossy(),
            "TypeError:Value belongs to another realm"
        );
        assert_eq!(target.eval("1+2").unwrap().as_number(), Some(3.0));
    }
}

mod clone;
pub(in crate::quickjs_javascript_runtime) use clone::{CloneFailure, CloneHostHooks};

/// quickjs.c's JSTypedArrayEnum order (JS_TYPED_ARRAY_UINT8C ..
/// JS_TYPED_ARRAY_FLOAT64), which is also its typed array class order.
const TYPED_ARRAY_NAMES: [&str; 12] = [
    "Uint8ClampedArray",
    "Int8Array",
    "Uint8Array",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "BigInt64Array",
    "BigUint64Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
];
