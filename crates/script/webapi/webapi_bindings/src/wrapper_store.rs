//! The Window's native wrapper store as an area sees it, and the generated
//! bindings' host-call wire.
//!
//! The facade owns one store per Window execution context (Blink's
//! DOMDataStore plus the ScriptWrappable trace graph and the
//! ExecutionContext). Its identities, trace walk and context facts are the
//! generic [`WrapperStore`] (over the native object type: the areas name
//! `interaction`'s `ScriptNativeObject`; this runtime layer names no
//! engine), whose type-specific facts are the facade's [`WrapperHooks`]. An
//! area borrows the store through [`NativeObjectStore`] and keeps its own
//! per-API state and logic.
//!
//! [`GeneratedCall`] reads one host call of the generated bootstrap
//! (`webidl_codegen`'s `emit_js`): an attribute getter
//! (`__domAttributeGetter`), or a typed member function's call
//! (`binding_member`): a constructor, a static member, an attribute setter
//! or an operation.

use javascript::javascript_runtime::{
    HostCall, HostObjectRef, HostObjectTraceChange as C, HostOperation, HostValue,
    JavaScriptHostObjectNamespace, GLOBAL_HOST_OBJECT_ID, WeakJavaScriptHostObjectNamespace, WeakJavaScriptValue,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The interfaces whose wrapper ids the realm's class table records (the
/// bootstrap's prototype selection for native wrappers).
pub const CLASSED_INTERFACES: &[&str] = &[
    "AbortSignal", "CloseWatcher", "AbortController", "EventTarget", "History", "Navigation",
    "NavigationHistoryEntry", "NavigationTransition", "NavigationDestination",
    "NavigationActivation", "NavigationPrecommitController",
    "NavigationDeferPageSwapController", "NavigateEvent", "FormData", "Blob", "File", "URL",
    "URLSearchParams", "Request", "Response", "MediaQueryList", "DataTransfer",
    "DataTransferItemList", "DataTransferItem", "FileList", "InputDeviceCapabilities", "Touch",
    "TouchList",
    "TrustedHTML", "TrustedScript", "TrustedScriptURL", "TrustedTypePolicy",
    "TrustedTypePolicyFactory", "Headers", "TextEncoder", "TextDecoder", "URLPattern",
    "XMLHttpRequest",
    "XMLHttpRequestUpload", "Range", "DOMRectReadOnly", "DOMRect", "DOMRectList",
    "DOMMatrixReadOnly", "DOMMatrix", "DOMPointReadOnly", "DOMPoint", "DOMQuad",
    "DOMTokenList", "ValidityState", "ElementInternals", "CustomStateSet", "TreeWalker",
    "NodeIterator", "MutationObserver", "MutationRecord", "XMLSerializer",
    // The SVG basic types (webapi_dom `svg_types`: SVGElement.className,
    // href, viewBox, the SVGAnimatedLengths and their tear-offs): each
    // wrapper takes its interface prototype (and so its @@toStringTag), as
    // Blink's WrapperTypeInfo selects V8SVGAnimatedString & co.
    "SVGAnimatedString", "SVGAnimatedLength", "SVGAnimatedRect", "SVGLength", "SVGRect",
    "SVGPoint",
    "DOMParser", "DOMImplementation", "StaticRange", "CaretPosition", "Selection",
    "IntersectionObserver",
    // core/xml XPath (webapi_dom `xpath_binding`).
    "XPathEvaluator", "XPathExpression", "XPathResult",
    "IntersectionObserverEntry", "ResizeObserver", "ResizeObserverEntry",
    "ResizeObserverSize", "MessageChannel", "MessagePort", "MessageEvent", "Worker", "Storage",
    "FileReader", "BroadcastChannel",
    // modules/clipboard (webapi_fetch `clipboard_item`).
    "ClipboardItem",
    // core/scheduler, modules/locks, modules/permissions and modules/quota
    // (webapi_fetch).
    "Scheduler", "TaskController", "TaskSignal", "LockManager", "Lock", "Permissions",
    "PermissionStatus", "StorageManager",
    // modules/websockets and modules/eventsource (webapi_fetch).
    "WebSocket", "EventSource",
    "IdleDeadline", "Performance", "PerformanceEntry", "PerformanceMark", "PerformanceMeasure",
    "PerformanceEventTiming", "PerformanceResourceTiming", "PerformanceNavigationTiming",
    "PerformanceObserver", "PerformanceObserverEntryList",
    // The Page-reported timing entries and their attribution objects, and
    // the Window's EventCounts (webapi_window `performance`).
    "PerformancePaintTiming", "LargestContentfulPaint", "LayoutShift", "LayoutShiftAttribution",
    "PerformanceLongTaskTiming", "TaskAttributionTiming", "PerformanceElementTiming",
    "VisibilityStateEntry", "EventCounts", "GPU",
    "CustomElementRegistry", "NamedNodeMap", "Attr", "Animation", "CSSAnimation", "CSSTransition", "KeyframeEffect", "DocumentTimeline",
    "Path2D", "CanvasRenderingContext2D", "CanvasGradient", "CanvasPattern", "TextMetrics",
    "ImageData",
    // core/offscreencanvas, core/imagebitmap and modules/canvas's
    // OffscreenCanvas contexts (webapi_canvas).
    "OffscreenCanvas", "OffscreenCanvasRenderingContext2D", "ImageBitmap",
    "ImageBitmapRenderingContext",
    "ReadableStream", "ReadableStreamDefaultController", "ReadableStreamDefaultReader",
    "CountQueuingStrategy", "ByteLengthQueuingStrategy",
    "ReadableByteStreamController", "ReadableStreamBYOBReader", "ReadableStreamBYOBRequest",
    "WritableStream", "WritableStreamDefaultWriter", "WritableStreamDefaultController",
    "TransformStream", "TransformStreamDefaultController", "TextEncoderStream",
    "TextDecoderStream", "CompressionStream", "DecompressionStream",
    // modules/indexeddb (webapi_indexeddb).
    "IDBFactory", "IDBRequest", "IDBOpenDBRequest", "IDBDatabase", "IDBTransaction",
    "IDBObjectStore", "IDBIndex", "IDBCursor", "IDBCursorWithValue", "IDBKeyRange",
    "DOMStringList",
    // The Window's supplements (webapi_window `window_supplements`).
    "VisualViewport", "ScreenOrientation", "NetworkInformation", "UserActivation",
];

/// The native-type facts the generic [`WrapperStore`] needs: the facade
/// implements them over `interaction`'s ScriptNativeObject, the realm's
/// listener-target table and its trace graph (Blink ScriptWrappable::Trace
/// and the wrapper's EventTarget).
pub trait WrapperHooks<N: ?Sized> {
    /// The native identity of `object` (its ScriptWrappable address).
    fn Identity(&self, object: &N) -> usize;
    /// The Web IDL interface of `object`.
    fn InterfaceName(&self, object: &N) -> &'static str;
    /// The wrapper id already bound to `object`'s EventTarget, if any.
    fn EventTargetWrapper(&self, object: &N) -> Option<u64>;
    /// `object` was bound at `id` (its EventTarget joins the realm's table).
    fn DidStore(&self, id: u64, object: &N);
    /// Publish changes to the Window's trace graph.
    fn Publish(&self, changes: Vec<C>);
    /// `object`'s retained script values, each with the step that turns the
    /// native field weak once its edge is published (weak cell, panic text).
    fn VisitScriptValues(
        &self,
        object: &N,
        visit: &mut dyn FnMut(HostValue, &dyn Fn(WeakJavaScriptValue, &str)),
    );
    /// `object`'s native Member children.
    fn VisitNativeObjects(&self, object: &Rc<N>, visit: &mut dyn FnMut(Rc<N>));
    /// `object`'s ephemeron entries (key slot, value).
    fn VisitEphemerons(&self, object: &N, visit: &mut dyn FnMut(u64, Rc<N>));
}

/// One Window's DOMDataStore (wrapper identities), its trace publication
/// and its ExecutionContext facts, generic over the native type so this
/// runtime layer names no engine.
pub struct WrapperStore<N: ?Sized + 'static> {
    hooks: Box<dyn WrapperHooks<N>>,
    next_id: Rc<Cell<u64>>,
    classes: Rc<RefCell<HashMap<u64, &'static str>>>,
    namespace: RefCell<WeakJavaScriptHostObjectNamespace>,
    exception: Rc<dyn Fn(&str, &str) -> HostValue>,
    objects: RefCell<HashMap<u64, Rc<N>>>,
    identities: RefCell<HashMap<usize, u64>>,
    foreign_bindings: RefCell<HashMap<usize, WeakJavaScriptValue>>,
    destroyed: Cell<bool>,
}

