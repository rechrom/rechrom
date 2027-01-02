#![allow(non_snake_case, non_camel_case_types)]

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

// cpp: javascript/javascript_runtime.h:17-17
pub type HostObjectId = u64;

/// The host object id of a realm's global object (the Window). The global
/// lives as long as its realm, as V8 keeps a context's global proxy alive
/// while the context is current: no traced host edge, wrapper or collector
/// release ever owns or retires it. Native code names it with this constant,
/// never as a bare `0`, so "the Window" is not confused with "no object".
pub const GLOBAL_HOST_OBJECT_ID: HostObjectId = 0;

// cpp: javascript/javascript_runtime.h:19-25
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JavaScriptUndefined;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JavaScriptNull;

// cpp: javascript/javascript_runtime.h:27-75
#[derive(Clone, Default)]
pub struct JavaScriptValue {
    storage: Option<Rc<dyn Any>>,
    weak_factory: Option<fn(&dyn Any) -> WeakJavaScriptValue>,
}

/// A script value held by a traced native field. The owner publishes a
/// ValueReference edge before relinquishing the strong temporary handle.
#[derive(Clone, Default)]
pub struct WeakJavaScriptValue {
    storage: Option<Rc<dyn WeakJavaScriptValueStorage>>,
}
pub trait WeakJavaScriptValueStorage: Any {
    fn Upgrade(&self) -> Option<JavaScriptValue>;
}
pub trait JavaScriptValueStorage: Any {
    fn Downgrade(&self) -> WeakJavaScriptValue;
}
impl WeakJavaScriptValue {
    pub fn new<T: WeakJavaScriptValueStorage>(storage: T) -> Self {
        Self {
            storage: Some(Rc::new(storage)),
        }
    }
    pub fn Upgrade(&self) -> Option<JavaScriptValue> {
        self.storage.as_ref()?.Upgrade()
    }
}

impl JavaScriptValue {
    pub fn new<T: Any>(storage: T) -> Self {
        Self {
            storage: Some(Rc::new(storage)),
            weak_factory: None,
        }
    }

    pub fn new_traced<T: JavaScriptValueStorage>(storage: T) -> Self {
        Self {
            storage: Some(Rc::new(storage)),
            weak_factory: Some(|value| {
                value
                    .downcast_ref::<T>()
                    .expect("script value storage")
                    .Downgrade()
            }),
        }
    }
    pub fn Downgrade(&self) -> Option<WeakJavaScriptValue> {
        Some((self.weak_factory?)(self.storage.as_deref()?))
    }

    pub fn IsValid(&self) -> bool {
        self.storage.is_some()
    }

    pub fn Implementation<T: Any>(&self) -> Option<&T> {
        self.storage.as_ref()?.downcast_ref::<T>()
    }
}

impl PartialEq for JavaScriptValue {
    fn eq(&self, other: &Self) -> bool {
        match (&self.storage, &other.storage) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl std::fmt::Debug for JavaScriptValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JavaScriptValue")
            .field("valid", &self.IsValid())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Default)]
pub struct JavaScriptFunction {
    storage: Option<Rc<dyn JavaScriptFunctionStorage, memory_allocator::MemoryAllocator>>,
}

pub trait JavaScriptFunctionStorage: Any {
    fn FunctionAllocator(&self) -> memory_allocator::MemoryAllocator {
        Default::default()
    }
    fn AsAny(&self) -> &dyn Any;
    fn IsSameFunction(&self, other: &dyn JavaScriptFunctionStorage) -> bool;
    fn Downgrade(&self) -> WeakJavaScriptFunction;
}

/// A non-owning callback identity. Its host owner must publish the actual
/// function edge through HostObjectTraceSource before releasing a strong handle.
#[derive(Clone, Default)]
pub struct WeakJavaScriptFunction {
    storage: Option<Rc<dyn WeakJavaScriptFunctionStorage>>,
}
pub trait WeakJavaScriptFunctionStorage: Any {
    fn Upgrade(&self) -> Option<JavaScriptFunction>;
}
impl WeakJavaScriptFunction {
    pub fn new<T: WeakJavaScriptFunctionStorage>(storage: T) -> Self {
        Self {
            storage: Some(Rc::new(storage)),
        }
    }
    pub fn Upgrade(&self) -> Option<JavaScriptFunction> {
        self.storage.as_ref()?.Upgrade()
    }
}
impl std::fmt::Debug for JavaScriptFunction {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JavaScriptFunction")
            .field("valid", &self.IsValid())
            .finish_non_exhaustive()
    }
}

impl JavaScriptFunction {
    pub fn new<T: JavaScriptFunctionStorage>(storage: T) -> Self {
        let owner = storage.FunctionAllocator();
        Self {
            storage: Some(Rc::new_in(storage, owner)),
        }
    }

    pub fn IsValid(&self) -> bool {
        self.storage.is_some()
    }
    pub fn Downgrade(&self) -> WeakJavaScriptFunction {
        self.storage
            .as_ref()
            .map_or_else(WeakJavaScriptFunction::default, |storage| {
                storage.Downgrade()
            })
    }

    pub fn Implementation<T: Any>(&self) -> Option<&T> {
        self.storage.as_ref()?.AsAny().downcast_ref::<T>()
    }
}

impl PartialEq for JavaScriptFunction {
    fn eq(&self, other: &Self) -> bool {
        match (&self.storage, &other.storage) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b) || a.IsSameFunction(b.as_ref()),
            _ => false,
        }
    }
}

#[derive(Clone, Default)]
pub struct JavaScriptRealm {
    storage: Option<Rc<RefCell<dyn Any>>>,
    native_microtasks: Option<Rc<dyn JavaScriptAgentMicrotasks>>,
    host_runtime_data: Option<Rc<dyn Any>>,
}

pub type JavaScriptNativeMicrotask = Box<dyn FnOnce(Option<&mut dyn JavaScriptHostRuntime>)>;
#[derive(Clone, Copy, Debug)]
pub enum NativeMicrotaskEnqueueError {
    RealmDestroyed,
    AllocationFailed,
}
/// The document Agent queue. A realm binds its Promise queue; a scriptless
/// Agent has only native delegates and lends no runtime at its checkpoint.
/// Enqueuing never executes script or borrows the enclosing ScriptEngine.
pub trait JavaScriptAgentMicrotasks {
    fn Enqueue(&self, task: JavaScriptNativeMicrotask) -> Result<(), NativeMicrotaskEnqueueError>;
}

// Non-owning source runtime binding. The engine owns the realm; a Window
// retains only its validity, avoiding Window -> realm -> host -> Window cycles.
#[derive(Clone, Default)]
pub struct WeakJavaScriptRealm {
    storage: Option<std::rc::Weak<RefCell<dyn Any>>>,
    native_microtasks: Option<std::rc::Weak<dyn JavaScriptAgentMicrotasks>>,
    host_runtime_data: Option<std::rc::Weak<dyn Any>>,
}
impl WeakJavaScriptRealm {
    pub fn IsValid(&self) -> bool {
        self.storage.as_ref().is_some_and(|s| s.strong_count() != 0)
    }
    /// Upgrade the original Context identity, without selecting the frame's
    /// current realm. Its native Agent queue is the same shared queue.
    pub fn Upgrade(&self) -> Option<JavaScriptRealm> {
        Some(JavaScriptRealm {
            storage: Some(self.storage.as_ref()?.upgrade()?),
            host_runtime_data: self
                .host_runtime_data
                .as_ref()
                .and_then(std::rc::Weak::upgrade),
            native_microtasks: match &self.native_microtasks {
                Some(queue) => Some(queue.upgrade()?),
                None => None,
            },
        })
    }
}
impl JavaScriptRealm {
    pub fn Downgrade(&self) -> WeakJavaScriptRealm {
        WeakJavaScriptRealm {
            storage: self.storage.as_ref().map(Rc::downgrade),
            native_microtasks: self.native_microtasks.as_ref().map(Rc::downgrade),
            host_runtime_data: self.host_runtime_data.as_ref().map(Rc::downgrade),
        }
    }
    pub fn new<T: Any>(storage: T) -> Self {
        Self {
            storage: Some(Rc::new(RefCell::new(storage))),
            native_microtasks: None,
            host_runtime_data: None,
        }
    }
    pub fn WithNativeMicrotasks<T: Any>(
        storage: T,
        queue: Rc<dyn JavaScriptAgentMicrotasks>,
    ) -> Self {
        Self {
            storage: Some(Rc::new(RefCell::new(storage))),
            native_microtasks: Some(queue),
            host_runtime_data: None,
        }
    }
    pub(crate) fn WithHostRuntimeData(mut self, data: Rc<dyn Any>) -> Self {
        self.host_runtime_data = Some(data);
        self
    }
    pub(crate) fn HostRuntimeData<T: Any>(&self) -> Option<&T> {
        self.host_runtime_data.as_deref()?.downcast_ref()
    }
    pub fn NativeMicrotasks(&self) -> Option<Rc<dyn JavaScriptAgentMicrotasks>> {
        self.native_microtasks.clone()
    }

    pub fn IsValid(&self) -> bool {
        self.storage.is_some()
    }