impl<N: ?Sized + 'static> WrapperStore<N> {
    pub fn new(
        hooks: Box<dyn WrapperHooks<N>>,
        next_id: Rc<Cell<u64>>,
        classes: Rc<RefCell<HashMap<u64, &'static str>>>,
        exception: Rc<dyn Fn(&str, &str) -> HostValue>,
    ) -> Self {
        Self {
            hooks,
            next_id,
            classes,
            namespace: Default::default(),
            exception,
            objects: Default::default(),
            identities: Default::default(),
            foreign_bindings: Default::default(),
            destroyed: false.into(),
        }
    }
    pub fn Allocate(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id
            .set(id.checked_add(1).expect("native host identity"));
        id
    }
    pub fn Publish(&self, changes: Vec<C>) {
        self.hooks.Publish(changes);
    }
    pub fn StoreAt(&self, id: u64, object: Rc<N>) {
        self.identities
            .borrow_mut()
            .insert(self.hooks.Identity(&object), id);
        let interface = self.hooks.InterfaceName(&object);
        if CLASSED_INTERFACES.contains(&interface) {
            self.classes.borrow_mut().insert(id, interface);
        }
        self.hooks.DidStore(id, &object);
        self.objects.borrow_mut().insert(id, object);
        self.Publish(vec![C::Object { id }]);
    }
    pub fn EnsureObject(&self, object: Rc<N>) -> u64 {
        if let Some(&id) = self.identities.borrow().get(&self.hooks.Identity(&object)) {
            return id;
        }
        let id = self
            .hooks
            .EventTargetWrapper(&object)
            .unwrap_or_else(|| self.Allocate());
        self.StoreAt(id, object);
        id
    }
    pub fn Trace(&self, object: Rc<N>) {
        self.TraceVisited(object, &mut HashSet::new());
    }
    fn TraceVisited(&self, object: Rc<N>, visited: &mut HashSet<usize>) {
        if !visited.insert(self.hooks.Identity(&object)) {
            return;
        }
        let id = self.EnsureObject(object.clone());
        let mut slot = 0;
        self.hooks.VisitScriptValues(&object, &mut |current, traced| {
            match &current {
                HostValue::JavaScriptValue(current) => {
                    self.Publish(vec![C::ValueReference {
                        owner: id,
                        slot,
                        value: Some(current.clone()),
                    }]);
                    if let Some(weak) = current.Downgrade() {
                        traced(weak, "abort reason");
                    }
                }
                HostValue::Retained(..) => {
                    if let Some(reference) =
                        crate::native_reference::RetainedNativeReference(&current)
                    {
                        let current = reference.BindingCell().clone();
                        self.Publish(vec![C::ValueReference {
                            owner: id,
                            slot,
                            value: Some(current.clone()),
                        }]);
                        if let Some(weak) = current.Downgrade() {
                            traced(weak, "native script field");
                        }
                    }
                }
                // A Member naming the Window (UIEvent::view_): the realm's
                // global outlives every native object, so no edge keeps it.
                HostValue::Object(target) if target.id == GLOBAL_HOST_OBJECT_ID => {}
                HostValue::Object(target) => self.Publish(vec![C::Reference {
                    owner: id,
                    slot,
                    target: Some(target.id),
                }]),
                _ => {}
            }
            slot += 1;
        });
        let mut natives = Vec::new();
        self.hooks
            .VisitNativeObjects(&object, &mut |value| natives.push(value));
        let mut targets = Vec::new();
        for native in natives {
            if let Some(foreign) = self.ForeignBinding(self.hooks.Identity(&native)) {
                self.Publish(vec![C::ValueReference {
                    owner: id,
                    slot,
                    value: Some(foreign.Upgrade().expect(
                        "foreign native source Member retains its original binding cell",
                    )),
                }]);
                slot += 1;
            } else {
                targets.push(self.EnsureObject(native.clone()));
                self.TraceVisited(native, visited);
            }
        }
        self.Publish(vec![C::ReferenceList {
            owner: id,
            targets: targets.into(),
        }]);
        self.hooks.VisitEphemerons(&object, &mut |key, native| {
            let target = self.EnsureObject(native.clone());
            self.Publish(vec![C::Ephemeron {
                owner: id,
                slot: key,
                entry: Some((key, target)),
            }]);
            self.TraceVisited(native, visited);
        });
    }
    /// The script value of the wrapper `id` in the Window's namespace.
    pub fn NativeValue(&self, id: u64) -> HostValue {
        self.NamespaceValue(HostValue::Object(HostObjectRef { id }))
    }
    /// `value`, whose object references are wrappers of this store, in the
    /// Window's namespace.
    pub fn NamespaceValue(&self, value: HostValue) -> HostValue {
        self.Namespace()
            .expect("original native Window namespace")
            .Wrap(value)
    }
    pub fn BindNamespace(&self, namespace: &JavaScriptHostObjectNamespace) {
        *self.namespace.borrow_mut() = namespace.Downgrade();
    }
    pub fn Namespace(&self) -> Option<JavaScriptHostObjectNamespace> {
        self.namespace.borrow().Upgrade()
    }
    pub fn ScriptObject(&self, id: u64) -> Option<Rc<N>> {
        self.objects.borrow().get(&id).cloned()
    }
    /// Every bound native object (ExecutionContext teardown).
    pub fn Objects(&self) -> Vec<Rc<N>> {
        self.objects.borrow().values().cloned().collect()
    }
    pub fn WrapperId(&self, identity: usize) -> Option<u64> {
        self.identities.borrow().get(&identity).copied()
    }
    /// The collector released wrapper `id`.
    pub fn Retire(&self, id: u64) {
        let object = self.objects.borrow_mut().remove(&id);
        if let Some(object) = object {
            self.identities
                .borrow_mut()
                .remove(&self.hooks.Identity(&object));
        }
    }
    pub fn IsContextDestroyed(&self) -> bool {
        self.destroyed.get()
    }
    /// Mark the ExecutionContext destroyed; whether it already was.
    pub fn MarkContextDestroyed(&self) -> bool {
        self.destroyed.replace(true)
    }
    pub fn Exception(&self, name: &str, message: &str) -> HostValue {
        (self.exception)(name, message)
    }
    pub fn ForeignBinding(&self, identity: usize) -> Option<WeakJavaScriptValue> {
        self.foreign_bindings.borrow().get(&identity).cloned()
    }
    pub fn RememberForeignBinding(&self, identity: usize, binding: WeakJavaScriptValue) {
        self.foreign_bindings
            .borrow_mut()
            .insert(identity, binding);
    }
}