    pub fn WithImplementation<T: Any, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let storage = self.storage.as_ref()?;
        let mut storage = storage.borrow_mut();
        Some(f(storage.downcast_mut::<T>()?))
    }
}

impl PartialEq for JavaScriptRealm {
    fn eq(&self, other: &Self) -> bool {
        match (&self.storage, &other.storage) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

// cpp: javascript/javascript_runtime.h:77-115
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostObjectRef {
    pub id: HostObjectId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostMethodRef {
    pub receiver: HostObjectId,
    pub name: String,
}

/// An ordinary host function. The callback receives the actual JavaScript
/// `this`, followed by captured data and call arguments. Captured values must
/// be owned and traced by the JavaScript engine, just like closure captures.
/// A bound callback receiver is retained through the same engine-owned graph.
#[derive(Clone)]
pub struct HostFunctionBinding {
    pub name: String,
    pub length: u32,
    pub callback: HostMethodRef,
    pub data: Vec<HostValue>,
    /// The function's ExceptionContext (a generated attribute getter's
    /// kAttributeGet): added to the message of an exception the callback
    /// answers with, as for a binding member.
    pub exception_context: Option<HostExceptionContext>,
}

/// Web IDL conversion the engine applies to a named setter's value before
/// the host callback, as the generated V8 binding does
/// (V8CSSStyleDeclaration::NamedPropertySetterCallback converts with
/// NativeValueTraits<IDLStringLegacyNullToEmptyString>).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostNamedSetterConversion {
    /// The original value (primitives and wrappers as ordinary arguments).
    #[default]
    Any,
    /// `[LegacyNullToEmptyString] DOMString`: null becomes "", any other value
    /// takes ToString. An object is converted only after the query callback
    /// intercepts its name, so a non-intercepted assignment runs no author
    /// toString (css_style_declaration.cc AnonymousNamedSetter resolves the
    /// property before converting).
    LegacyNullToEmptyString,
    /// `DOMString`: ToString of any value (a Symbol throws), as
    /// V8Storage::NamedPropertySetterCallback converts with
    /// NativeValueTraits<IDLString>.
    DOMString,
}

/// The host member of a Window realm's global indexed property getter: V8
/// ObjectTemplate::SetHandler(IndexedPropertyHandlerConfiguration) on the
/// global's instance template, as Blink's generated V8Window installs for
/// window.idl `[NotEnumerable, CrossOrigin] getter Window (unsigned long
/// index)`. The runtime calls it as a `kCall` on the global (receiver 0)
/// with the index as its one `Number` argument, after the global's own
/// properties missed; an answer with `handled: false` is "not intercepted"
/// and the lookup continues on the prototype chain. Installed only on a
/// realm whose host is a Window (`JavaScriptHostBindings::IsWindowHost`).
pub const GLOBAL_INDEXED_GETTER: &str = "__idlGlobalIndexedGetter";

/// Read-only indexed and named getters on the wrapper's instance template
/// (Blink bind_gen/interface.py make_named_property_handler). Indexed
/// properties are enumerable independently of the named getter.
#[derive(Clone, Copy)]
pub struct HostIndexedAndNamedProperties {
    pub getter: &'static str,
    pub query: &'static str,
    pub enumerator: &'static str,
    pub override_builtins: bool,
    pub enumerable_names: bool,
}

/// One platform object with a named property interceptor: V8
/// ObjectTemplate::SetHandler(NamedPropertyHandlerConfiguration) with
/// kNonMasking | kOnlyInterceptStrings, as the generated bindings install for
/// an interface with a named getter/setter and no [LegacyOverrideBuiltIns]
/// (for example V8CSSStyleDeclaration). Inherited properties shadow named
/// ones; a callback that answers `handled: false` lets the ordinary
/// operation proceed. Callbacks are host `kCall`s on `holder` with the
/// property name (and, for the setter, the converted value) as arguments.
#[derive(Clone)]
pub struct HostNamedPropertiesBinding {
    /// The host wrapper the callbacks receive and the new object retains.
    pub holder: HostValue,
    /// The new object becomes the holder id's wrapper (a platform object
    /// whose own instance template carries the interceptor, as V8's
    /// V8CSSStyleDeclaration wrappers do): host values of that id convert
    /// to it and it converts back to that id.
    pub wrapper: bool,
    /// The interface prototype object (or null).
    pub prototype: HostValue,
    pub getter: String,
    pub setter: String,
    pub query: String,
    pub setter_conversion: HostNamedSetterConversion,
    /// The named property deleter (V8 NamedPropertyDeleterCallback; Web IDL
    /// 3.9.4 [[Delete]]), called with the name of a visible named property;
    /// a `Boolean(false)` answer is a failed deletion. Empty: no deleter, so
    /// a visible named property cannot be deleted.
    pub deleter: String,
    /// The enumerator (V8 NamedPropertyEnumeratorCallback; Web IDL 3.9.6
    /// [[OwnPropertyKeys]]): answers the supported property names as an
    /// `Array` of strings. Empty: no named property is enumerated.
    pub enumerator: String,
}

#[derive(Clone)]
pub enum HostValue {
    Undefined(JavaScriptUndefined),
    Null(JavaScriptNull),
    Boolean(bool),
    Number(f64),
    String(String),
    /// JavaScript/WTF-16 code units. Use for strings containing lone surrogates.
    /// Ordinary UTF-8 callers may continue constructing String.
    String16(Rc<[u16]>),
    /// Immutable binary payload materialized as an ArrayBuffer in the target
    /// realm.  This keeps Fetch/XHR bytes lossless across the host boundary.
    Bytes(Arc<[u8]>),
    Object(HostObjectRef),
    // Owned internal data snapshot; materialized in the current realm,
    // without persistent host identity or proxy/getter registration.
    Record(Vec<(String, HostValue)>),
    /// Web IDL sequence materialized with the realm's native Array creation.
    Array(Vec<HostValue>),
    /// Materialize the value while retaining its existing native lifetime
    /// owner. Used to transfer MutationRecord node roots into JS atomically.
    Retained(Rc<dyn Any>, Box<HostValue>),
    Method(HostMethodRef),
    JavaScriptValue(JavaScriptValue),
    JavaScriptFunction(JavaScriptFunction),
}

impl Default for HostValue {
    fn default() -> Self {
        Self::Undefined(JavaScriptUndefined)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostOperation {
    #[default]
    kGet,
    kSet,
    kCall,
    kConstruct,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostSymbol {
    #[default]
    kNone,
    kIterator,
}

pub struct HostCall<'a> {
    pub receiver: HostObjectId,
    pub operation: HostOperation,
    pub member: &'a str,
    pub symbol: HostSymbol,
    pub arguments: &'a [HostValue],
    /// The generated binding member a member function call names (its
    /// `member` is empty and its first argument is the receiver), `None`
    /// for any other host call.
    pub binding: Option<HostBindingMember>,
}

/// What a generated binding member function does: the kind of Blink's
/// generated V8 callback it stands for (bindings/scripts/bind_gen/
/// interface.py: AttributeSetCallback, OperationCallback,
/// ConstructorCallback, the stringifier's toString, the iterable's
/// IterationSource step and the EventHandler attribute accessors).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostBindingKind {
    /// A regular attribute's setter.
    Setter,
    /// A regular operation.
    Operation,
    /// A static operation or static attribute getter (or a namespace's
    /// operation).
    Static,
    /// The interface's constructor.
    Constructor,
    /// The interface's [LegacyFactoryFunction] (`Image`).
    LegacyFactoryFunction,
    /// The stringifier's toString.
    Stringifier,
    /// One step of the interface's iterable declaration.
    Iterate,
    /// An EventHandler attribute's getter.
    EventHandlerGetter,
    /// An EventHandler attribute's setter.
    EventHandlerSetter,
}

impl HostBindingKind {
    /// The kind a generated bootstrap names by number (`__idlMember`'s
    /// third argument, idl_runtime.js `IDL_*`).
    pub fn FromIndex(index: u32) -> Option<Self> {
        Some(match index {
            0 => Self::Setter,
            1 => Self::Operation,
            2 => Self::Static,
            3 => Self::Constructor,
            4 => Self::LegacyFactoryFunction,
            5 => Self::Stringifier,
            6 => Self::Iterate,
            7 => Self::EventHandlerGetter,
            8 => Self::EventHandlerSetter,
            _ => return None,
        })
    }
}

/// One generated binding member: the host's registration entry of its
/// interface (as a V8 callback names its WrapperTypeInfo statically), the
/// member's index in that entry and the callback kind. The runtime never
/// interprets `interface`; the host that created the member
/// (`JavaScriptHostBindings::BindingMember`) reads it back.
/// `context` is the member's ExceptionContext: the runtime adds it to the
/// message of an exception the host answers with (`HostResult::exception`).
#[derive(Clone, Copy)]
pub struct HostBindingMember {
    pub interface: &'static dyn Any,
    pub member: u32,
    pub kind: HostBindingKind,
    pub context: Option<HostExceptionContext>,
}

impl std::fmt::Debug for HostBindingMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostBindingMember")
            .field("member", &self.member)
            .field("kind", &self.kind)
            .field("context", &self.context)
            .finish()
    }
}

/// ExceptionContext::Context (platform/bindings/exception_context.h at
/// 6c1d401f): the kind of binding access an exception is thrown from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostExceptionContextType {
    kConstructorOperationInvoke,
    kOperationInvoke,
    kAttributeGet,
    kAttributeSet,
}

/// Blink's ExceptionContext of a generated member (exception_context.h):
/// the access kind, the class name and the property name the binding
/// passes to its ExceptionState, from which AddExceptionContext builds the
/// "Failed to execute 'op' on 'Interface': " message prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostExceptionContext {
    pub kind: HostExceptionContextType,
    pub class_name: &'static str,
    pub property_name: &'static str,
}

impl HostExceptionContext {
    /// ExceptionState's AddExceptionContext (exception_state.cc) with
    /// ExceptionMessages::FailedToConstruct / FailedToExecute / FailedToGet
    /// / FailedToSet (exception_messages.cc). An empty message stays empty,
    /// as Blink's does. A message that already carries a context (a
    /// bindings conversion TypeError: [`HasExceptionContext`]) and V8's own
    /// receiver / constructor checks ("Illegal invocation", "Illegal
    /// constructor", thrown without an ExceptionState) stay unchanged. A
    /// host message that merely begins "Failed to" ("Failed to parse URL
    /// from ...") is not a context and gets one.
    pub fn AddExceptionContext(&self, message: &str) -> String {
        if message.is_empty()
            || HasExceptionContext(message)
            || message == "Illegal invocation"
            || message == "Illegal constructor"
        {
            return message.to_owned();
        }
        let (class_name, property_name) = (self.class_name, self.property_name);
        match self.kind {
            HostExceptionContextType::kConstructorOperationInvoke => {
                format!("Failed to construct '{class_name}': {message}")
            }
            HostExceptionContextType::kOperationInvoke => {
                format!("Failed to execute '{property_name}' on '{class_name}': {message}")
            }
            HostExceptionContextType::kAttributeGet => {
                format!("Failed to read the '{property_name}' property from '{class_name}': {message}")
            }
            HostExceptionContextType::kAttributeSet => {
                format!("Failed to set the '{property_name}' property on '{class_name}': {message}")
            }
        }
    }
}

/// Whether `message` already begins with an ExceptionContext prefix
/// ExceptionMessages builds (exception_messages.cc: FailedToConstruct,
/// FailedToExecute, FailedToGet / FailedToSet / FailedToDelete, the named
/// and indexed property forms and FailedToEnumerate), as the generated
/// conversions put on their TypeErrors. Any other message, one that
/// happens to start "Failed to" included, has no context yet.
pub fn HasExceptionContext(message: &str) -> bool {
    const FORMS: [&str; 13] = [
        "construct '",
        "execute '",
        "read the '",
        "set the '",
        "get the '",
        "delete the '",
        "read a named property",
        "set a named property",
        "delete a named property",
        "read an indexed property",
        "set an indexed property",
        "delete an indexed property",
        "enumerate the properties of '",
    ];
    message
        .strip_prefix("Failed to ")
        .is_some_and(|rest| FORMS.iter().any(|form| rest.starts_with(form)))
}

// cpp: javascript/javascript_runtime.h:117-197
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JavaScriptExceptionKind {
    kSyntaxError,
    kTypeError,
    kRangeError,
    #[default]
    kRuntimeError,
}

#[derive(Clone, Debug, Default)]
pub struct JavaScriptException {
    pub kind: JavaScriptExceptionKind,
    pub message: String,
    pub source_name: String,
    pub line: usize,
    pub column: usize,
    pub source_line: String,
    pub stack: String,
}

pub struct HostResult {
    pub value: HostValue,
    /// Transient original author exception. The current invocation consumes this
    /// rooted engine value; it is never serialized or installed as a realm root.
    pub thrown: Option<HostValue>,
    pub exception: Option<JavaScriptException>,
    pub handled: bool,
}

impl Default for HostResult {
    fn default() -> Self {
        Self {
            value: HostValue::default(),
            thrown: None,
            exception: None,
            handled: true,
        }
    }
}

impl HostResult {
    pub fn Succeeded(&self) -> bool {
        self.exception.is_none()
    }

    pub fn Failure(kind: JavaScriptExceptionKind, message: impl Into<String>) -> Self {
        Self {
            exception: Some(JavaScriptException {
                kind,
                message: message.into(),
                ..Default::default()
            }),
            handled: true,
            ..Default::default()
        }
    }
}

pub type HostContinuation = Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime) -> HostResult>;

/// VM operations attached to a namespace. WebAPI can retain or transfer a
/// wrapper without knowing which runtime created the Document's bindings.
pub trait HostNamespace: Any {
    fn NativeDocumentOwner(&self) -> Option<Rc<dyn Any>>;
    fn MoveWrapper(
        self: Rc<Self>,
        id: HostObjectId,
        destination: &JavaScriptHostObjectNamespace,
        new_id: HostObjectId,
    ) -> bool;
    fn IsEntered(&self) -> bool;
}