/// The Window's store as an area sees it: wrapper identity, tracing and the
/// ExecutionContext facts, all over the store's [`WrapperStore`].
pub trait NativeObjectStore: 'static {
    /// The native object type the store binds (`dyn ScriptNativeObject`).
    type Native: ?Sized + 'static;
    /// The store's wrapper identities and trace publication.
    fn Wrappers(&self) -> &WrapperStore<Self::Native>;
    /// A fresh host object id.
    fn Allocate(&self) -> u64 {
        self.Wrappers().Allocate()
    }
    /// Bind `object` to the wrapper `id`.
    fn StoreAt(&self, id: u64, object: Rc<Self::Native>) {
        self.Wrappers().StoreAt(id, object)
    }
    /// The wrapper id of `object`, binding a new one if it has none.
    fn EnsureObject(&self, object: Rc<Self::Native>) -> u64 {
        self.Wrappers().EnsureObject(object)
    }
    /// Publish `object`'s trace edges (and its native children's).
    fn Trace(&self, object: Rc<Self::Native>) {
        self.Wrappers().Trace(object)
    }
    /// Publish trace-graph changes.
    fn Publish(&self, changes: Vec<C>) {
        self.Wrappers().Publish(changes)
    }
    /// The script value of the wrapper `id` in the Window's namespace.
    fn NativeValue(&self, id: u64) -> HostValue {
        self.Wrappers().NativeValue(id)
    }
    /// The native object bound to the wrapper `id`.
    fn ScriptObject(&self, id: u64) -> Option<Rc<Self::Native>> {
        self.Wrappers().ScriptObject(id)
    }
    /// The wrapper id bound to a native object identity, if any.
    fn WrapperId(&self, identity: usize) -> Option<u64> {
        self.Wrappers().WrapperId(identity)
    }
    /// ExecutionContext::IsContextDestroyed.
    fn IsContextDestroyed(&self) -> bool {
        self.Wrappers().IsContextDestroyed()
    }
    /// Whether the store's host object namespace exists yet.
    fn HasNamespace(&self) -> bool {
        self.Wrappers().Namespace().is_some()
    }
    /// The store's host object namespace, while it lives.
    fn Namespace(&self) -> Option<JavaScriptHostObjectNamespace> {
        self.Wrappers().Namespace()
    }
    /// The DOMException factory (name, message).
    fn Exception(&self, name: &str, message: &str) -> HostValue {
        self.Wrappers().Exception(name, message)
    }
    /// The binding cell another namespace's wrapper of `identity` retains.
    fn ForeignBinding(&self, identity: usize) -> Option<WeakJavaScriptValue> {
        self.Wrappers().ForeignBinding(identity)
    }
    /// Remember the binding cell of another namespace's wrapper.
    fn RememberForeignBinding(&self, identity: usize, binding: WeakJavaScriptValue) {
        self.Wrappers().RememberForeignBinding(identity, binding)
    }
}