/// One native host-object namespace within an existing Context. Native ids
/// are local to their owning bindings; wrapper identity never uses an id from
/// another Document's host. This is an engine handle, not serialized state.
#[derive(Clone)]
pub struct JavaScriptHostObjectNamespace {
    storage: Rc<dyn HostNamespace>,
}
#[derive(Clone, Default)]
pub struct WeakJavaScriptHostObjectNamespace {
    storage: Option<std::rc::Weak<dyn HostNamespace>>,
}
/// A native wrapper crossing a host-object namespace boundary. The transfer
/// carries the original binding cell and native owner; receivers never look up
/// an equal numeric id in their own document or reconstitute native state.
pub struct JavaScriptNativeObjectReference {
    namespace: WeakJavaScriptHostObjectNamespace,
    native: Rc<dyn Any>,
    binding: JavaScriptValue,
}
impl JavaScriptNativeObjectReference {
    pub fn new(
        namespace: WeakJavaScriptHostObjectNamespace,
        native: Rc<dyn Any>,
        binding: JavaScriptValue,
    ) -> Self {
        Self {
            namespace,
            native,
            binding,
        }
    }
    pub fn Namespace(&self) -> &WeakJavaScriptHostObjectNamespace {
        &self.namespace
    }
    pub fn NativeOwner<T: Any>(&self) -> Option<Rc<T>> {
        self.native.clone().downcast().ok()
    }
    pub fn BindingCell(&self) -> &JavaScriptValue {
        &self.binding
    }
}
impl JavaScriptHostObjectNamespace {
    pub fn new<T: HostNamespace>(storage: Rc<T>) -> Self {
        Self { storage }
    }
    pub fn ImplementationOwner<T: Any>(&self) -> Option<Rc<T>> {
        let owner: Rc<dyn Any> = self.storage.clone();
        owner.downcast().ok()
    }
    pub fn Downgrade(&self) -> WeakJavaScriptHostObjectNamespace {
        WeakJavaScriptHostObjectNamespace {
            storage: Some(Rc::downgrade(&self.storage)),
        }
    }
    pub fn Wrap(&self, value: HostValue) -> HostValue {
        HostValue::Retained(Rc::new(self.Downgrade()), Box::new(value))
    }
    /// The native Document owner of the bindings that own this namespace's
    /// object ids (`JavaScriptHostBindings::NativeDocumentOwner`): what a
    /// wrapper of this namespace names a node of (V8 wrapper ->
    /// ScriptWrappable -> Node::GetDocument). `None` when the bindings have
    /// no Document or are borrowed by a host call in progress.
    pub fn NativeDocumentOwner(&self) -> Option<Rc<dyn Any>> {
        self.storage.NativeDocumentOwner()
    }
    /// Rebinds this namespace's wrapper of host object `id` to host object
    /// `new_id` of `destination`: a Node adopted into another Document's
    /// arena keeps its one wrapper object (Blink: the ScriptWrappable is the
    /// same Node, its wrapper stays in its creation context with its
    /// prototype and expandos), now naming the node's new id in the
    /// destination Document's bindings. False when no live wrapper exists
    /// (nothing script-visible to keep) or a namespace is gone or busy.
    pub fn MoveWrapper(
        &self,
        id: HostObjectId,
        destination: &JavaScriptHostObjectNamespace,
        new_id: HostObjectId,
    ) -> bool {
        self.storage.clone().MoveWrapper(id, destination, new_id)
    }
}
impl WeakJavaScriptHostObjectNamespace {
    /// Whether both handles name the same host-object namespace.
    pub fn Is(&self, other: &WeakJavaScriptHostObjectNamespace) -> bool {
        match (&self.storage, &other.storage) {
            (Some(a), Some(b)) => std::rc::Weak::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn Upgrade(&self) -> Option<JavaScriptHostObjectNamespace> {
        Some(JavaScriptHostObjectNamespace {
            storage: self.storage.as_ref()?.upgrade()?,
        })
    }
    /// Whether this is the namespace of the innermost host call in progress
    /// on this thread: the namespace its arguments were localized to. A
    /// wrapper argument still tagged with another namespace belongs to
    /// another Document's bindings.
    pub fn IsEntered(&self) -> bool {
        self.Upgrade().is_some_and(|namespace| namespace.storage.IsEntered())
    }
}
/// Canonical native owner identity carried by a retained cross-document
/// reference. This is not a document token or a VM/object-local numeric id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostObjectOwnerIdentity(pub u128);
pub trait JavaScriptHostObjectNamespaceScope {}

/// Immutable host ownership facts consumed on the realm's owner thread.
/// Slots name host fields, not JS properties; roots name actual host activity.
/// The host publishes changes before reentering JS. GC never calls the source.
#[derive(Clone, Debug)]
pub enum HostObjectTraceChange {
    Object {
        id: HostObjectId,
    },
    /// Replace an owner's host reference vector (for example a static list).
    ReferenceList {
        owner: HostObjectId,
        targets: std::rc::Rc<[HostObjectId]>,
    },
    Reference {
        owner: HostObjectId,
        slot: u64,
        target: Option<HostObjectId>,
    },
    /// Clear a generated native-field group without walking the source owner
    /// again. Other native fields and the backend wrapper edge are retained.
    ClearReferenceRange {
        owner: HostObjectId,
        first_slot: u64,
        end_slot: u64,
    },
    /// Transfer a callback edge to an existing host owner. This temporary
    /// strong handle is released after the engine commits the traced edge.
    FunctionReference {
        owner: HostObjectId,
        slot: u64,
        function: Option<JavaScriptFunction>,
    },
    /// Arbitrary script value held in a native MemberScriptValue field. The
    /// engine installs a real GC edge, then releases this temporary handle.
    ValueReference {
        owner: HostObjectId,
        slot: u64,
        value: Option<JavaScriptValue>,
    },
    /// Conditional native ownership: retaining owner does not retain key.
    /// Target is retained only while key is live, matching WeakMember-key
    /// HeapHashMap/ephemeron semantics (not a weak-key Rust refcount probe).
    Ephemeron {
        owner: HostObjectId,
        slot: u64,
        entry: Option<(HostObjectId, HostObjectId)>,
    },
    Root {
        id: HostObjectId,
        reason: u64,
        rooted: bool,
    },
    /// Host storage was retired after Released. IDs must not be reused;
    /// owners remove incoming host references before publishing this fact.
    Retire {
        id: HostObjectId,
    },
}
pub trait HostObjectTraceSource {
    fn TakeChanges(&self) -> Vec<HostObjectTraceChange>;
    /// Conservative dirty bit: false only when TakeChanges would return no
    /// change. The backend probes it at every synchronization (after each
    /// host call, before each host-supplied callback or job) and skips the
    /// drain, its span and its allocations when every source and released
    /// queue is clean, so it must be cheap and allocation-free; Blink's
    /// wrapper tracing has no per-binding-call synchronization step at all.
    fn HasChanges(&self) -> bool {
        true
    }
    /// Owner-thread notification, never a GC callback. Owners may retire
    /// ephemeral host records; host DOM storage remains with its own owner.
    fn Released(&self, _ids: &[HostObjectId]) {}
}

/// Immutable ABI metadata. IDL `any` retains the original JS object, including
/// ArrayBuffer; byte-consuming interfaces keep the existing Bytes projection.
#[derive(Clone, Copy, Debug, Default)]
pub enum HostArgumentPolicy {
    #[default]
    Values,
    Identity,
    /// Preserve the original VM value except that native wrapper arguments
    /// additionally lend their original typed owner for Web IDL conversion.
    NativeIdentity,
    /// As `Values`, except that an ArrayBuffer keeps its identity instead of
    /// crossing as a Bytes copy: a postMessage transfer list names the
    /// DOMArrayBuffer itself, which serialization detaches
    /// (SerializedScriptValue::ExtractTransferables).
    ValuesKeepingBuffers,
}
/// Dispatch an uncaught exception after releasing the binding borrow. True
/// means the host handled it and the default diagnostic should be suppressed.
pub type HostExceptionHandler = Box<
    dyn FnOnce(&mut dyn JavaScriptHostRuntime, &HostValue, Option<&JavaScriptException>) -> bool,
>;

pub trait JavaScriptHostBindings {
    fn ExceptionHandler(&self) -> Option<HostExceptionHandler> {
        None
    }
    /// Generated wrapper conversion lends the exact native owner as opaque
    /// identity. The JavaScript engine neither interprets nor mutates it.
    fn NativeObject(&self, _id: HostObjectId) -> Option<Rc<dyn Any>> {
        None
    }
    fn NativeObjectOwnerIdentity(&self) -> Option<HostObjectOwnerIdentity> {
        None
    }
    /// The WriteDOMObject / ReadDOMObject delegate of this namespace's
    /// wrappers (Blink's V8ScriptValueSerializer over the ScriptWrappable).
    /// Asked once when the namespace's host is bound; serialization never
    /// borrows the bindings themselves.
    fn ScriptValueSerializerDelegate(
        &self,
    ) -> Option<Rc<dyn crate::serialized_script_value::script_value_serializer::ScriptValueSerializerDelegate>>
    {
        None
    }
    /// The native Document owner whose node ids these bindings' object ids
    /// name, as opaque identity (the engine never interprets it). A host
    /// receiving another namespace's wrapper reads it to reach that node in
    /// its own Document (Blink: one heap; a Node of any Document is a valid
    /// Node argument).
    fn NativeDocumentOwner(&self) -> Option<Rc<dyn Any>> {
        None
    }
    fn DocumentHostObjectId(&self) -> Option<HostObjectId> {
        None
    }
    /// Subscribe a Document wrapper to native data property additions and
    /// removals. Return the host getter called with the registered name.
    /// Hosts retain only a weak observer and never enter script from it.
    fn ObserveDocumentProperties(
        &self,
        _id: HostObjectId,
        _observer: &Rc<dyn Fn(&str, bool)>,
    ) -> Option<&'static str> {
        None
    }
    fn IsWindowHost(&self) -> bool {
        false
    }
    /// The Window owns global dispatch while a selected native member may
    /// belong to its current Document's host namespace.
    fn ArgumentNamespace(&self, _call: &HostCall<'_>) -> Option<JavaScriptHostObjectNamespace> {
        None
    }
    fn BindTaskAttributionTracker(
        &mut self,
        _tracker: Rc<dom_values::task_attribution::TaskAttributionTracker>,
    ) {
    }
    /// Window-owned objects (Location, Performance, etc.) stay in the global
    /// namespace when the same Window acquires a new Document host.
    fn OwnsGlobalHostObject(&self, _id: HostObjectId) -> bool {
        false
    }
    fn ArgumentPolicy(&self, _receiver: HostObjectId, _member: &str) -> HostArgumentPolicy {
        HostArgumentPolicy::Values
    }
    /// The argument policy of generated binding member `member` called on
    /// `receiver` (for the arguments after the receiver).
    fn BindingArgumentPolicy(
        &self,
        _receiver: HostObjectId,
        _member: HostBindingMember,
    ) -> HostArgumentPolicy {
        HostArgumentPolicy::Values
    }
    /// The generated bootstrap's member function for member `member` (its
    /// index in interface `interface`'s registration) of kind `kind`:
    /// Blink's generated per-member V8 callbacks, each installed by
    /// IDLMemberInstaller with its own function template
    /// (third_party/blink/renderer/platform/bindings/
    /// idl_member_installer.cc:120-205 at 6c1d401f). The runtime's realm
    /// function `__idlMember(interface, member, kind)` asks the realm's
    /// global host once, at installation, and creates a native function
    /// whose every call is one host call carrying this member
    /// (`HostCall::binding`) with the receiver as its first argument: no
    /// member name crosses per call. `None` rejects the installation.
    fn BindingMember(
        &self,
        _interface: &str,
        _member: u32,
        _kind: HostBindingKind,
    ) -> Option<HostBindingMember> {
        None
    }
    /// None preserves ownership for hosts which have not supplied ownership
    /// lifetime facts. The JavaScript backend never invents a DOM graph.
    fn ObjectTraceSource(&self) -> Option<std::rc::Rc<dyn HostObjectTraceSource>> {
        None
    }

    // Prototype: prepare under a short host borrow; execute after releasing it.
    fn PrepareInvocation(&mut self, _call: &HostCall<'_>) -> Option<HostContinuation> {
        None
    }

    fn GlobalNames(&self) -> Vec<String>;
    /// A regular operation of the [Global] interface whose function never
    /// changes for this realm. WebIDL places such operations on the global
    /// object itself as writable data properties (V8 installs Window's
    /// operations on its instance template), so reading one is an ordinary
    /// property load, not a host call.
    fn IsGlobalOperation(&self, _name: &str) -> bool {
        false
    }
    /// A readonly attribute of the [Global] interface whose getter returns
    /// the one platform object this realm's global owns for its lifetime
    /// (for example window.idl `performance`, `navigator`, `screen`). V8 runs
    /// the native getter, which reads that LocalDOMWindow member and returns
    /// its one wrapper from the DOMDataStore; a backend may keep that
    /// converted wrapper instead of re-entering the host for each read.
    fn IsGlobalSameObjectAttribute(&self, _name: &str) -> bool {
        false
    }
    /// A [Global] member that is a native operation reading only native
    /// state and returning a number, with no arguments, receiver, wrapper or
    /// script-visible side effect (window_performance.idl
    /// `DOMHighResTimeStamp now()`). The generated V8 operation callback calls
    /// its C++ implementation directly (V8Performance::NowOperationCallback ->
    /// Performance::now, third_party/blink/renderer/core/timing/
    /// performance.cc at 6c1d401f), so the backend installs the returned
    /// function (named by the returned IDL operation name, as the function
    /// object of `now` is) as a plain native function: no host dispatch, namespace
    /// entry, argument conversion or host-graph synchronization. The closure
    /// must not reenter script or the host bindings.
    fn GlobalNativeNumberOperation(
        &self,
        _name: &str,
    ) -> Option<(&'static str, Rc<dyn Fn() -> f64>)> {
        None
    }
    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult;
    // Rust reborrow adapter for a host calling its bound engine while that
    // engine is already executing a host call. Avoids aliasing a runtime or
    // reborrowing the realm's RefCell. The services operate in the current realm.
    fn InvokeWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        _runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        self.Invoke(call)
    }
    /// The legacy callable collection with ECMAScript [[IsHTMLDDA]] semantics.
    fn IsHTMLDDA(&self, _id: HostObjectId) -> bool {
        false
    }
    /// True when installed JavaScript descriptors implement all property
    /// semantics. Such host wrappers are ordinary objects; indexed/named or
    /// otherwise intercepted objects keep the engine's host traps.
    fn UsesOrdinaryProperties(&self, _id: HostObjectId) -> bool {
        false
    }
    /// Install the handlers together with the first wrapper, before the
    /// object is published. It keeps the same identity and traced cell.
    fn IndexedAndNamedProperties(&self, _id: HostObjectId) -> Option<HostIndexedAndNamedProperties> {
        None
    }
    fn PrototypeFor(&mut self, _id: HostObjectId) -> HostResult {
        HostResult {
            handled: false,
            ..Default::default()
        }
    }
    /// The generated bootstrap's interface installation: `name`'s
    /// per-context interface prototype object, which `PrototypeFor` answers
    /// for that interface's wrappers (Blink V8PerContextData::
    /// ConstructorForType / PrototypeForType keep the same per-context
    /// object, third_party/blink/renderer/platform/bindings/
    /// v8_per_context_data.cc:96-140 at 6c1d401f). The runtime's realm
    /// function `__idlInstall(name, prototype)` calls it on the realm's
    /// global host, natively (no host call or argument policy).
    fn InstallInterfacePrototype(&mut self, _name: &str, _prototype: JavaScriptValue) {}
    /// A realm-original function the generated bootstrap hands its host
    /// (the captured EventTarget operations, intrinsic JSON, the event
    /// handler invoker), which the host calls where Blink calls the same
    /// C++ methods directly. The runtime's realm function
    /// `__idlRegister(name, function)` calls it on the realm's global host.
    fn RegisterBindingFunction(&mut self, _name: &str, _function: JavaScriptFunction) {}
}

/// A location captured from the active VM stack. Lines are one-based and
/// columns are zero-based UTF-16, matching the existing exception boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaScriptSourceLocation {
    pub source_name: String,
    pub line: usize,
    pub column: usize,
}
/// Native Promise handles in this exact realm/Agent. These handles carry VM
/// identity; no Rust resolver or second job queue substitutes for the engine.
#[derive(Clone)]
pub struct JavaScriptPromiseCapability {
    pub promise: HostValue,
    pub resolve: JavaScriptFunction,
    pub reject: JavaScriptFunction,
}
/// VM-owned native callback. It is invoked with the current Context on the
/// existing stack and cannot reacquire or store a realm runtime.
pub trait JavaScriptNativeFunction {
    /// Captures become private VM-traced function data, not permanent Rust
    /// roots. Native callbacks may publish mutable native-cell edges separately.
    fn CapturedValues(&self) -> Vec<HostValue> {
        Vec::new()
    }
    fn Call(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult;
}
/// A scope changes only the Agent's checkpoint policy. It retains no Context
/// or runtime pointer, so native source may release the runtime borrow before
/// executing callbacks and reacquire it after this guard is dropped.
pub trait JavaScriptMicrotaskCheckpointScope {
    fn IsOutermost(&self) -> bool;
}
/// Stack task attribution carries no runtime or realm pointer.
pub trait JavaScriptScriptToolInvocationScope {}
/// ScriptState lifetime and execution policy of the callback's original realm.
/// This read-only handle contains no VM/runtime pointer and cannot enter script.
#[derive(Clone)]
pub struct JavaScriptCallbackContext(Rc<JavaScriptCallbackContextState>);
struct JavaScriptCallbackContextState {
    identity: u64,
    world_id: i32,
    valid: std::cell::Cell<bool>,
    paused: std::cell::Cell<bool>,
    terminating: std::cell::Cell<bool>,
}
impl JavaScriptCallbackContext {
    pub fn new(identity: u64, world_id: i32) -> Self {
        Self(Rc::new(JavaScriptCallbackContextState {
            identity,
            world_id,
            valid: true.into(),
            paused: false.into(),
            terminating: false.into(),
        }))
    }
    pub fn Identity(&self) -> u64 {
        self.0.identity
    }
    pub fn WorldId(&self) -> i32 {
        self.0.world_id
    }
    pub fn ContextIsValid(&self) -> bool {
        self.0.valid.get()
    }
    pub fn IsPaused(&self) -> bool {
        self.0.paused.get()
    }
    pub fn IsExecutionTerminating(&self) -> bool {
        self.0.terminating.get()
    }
    pub fn Invalidate(&self) {
        self.0.valid.set(false);
    }
    pub fn SetPaused(&self, value: bool) {
        self.0.paused.set(value);
    }
    pub(crate) fn SetTerminating(&self) {
        self.0.terminating.set(true);
    }
}
#[derive(Clone, Debug)]
pub struct JavaScriptExceptionMessage {
    pub message: Vec<u16>,
    pub location: Option<JavaScriptSourceLocation>,
}
#[cfg(feature="inspector")]
pub struct InspectorProperty {
    pub name:String, pub value:Option<JavaScriptValue>,
    pub writable:bool, pub configurable:bool,
}
#[cfg(feature = "inspector")]
pub struct InspectorProperties<T = InspectorProperty> {
    pub array_length: Option<u32>,
    pub entries: Vec<T>,
}

pub trait JavaScriptHostRuntime {
    #[cfg(feature="inspector")]
    fn InspectorPromise(&mut self, _value: &JavaScriptValue) -> InspectorPromise { InspectorPromise::Other }
    #[cfg(feature = "inspector")]
    fn InspectorJSON(&mut self, _value: &JavaScriptValue) -> Option<String> { None }
    #[cfg(feature = "inspector")]
    fn InspectorOwnProperties(&mut self,_value:&JavaScriptValue,_limit:usize)->Option<InspectorProperties> {None}