/// One host call of the generated bootstrap.
#[derive(Clone, Copy)]
pub enum GeneratedCall<'a> {
    /// `__domAttributeGetter(receiver, interface, member, ...)`.
    Getter {
        receiver: &'a HostValue,
        interface: &'a str,
        member: &'a str,
    },
    /// An attribute setter's member function: `(receiver, value, ...)`.
    Setter {
        receiver: &'a HostValue,
        interface: &'a str,
        member: &'a str,
        value: &'a HostValue,
    },
    /// A constructor's (or legacy factory function's) member function:
    /// `(global, arguments...)`.
    Construct {
        interface: &'a str,
        arguments: &'a [HostValue],
    },
    /// A static member's (or namespace operation's) member function:
    /// `(global, arguments...)`, under its `Dispatch<Name>` key.
    Static {
        interface: &'a str,
        member: &'a str,
        arguments: &'a [HostValue],
    },
    /// An operation's (the stringifier's, the iterable step's) member
    /// function: `(receiver, arguments...)`.
    Operation {
        receiver: &'a HostValue,
        member: &'a str,
        arguments: &'a [HostValue],
    },
}

impl<'a> GeneratedCall<'a> {
    /// The generated call `call` carries: a global `kCall` of
    /// `__domAttributeGetter`, or a typed binding member call
    /// (`binding_member`) with its receiver first. An EventHandler
    /// attribute's accessors are no generated call of these kinds.
    pub fn Read(call: &HostCall<'a>) -> Option<Self> {
        if call.receiver != 0 || call.operation != HostOperation::kCall {
            return None;
        }
        if let Some(binding) = crate::binding_member::BindingMemberRef::Of(call) {
            return Self::FromBinding(&binding, call.arguments);
        }
        Self::FromWire(call.member, call.arguments)
    }