    /// A local child shares this Agent's VM and job queue, with a fresh global
    /// and ScriptState. These primitives can be used inside a host callback;
    /// they never reacquire the executing realm's RefCell.
    fn CreateChildRealm(
        &mut self,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    ) -> Result<JavaScriptRealm, JavaScriptException>;
    fn WithRealm(
        &mut self,
        realm: &JavaScriptRealm,
        run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> Result<(), JavaScriptException>;
    fn GlobalObject(&mut self) -> HostValue;
    /// The realm global's actual prototype, without consulting a
    /// script-replaceable constructor or reading any named properties.
    fn GlobalPrototype(&mut self) -> HostValue;
    /// Native wrapper identity check. This never invokes Proxy traps or author
    /// conversion hooks, including when the operands belong to sibling realms.
    fn IsSameObject(&mut self, left: &HostValue, right: &HostValue) -> bool;
    fn CreateHostObjectNamespace(
        &mut self,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
        initial: bool,
    ) -> Result<JavaScriptHostObjectNamespace, JavaScriptException>;
    fn SelectDocumentHostObjectNamespace(&mut self, namespace: &JavaScriptHostObjectNamespace);
    fn CallbackContext(&self) -> JavaScriptCallbackContext;
    fn IsExecutionTerminating(&self) -> bool;
    fn ExceptionMessage(&mut self, value: &HostValue) -> JavaScriptExceptionMessage;
    fn TaskAttributionTracker(&self) -> Rc<dom_values::task_attribution::TaskAttributionTracker>;
    fn IsInContext(&self) -> bool;
    fn EnterHostObjectNamespace(
        &mut self,
        namespace: &JavaScriptHostObjectNamespace,
    ) -> Box<dyn JavaScriptHostObjectNamespaceScope>;
    fn NewError(&mut self, kind: JavaScriptExceptionKind, message: &str) -> HostValue;
    fn DeferMicrotaskCheckpoint(&mut self) -> Box<dyn JavaScriptMicrotaskCheckpointScope>;
    fn RealmIdentity(&self) -> u64;
    /// The `RealmIdentity` of the incumbent realm of the host call in
    /// progress (Blink IncumbentDOMWindow, V8 GetIncumbentContext): the
    /// realm of the script that called the binding function. A runtime
    /// that cannot see its callers answers the current realm.
    fn IncumbentRealmIdentity(&self) -> u64 {
        self.RealmIdentity()
    }
    fn IsUndefined(&mut self, value: &HostValue) -> bool;
    fn IsNull(&mut self, value: &HostValue) -> bool;
    fn IsCallable(&mut self, value: &HostValue) -> bool;
    /// The callable object `value` as a function handle (a callback value
    /// a host keeps, as Blink keeps a v8::Function); `None` when it is not
    /// callable. `CallValue` returns script values as `JavaScriptValue`.
    fn CallableFunction(&mut self, value: &HostValue) -> Option<JavaScriptFunction>;
    fn IsObject(&mut self, value: &HostValue) -> bool;
    fn GetProperty(&mut self, value: &HostValue, property: &str) -> HostResult;
    fn SetProperty(
        &mut self,
        value: &HostValue,
        property: &str,
        assigned: &HostValue,
    ) -> HostResult;
    fn NewTypeError(&mut self, message: &[u16]) -> HostResult;
    fn EvaluateClassicScript(&mut self, source: &[u16], base_url: &str) -> HostResult;
    fn PrimitiveString(&mut self, value: &HostValue) -> Option<Rc<[u16]>>;
    fn CreateNativeFunction(&mut self, callback: Rc<dyn JavaScriptNativeFunction>) -> HostResult;
    /// `value` as a host call's argument crosses: a native wrapper becomes
    /// its host object (retained with its native owner across namespaces),
    /// any other value keeps its identity. A native function's arguments
    /// arrive as opaque script values; an interface-typed one is converted
    /// with this (Blink's V8<Interface>::ToWrappable on a callback argument).
    fn HostArgument(&mut self, value: &HostValue) -> HostValue {
        value.clone()
    }
    /// Capture the current VM stack onto an existing native exception wrapper.
    /// The WebAPI owner supplies its immutable name/message and class identity.
    fn CaptureExceptionStack(
        &mut self,
        value: &HostValue,
        name: &HostValue,
        message: &HostValue,
    ) -> HostResult;
    /// Preserves the original thrown value, including objects and binary data.
    fn CallValue(
        &mut self,
        function: &HostValue,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult;
    /// A void callback whose exceptions will be reported to the global.
    /// Capture the throw site before a microtask can replace the VM diagnostic.
    fn InvokeCallback(
        &mut self,
        function: &HostValue,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> Result<(), (HostValue, JavaScriptException)>;
    fn NewPromiseCapability(&mut self) -> Result<JavaScriptPromiseCapability, JavaScriptException>;
    /// ScriptPromise::FromV8Value: retain native Promise identity; otherwise
    /// adopt with a new native resolver, without a constructor-property read.
    fn PromiseResolve(&mut self, value: &HostValue) -> HostResult;
    fn PerformPromiseThen(
        &mut self,
        promise: &HostValue,
        fulfilled: &JavaScriptFunction,
        rejected: &JavaScriptFunction,
    ) -> HostResult;
    fn MarkPromiseHandled(&mut self, promise: &HostValue) -> HostResult;
    fn CaptureSourceLocation(&self, skip_script_frames: usize) -> Option<JavaScriptSourceLocation>;
    /// Current scheduler ScriptToolContext, if installed on this Agent task.
    fn ScriptToolInvocationId(&self) -> Option<[u64; 2]>;
    fn EnterScriptToolInvocation(
        &mut self,
        id: [u64; 2],
    ) -> Box<dyn JavaScriptScriptToolInvocationScope>;
    fn CreateHostFunction(&mut self, binding: &HostFunctionBinding) -> HostResult;
    /// Create one platform object whose named properties are intercepted by
    /// host callbacks (see HostNamedPropertiesBinding). The result is the new
    /// object; its identity is owned by the caller's wrapper cache.
    fn CreateNamedPropertiesObject(&mut self, binding: &HostNamedPropertiesBinding) -> HostResult;
    fn DispatchException(&mut self, _value: &HostValue, _diagnostic: Option<&JavaScriptException>) -> bool {
        false
    }
    /// Report an author exception through the realm's existing error channel,
    /// without throwing it from a host algorithm that invokes callbacks.
    fn ReportException(&mut self, value: &HostValue) -> HostResult {
        self.ReportExceptionAt(value, None)
    }
    fn ReportExceptionAt(
        &mut self,
        value: &HostValue,
        diagnostic: Option<&JavaScriptException>,
    ) -> HostResult;
    /// Host object classification used by Web IDL sequence conversion.
    fn IsProxy(&mut self, value: &HostValue) -> bool;
    /// ECMAScript IsConstructor(`value`) (v8::Object::IsConstructor); no
    /// author code runs.
    fn IsConstructor(&mut self, value: &HostValue) -> bool;
    /// ECMAScript ToBoolean (Web IDL boolean conversion); no author code
    /// runs.
    fn ToBoolean(&mut self, value: &HostValue) -> bool;
    /// ECMAScript Construct(`constructor`, `arguments`, `new_target`)
    /// (V8ScriptRunner::CallAsConstructor): the new object, or the thrown
    /// author exception.
    fn Construct(
        &mut self,
        constructor: &HostValue,
        arguments: &[HostValue],
        new_target: &HostValue,
    ) -> HostResult;
    /// Get(`value`, `key`) with a string or symbol key (a symbol crosses as
    /// a `JavaScriptValue`, for example from `WellKnownSymbol`), running
    /// author getters.
    fn GetPropertyWithKey(&mut self, value: &HostValue, key: &HostValue) -> HostResult;
    /// The realm's well-known symbol (`HostSymbol::kIterator`:
    /// %Symbol.iterator%) as a `GetPropertyWithKey` key.
    fn WellKnownSymbol(&mut self, symbol: HostSymbol) -> HostValue;
    /// Web IDL "create a sequence from an iterable" (3.2.27) over iterator
    /// method `method` of `value`, as Blink's ScriptIterator runs it (`next`
    /// read once, each result's `value` read before `done`): an `Array` of
    /// the iterated values as `JavaScriptValue`s, or the thrown exception.
    fn IterateSequence(&mut self, value: &HostValue, method: &HostValue) -> HostResult;
    /// Blink's GetOwnPropertyNames (bindings/core/v8/v8_binding_for_core.cc:
    /// v8::Object::GetOwnPropertyNames with ONLY_ENUMERABLE | SKIP_SYMBOLS),
    /// as EffectInput reads a keyframe object: the own enumerable
    /// string-keyed property names of object `value` as an `Array` of
    /// strings, or the thrown exception (a Proxy's ownKeys trap).
    fn OwnEnumerablePropertyNames(&mut self, value: &HostValue) -> HostResult;
    /// OrdinarySetPrototypeOf(`value`, `prototype`) of an object or host
    /// wrapper; `prototype` is an object or null.
    fn SetPrototype(&mut self, value: &HostValue, prototype: &HostValue) -> HostResult;
    /// Web IDL "create a frozen array" (3.2.36): a new Array of `values`,
    /// frozen with SetIntegrityLevel(frozen).
    fn CreateFrozenArray(&mut self, values: &[HostValue]) -> HostResult;
    /// A new TypedArray of element type `kind` ("Int32Array",
    /// "Float32Array", "Uint8Array", ... as `TypedArrayInfo` names them)
    /// over a new ArrayBuffer holding a copy of `bytes` (native-endian
    /// elements): Blink's DOMTypedArray<T>::Create + ToV8 for an `any`
    /// result that is a typed array (WebGLRenderingContextBase::
    /// getParameter). The thrown TypeError for an unknown kind or a byte
    /// length that is no multiple of the element size.
    fn CreateTypedArray(&mut self, kind: &str, bytes: &[u8]) -> HostResult;
    // The current context is already executing a host continuation. Source
    // Page::Checkpoint must drain/report without borrowing its realm again.
    fn PerformMicrotaskCheckpoint(&mut self) -> Vec<JavaScriptException>;
    /// The exit of the V8RunMicrotasksScope V8ScriptRunner::CallFunction
    /// opens around a callback (bindings/core/v8/v8_script_runner.cc:811-850,
    /// v8::MicrotasksScope::kRunMicrotasks): when the callback that just
    /// returned was entered with no script on the stack (no host call in
    /// progress, no checkpoint running), the Agent performs its microtask
    /// checkpoint now; the jobs' exceptions stay queued for the realm's
    /// reporter.
    fn RunMicrotasksAfterOutermostCallback(&mut self);
    fn Call(
        &mut self,
        function: &JavaScriptFunction,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> JavaScriptResult;
    /// Web IDL string conversion; called after the host borrow is released.
    fn ToString(&mut self, value: &HostValue) -> HostResult;
    /// Web IDL long conversion, preserving VM conversion exceptions.
    fn ToInt32(&mut self, value: &HostValue) -> HostResult;
    /// ECMAScript ToNumber (v8::Value::ToNumber), running author valueOf /
    /// toString: a `Number`, or the thrown exception. Blink's streams read a
    /// queuing strategy's highWaterMark and a size() result through it
    /// (core/streams/miscellaneous_operations.cc:63, 549).
    fn ToNumber(&mut self, value: &HostValue) -> HostResult;
    fn SerializeForStorage(
        &mut self,
        value: &HostValue,
    ) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError>;
    /// SerializedScriptValue::Create with transferables
    /// (serialized_script_value.cc ExtractTransferables, Serialize,
    /// TransferArrayBufferContents): `buffers`, the transfer list's
    /// ArrayBuffers, must be distinct, non-shared and not detached (else a
    /// DataCloneError before anything is serialized); after `value`
    /// serialized, each is detached and its contents travel with the value.
    /// A platform object in `buffers` is a transferable its namespace's
    /// ScriptValueSerializerDelegate extracts (ExtractTransferable: a
    /// MessagePort, an ImageBitmap, an OffscreenCanvas); its index among
    /// them is the index WriteDOMObject writes, and the delegate finalizes
    /// its transfer once the value serialized.
    fn SerializeWithTransfer(
        &mut self,
        value: &HostValue,
        buffers: &[HostValue],
    ) -> Result<crate::SerializedScriptValue, crate::JavaScriptSerializationError> {
        if buffers.is_empty() {
            self.SerializeForStorage(value)
        } else {
            Err(crate::JavaScriptSerializationError::DataCloneError(
                "ArrayBuffer transfer is not supported by this runtime".into(),
            ))
        }
    }
    fn Deserialize(
        &mut self,
        value: &crate::SerializedScriptValue,
    ) -> Result<HostValue, crate::JavaScriptSerializationError>;
    /// SerializedScriptValue::Deserialize with DeserializeOptions::
    /// message_ports (MessageEvent::data, message_event.cc:329-407): a
    /// MessagePort serialized inside the value (kMessagePortTag) is the
    /// entry of `message_ports` at its index.
    fn DeserializeWithMessagePorts(
        &mut self,
        value: &crate::SerializedScriptValue,
        _message_ports: &[HostValue],
    ) -> Result<HostValue, crate::JavaScriptSerializationError> {
        self.Deserialize(value)
    }
    fn Clone(&mut self, value: &HostValue) -> HostResult;
    fn EnqueueMicrotask(&mut self, callback: &JavaScriptFunction) -> HostResult;
    /// The element type name ("Uint8Array", ...) and byte length of a
    /// TypedArray `value` that crossed as itself (a Web IDL buffer view
    /// argument the implementation writes into); `None` for any other
    /// value, a DataView among them, and for an out-of-bounds view.
    fn TypedArrayInfo(&mut self, value: &HostValue) -> Option<(&'static str, usize)>;
    /// Writes `bytes` into TypedArray `value` from its first byte, in place
    /// (Blink's implementations fill a DOMArrayBufferView's BaseAddress).
    /// False when `value` is no typed array or `bytes` does not fit.
    fn WriteTypedArray(&mut self, value: &HostValue, bytes: &[u8]) -> bool;
    /// The bytes of TypedArray `value` (its byte range in its buffer), as
    /// Blink's implementations read a DOMArrayBufferView's BaseAddress
    /// (CanvasRenderingContext2D::putImageData reads ImageData.data in
    /// place). None when `value` is no typed array or is out of bounds.
    fn ReadTypedArray(&mut self, _value: &HostValue) -> Option<Vec<u8>> {
        None
    }
}

#[derive(Default)]
pub struct JavaScriptResult {
    /// The completion value, including the original thrown value for an
    /// abrupt script completion. Engine failures may have no value.
    pub value: JavaScriptValue,
    pub exception: Option<JavaScriptException>,
}

impl JavaScriptResult {
    /// Only the outermost script/callback boundary reports an exception.
    /// Evaluation for an inspector or a caller that can catch it stays silent.
    pub fn UncaughtException(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> Option<&JavaScriptException> {
        let diagnostic = self.exception.as_ref()?;
        let mut canceled = false;
        if self.value.IsValid() {
            let value = HostValue::JavaScriptValue(self.value.clone());
            let _ = runtime.WithHostRuntime(realm, &mut |host| {
                canceled = host.DispatchException(&value, Some(diagnostic));
            });
        }
        (!canceled).then_some(diagnostic)
    }

    pub fn Succeeded(&self) -> bool {
        self.exception.is_none()
    }

    pub fn Failure(
        kind: JavaScriptExceptionKind,
        message: impl Into<String>,
        source_name: impl Into<String>,
        line: usize,
        column: usize,
    ) -> Self {
        Self {
            exception: Some(JavaScriptException {
                kind,
                message: message.into(),
                source_name: source_name.into(),
                line,
                column,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub struct JavaScriptModuleSource {
    pub url: String,
    pub source: String,
    /// A record compiled in this realm. Source-only embedders may leave it None.
    pub module: Option<JavaScriptValue>,
}

pub trait JavaScriptModuleResolver {
    /// Resolve an import against prepared modules. This callback must not fetch
    /// resources or wait for network: graph loading belongs to the embedder.
    fn ResolveModule(
        &self,
        specifier: &str,
        referrer_url: &str,
    ) -> std::io::Result<Option<JavaScriptModuleSource>>;

    /// Start an asynchronously evaluated `import()` request without waiting
    /// for transport. The returned URL is a stable key for polling.
    fn RequestDynamicModule(
        &self,
        _specifier: &str,
        _referrer_url: &str,
    ) -> std::io::Result<Option<String>> {
        Ok(None)
    }

    /// Return `None` while the requested graph is still loading.
    fn PollDynamicModule(&self, _url: &str) -> std::io::Result<Option<JavaScriptModuleSource>> {
        Ok(None)
    }
}

/// Engine-owner-thread job handle. Only owned compiler payload crosses threads.
pub struct JavaScriptModuleCompilationJob {
    storage: Box<dyn Any>,
}
impl JavaScriptModuleCompilationJob {
    pub fn new<T: Any>(storage: T) -> Self {
        Self {
            storage: Box::new(storage),
        }
    }
    pub fn ImplementationMut<T: Any>(&mut self) -> Option<&mut T> {
        self.storage.downcast_mut()
    }
}
pub type JavaScriptModuleCompilationWake = std::sync::Arc<dyn Fn() + Send + Sync>;
/// Blink ScriptSourceLocationType (bindings/core/v8/script_source_location_
/// type.h), reduced to what compilation needs: only a script fetched as a
/// resource (kExternalFile) has a CachedMetadataHandler and takes part in
/// the code cache; inline scripts never do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptSourceLocationType {
    kExternalFile,
    kInline,
}
pub enum JavaScriptModuleCompilationPoll {
    Pending,
    Ready(Result<JavaScriptModuleCompilation, JavaScriptException>),
}

pub struct JavaScriptModuleCompilation {
    pub module: JavaScriptValue,
    pub requests: Vec<String>,
}

// cpp: javascript/javascript_runtime.h:215-267
/// Read-only runtime accounting. Fields overlap; this is not an additive RSS total.
#[derive(Clone, Copy, Debug, Default)]
pub struct JavaScriptMemoryDiagnostics {
    pub malloc_bytes: i64,
    pub used_bytes: i64,
    pub objects: i64,
    pub strings: i64,
    pub string_bytes: i64,
    pub atoms: i64,
    pub properties: i64,
    pub property_bytes: i64,
    pub shapes: i64,
    pub function_bytes: i64,
    pub code_bytes: i64,
    pub array_elements: i64,
    pub binary_bytes: i64,
    pub host_wrappers: usize,
    pub host_identities: usize,
    pub host_fallbacks: usize,
}
/// The host's default time zone as the platform names it. ICU's
/// TimeZone::detectHostTimeZone reads it from the OS for V8's
/// Intl::DefaultTimeZone; here the embedding samples it and the runtime maps
/// it to a CLDR/IANA zone without touching the OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostTimeZone {
    /// An IANA id (TZ, /etc/localtime, CFTimeZone): "America/New_York".
    Iana(String),
    /// A Windows registry zone key (DYNAMIC_TIME_ZONE_INFORMATION::
    /// TimeZoneKeyName) and the user's region, mapped through CLDR's
    /// windowsZones as ICU's uprv_detectWindowsTimeZone does.
    Windows {
        key_name: String,
        region: Option<String>,
    },
}

#[cfg(feature = "inspector")]
pub enum InspectorPromise {
    Other,
    Pending,
    Settled { value: JavaScriptValue, rejected: bool },
}

/// Snapshot primitive console arguments without invoking getters or retaining
/// JS handles. The embedder chooses whether to collect console calls.
pub enum ConsoleArgument {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Object,
    #[cfg(feature = "inspector")]
    Preview(InspectorProperties<(String, Option<ConsoleArgument>)>),
}
pub type ConsoleSink =
    Arc<dyn Fn(&str, Vec<ConsoleArgument>, Option<JavaScriptSourceLocation>) + Send + Sync>;

/// Agent creation parameters. No JS handles or document state cross
/// threads. A missing stack budget selects the runtime's own default.
#[derive(Clone, Default)]
pub struct RuntimeOptions {
    pub console: Option<ConsoleSink>,
    /// Parent for allocations of this agent's VM.
    pub memory_allocator: memory_allocator::MemoryAllocator,
    pub max_stack_size: Option<std::num::NonZeroUsize>,
    pub intl: Option<Arc<icu::intl::IntlProvider>>,
    pub default_time_zone: Option<HostTimeZone>,
    pub wasm: Option<crate::Wasm>,
}

/// Each document agent and dedicated worker creates an independent runtime
/// on its owning thread. Frame realms are managed by that agent's runtime.
// Kept: embedder agent creation service, impl in javascript and embedders.
pub trait ScriptRuntimeProvider: Send + Sync {
    /// Once per backing thread, before its first runtime. A provider can
    /// bind its thread-local resources to the supplied allocation owner.
    fn initialize_thread(&self, _owner: &memory_allocator::MemoryAllocator) {}

    fn create_runtime(&self, options: RuntimeOptions) -> Box<dyn JavaScriptRuntime>;
}

pub trait JavaScriptRuntime {
    fn SetScriptExecutionPaused(
        &mut self,
        _realm: &JavaScriptRealm,
        _paused: bool,
    ) -> Result<(), JavaScriptException> {
        Err(JavaScriptException {
            message: "runtime does not support script pause policy".into(),
            ..Default::default()
        })
    }
    /// Register the initial Document host on the existing realm, or create a
    /// separate host namespace for a replacement Document without a new realm.
    fn SelectDocumentHostObjectNamespace(
        &mut self,
        realm: &JavaScriptRealm,
        namespace: &JavaScriptHostObjectNamespace,
    );
    fn CreateHostObjectNamespace(
        &mut self,
        realm: &JavaScriptRealm,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
        initial: bool,
    ) -> Result<JavaScriptHostObjectNamespace, JavaScriptException>;
    /// Lends the current realm's host primitive scope to a native task. Callers
    /// already executing JS use their provided JavaScriptHostRuntime instead.
    /// The callback cannot retain or later upgrade this stack-only borrow.
    fn WithHostRuntime(
        &mut self,
        _realm: &JavaScriptRealm,
        _run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> Result<(), JavaScriptException> {
        Err(JavaScriptException {
            message: "native realm invocation is unavailable".into(),
            ..JavaScriptException::default()
        })
    }

    fn MemoryDiagnostics(&self, _realm: &JavaScriptRealm) -> Option<JavaScriptMemoryDiagnostics> {
        None
    }
    /// True when the engine's cycle collector should be scheduled by the
    /// embedding. Engines with an internal collector keep the default false.
    fn GarbageCollectionRequested(&self) -> bool {
        false
    }
    /// Runs an embedding-scheduled cycle collection on the realm owner.
    fn CollectGarbage(&mut self) {}
    fn CreateChildRealm(
        &mut self,
        parent: &JavaScriptRealm,
        host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    ) -> Result<JavaScriptRealm, JavaScriptException> {
        let mut result = None;
        self.WithHostRuntime(parent, &mut |runtime| {
            result = Some(runtime.CreateChildRealm(host.clone()));
        })?;
        result.expect("host runtime callback")
    }
    fn CreateRealm(&mut self, host: Rc<RefCell<dyn JavaScriptHostBindings>>) -> JavaScriptRealm;
    fn Evaluate(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        source_name: &str,
    ) -> JavaScriptResult;
    /// Prepare an external classic script without executing it. False owns
    /// pending compiler work; the host returns to its event loop and retries
    /// after the compilation wake. Evaluate still runs on this realm owner.
    /// Other backends retain their ordinary synchronous Evaluate behavior.
    fn PrepareClassicScript(
        &mut self,
        _realm: &JavaScriptRealm,
        _source: &str,
        _source_name: &str,
    ) -> bool {
        true
    }
    /// Parser and dynamic script queues retain the decoded source until
    /// execution. A background compiler can share that allocation across polls.
    fn PrepareSharedClassicScript(
        &mut self,
        realm: &JavaScriptRealm,
        source: &Arc<String>,
        source_name: &str,
    ) -> bool {
        self.PrepareClassicScript(realm, source, source_name)
    }
    /// Speculative compilation owns no execution or readiness task. The
    /// ordinary external script request must claim the exact source later.
    fn PreloadClassicScript(
        &mut self,
        _realm: &JavaScriptRealm,
        _source: &Arc<String>,
        _source_name: &str,
    ) {}
    fn ClearUnusedClassicPreloads(&mut self, _realm: &JavaScriptRealm) {}
    /// Trusted embedder initialization only; page-provided source uses Evaluate.
    fn EvaluateBootstrap(
        &mut self,
        realm: &JavaScriptRealm,
        source: &str,
        source_name: &str,
    ) -> JavaScriptResult {
        self.Evaluate(realm, source, source_name)
    }
    fn SupportsModules(&self) -> bool {
        false
    }
    /// Compile without resolving imports or executing user code. The record is
    /// realm-owned and can be retained across asynchronous dependency loading.
    fn CompileModule(
        &mut self,
        _realm: &JavaScriptRealm,
        _source: &str,
        source_name: &str,
    ) -> Result<JavaScriptModuleCompilation, JavaScriptException> {
        Err(JavaScriptResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            "Module compilation is unavailable",
            source_name,
            0,
            0,
        )
        .exception
        .unwrap())
    }
    /// None preserves the existing synchronous compiler for other engines.
    /// Some owns actual pending work; the caller must poll until real Ready.
    fn BeginCompileModule(
        &mut self,
        _realm: &JavaScriptRealm,
        _source: &str,
        _source_name: &str,
        _location: ScriptSourceLocationType,
    ) -> Option<JavaScriptModuleCompilationJob> {
        None
    }
    fn PollCompileModule(
        &mut self,
        _realm: &JavaScriptRealm,
        _job: &mut JavaScriptModuleCompilationJob,
    ) -> JavaScriptModuleCompilationPoll {
        JavaScriptModuleCompilationPoll::Ready(Err(JavaScriptResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            "Module compilation job is unavailable",
            "",
            0,
            0,
        )
        .exception
        .unwrap()))
    }
    /// Installed before creating realms. The embedder may request permanent
    /// execution termination from another thread when this Page closes.
    fn SetTerminationSignal(&mut self, _signal: Arc<std::sync::atomic::AtomicBool>) {}
    /// Configure compile-only execution before submitting scripts. None keeps
    /// compilation on the realm owner; the injected executor may also be inline.
    fn SetCompilationExecutor(
        &mut self,
        _executor: Option<std::sync::Arc<dyn executor::Executor>>,
    ) {
    }
    /// A worker may invoke only this Send + Sync host work notification; it
    /// must never borrow a realm, run JS, or run a microtask in the callback.
    fn SetModuleCompilationWake(&mut self, _wake: Option<JavaScriptModuleCompilationWake>) {}
    /// The embedder's code cache for this runtime's Page (Blink binds a
    /// blink::mojom::CodeCacheHost per frame; ScriptResource consumes and
    /// produces through it). External classic scripts prepared with
    /// PrepareClassicScript and kExternalFile modules then consume cached
    /// bytecode instead of compiling, and produce it after compiling. None
    /// (the default) disables the cache. Configure before submitting work.
    fn SetCodeCacheHost(&mut self, _host: Option<std::sync::Arc<dyn crate::code_cache::CodeCacheHost>>) {}
    /// Modulator::From(script_state): the realm's module map, which serves
    /// `import()` from any script of the realm, classic ones included
    /// (V8's HostImportModuleDynamically callback reaches the Modulator of
    /// the current context, modulator.cc / dynamic_module_resolver.cc). The
    /// realm keeps a resolver a module evaluation already installed.
    fn EnsureModuleResolver(
        &mut self,
        _realm: &JavaScriptRealm,
        _resolver: Rc<dyn JavaScriptModuleResolver>,
    ) {
    }
    fn EvaluateCompiledModule(
        &mut self,
        _realm: &JavaScriptRealm,
        _module: &JavaScriptValue,
        source_name: &str,
        _resolver: Option<Rc<dyn JavaScriptModuleResolver>>,
    ) -> JavaScriptResult {
        JavaScriptResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            "Compiled module evaluation is unavailable",
            source_name,
            0,
            0,
        )
    }
    fn EvaluateModule(
        &mut self,
        _realm: &JavaScriptRealm,
        _source: &str,
        source_name: &str,
        _loader: Option<Rc<dyn JavaScriptModuleResolver>>,
    ) -> JavaScriptResult {
        JavaScriptResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            "ECMAScript modules are unavailable",
            source_name,
            0,
            0,
        )
    }
    fn Call(
        &mut self,
        realm: &JavaScriptRealm,
        function: &JavaScriptFunction,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> JavaScriptResult;
    fn Clone(&mut self, _realm: &JavaScriptRealm, _value: &HostValue) -> HostResult {
        HostResult::Failure(
            JavaScriptExceptionKind::kTypeError,
            "This engine does not support structured serialization",
        )
    }
    fn EnqueueMicrotask(
        &mut self,
        _realm: &JavaScriptRealm,
        _function: &JavaScriptFunction,
    ) -> HostResult {
        HostResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            "Microtask enqueue is unavailable",
        )
    }
    fn PerformMicrotaskCheckpoint(&mut self);
    fn TakePendingExceptions(&mut self, _realm: &JavaScriptRealm) -> Vec<JavaScriptException> {
        Vec::new()
    }
}