    /// The generated call of typed binding member `binding` with
    /// `arguments` (the receiver first).
    pub fn FromBinding(
        binding: &crate::binding_member::BindingMemberRef,
        arguments: &'a [HostValue],
    ) -> Option<Self> {
        use javascript::javascript_runtime::HostBindingKind as K;
        let [receiver, rest @ ..] = arguments else {
            return None;
        };
        Some(match binding.kind {
            K::Setter => Self::Setter {
                receiver,
                interface: binding.interface.name,
                member: binding.member?.name,
                value: rest.first()?,
            },
            K::Operation | K::Stringifier | K::Iterate => Self::Operation {
                receiver,
                member: binding.DispatchName(),
                arguments: rest,
            },
            K::Static => Self::Static {
                interface: binding.interface.name,
                member: binding.DispatchName(),
                arguments: rest,
            },
            K::Constructor | K::LegacyFactoryFunction => Self::Construct {
                interface: binding.ConstructedInterface(),
                arguments: rest,
            },
            K::EventHandlerGetter | K::EventHandlerSetter => return None,
        })
    }

    /// The generated call of host member `member` with `arguments`: a
    /// native attribute getter (`__domAttributeGetter`).
    pub fn FromWire(member: &'a str, arguments: &'a [HostValue]) -> Option<Self> {
        match (member, arguments) {
            (
                "__domAttributeGetter",
                [receiver, HostValue::String(interface), HostValue::String(member), ..],
            ) => Some(Self::Getter {
                receiver,
                interface,
                member,
            }),
            _ => None,
        }
    }
}
