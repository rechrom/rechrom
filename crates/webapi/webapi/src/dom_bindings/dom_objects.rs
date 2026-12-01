//! The DOM area's non-node platform objects (`webapi_dom::wrappers`):
//! TreeWalker, NodeIterator, MutationObserver, MutationRecord,
//! XMLSerializer, DOMImplementation, StaticRange and Selection in the
//! Window's native wrapper store, and the routing of their generated
//! members, constructors and Document factories.
//!
//! TreeWalker / NodeIterator traversals call the author's NodeFilter, so
//! their operations run as a continuation in the current script invocation
//! (`PrepareTraversalMember`); every other member answers in the host call.
use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use std::any::Any;
use webapi_dom::mutation_observers::{MutationRecordOwner, ScriptMutationObserverHost};
use webapi_dom::traversal::NodeFilterHost;
use webapi_dom::wrappers::DOMWrapperStore;
use webapi_fetch::wrapper_store::NativeWrapperStore;

/// The interfaces whose objects are `NativeDOMObject`s.
const DOM_OBJECT_INTERFACES: &[&str] = &[
    "TreeWalker",
    "NodeIterator",
    "MutationObserver",
    "MutationRecord",
    "XMLSerializer",
    "DOMImplementation",
    "StaticRange",
    "Selection",
    "IntersectionObserver",
    "IntersectionObserverEntry",
    "ResizeObserver",
    "ResizeObserverEntry",
    "ResizeObserverSize",
    "NamedNodeMap",
    "Attr",
];

/// Root reason of a MutationObserver with registrations: Blink's
/// MutationObserverRegistration traces its observer from the observed node.
const OBSERVING_ROOT_REASON: u64 = 11;

/// Root reason of the document's Selection wrapper (a Window-owned
/// wrapper's, as History's and the GPU's).
const SELECTION_ROOT_REASON: u64 = 9;

/// One webapi_dom native owner bound to a wrapper (its identity is the
/// native's: ScriptWrappable <-> wrapper).
pub(super) struct NativeDOMObject {
    interface: &'static str,
    object: Rc<dyn Any>,
}

impl ScriptNativeObject for NativeDOMObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.object) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        self.interface
    }
    /// A ResizeObserverEntry traces its content rect and sizes.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(entry) = self
            .object
            .downcast_ref::<webapi_dom::observers::ScriptResizeObserverEntry>()
        {
            let (rect, sizes) = entry.TracedChildren();
            visit(Rc::new(super::geometry_wrappers::NativeGeometry(
                webapi_dom::geometry::GeometryObject::Rect(rect),
            )));
            for size in sizes {
                visit(Rc::new(NativeDOMObject {
                    interface: "ResizeObserverSize",
                    object: size,
                }));
            }
        }
    }
}

impl DOMWrapperStore for window_store::WindowWrapperStore {
    fn Wrap(&self, interface: &'static str, object: Rc<dyn Any>) -> HostObjectRef {
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeDOMObject { interface, object });
        HostObjectRef {
            id: NativeWrapperStore::EnsureObject(self, native),
        }
    }
    fn Native(&self, id: u64) -> Option<Rc<dyn Any>> {
        self.NativeFromValue::<NativeDOMObject>(&HostValue::Object(HostObjectRef { id }))
            .map(|native| native.object.clone())
    }
}

/// The Window store as the DOM area's observers borrow it
/// (`webapi_dom::observers`): their wrappers are NativeDOMObjects, their
/// rects geometry wrappers; an observing observer's wrapper is rooted as an
/// observing MutationObserver's.
impl webapi_dom::observers::ObserverHost for window_store::WindowWrapperStore {
    fn ObserverState(&self) -> &webapi_dom::observers::WindowObservers {
        &self.observers
    }
    fn Wrap(&self, interface: &'static str, object: Rc<dyn Any>) -> u64 {
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeDOMObject { interface, object });
        let id = NativeWrapperStore::EnsureObject(self, native.clone());
        if interface == "ResizeObserverEntry" {
            NativeWrapperStore::Trace(self, native);
        }
        id
    }
    fn Native(&self, id: u64) -> Option<Rc<dyn Any>> {
        DOMWrapperStore::Native(self, id)
    }
    fn WrapRect(&self, rect: Rc<webapi_dom::geometry::DOMRectNative>) -> u64 {
        webapi_dom::geometry::GeometryWrappers::GeometryWrapper(
            self,
            webapi_dom::geometry::GeometryObject::Rect(rect),
        )
        .id
    }
    fn SetObserving(&self, observer: u64, observing: bool) {
        self.PublishChange(javascript::javascript_runtime::HostObjectTraceChange::Root {
            id: observer,
            reason: OBSERVING_ROOT_REASON,
            rooted: observing,
        });
    }
    fn ScriptValue(&self, value: HostValue) -> HostValue {
        self.NamespaceValue(value)
    }
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        self.PostWindowTask(task)
    }
    fn IsContextDestroyed(&self) -> bool {
        webapi_bindings::wrapper_store::NativeObjectStore::IsContextDestroyed(self)
    }
}

/// The generated MutationObserver's delivery half
/// (`DOMNativeMutationObservers::DeliverScriptObserver`): record wrappers
/// in the Window's store and V8MutationCallback's exception report.
pub(super) struct MutationObserverScriptHost {
    pub(super) store: Rc<window_store::WindowWrapperStore>,
}

impl ScriptMutationObserverHost for MutationObserverScriptHost {
    fn WrapRecord(&self, record: MutationRecordOwner) -> HostObjectRef {
        self.store.Wrap("MutationRecord", Rc::new(record))
    }
    fn ReportException(&self, runtime: &mut dyn JavaScriptHostRuntime, result: HostResult) {
        if let Some(thrown) = result.thrown {
            runtime.ReportException(&thrown);
        } else if let Some(exception) = result.exception {
            let error = runtime.NewError(exception.kind, &exception.message);
            runtime.ReportException(&error);
        }
    }
}

/// V8NodeFilter::acceptNode in the current script invocation.
struct ScriptNodeFilter<'a> {
    runtime: &'a mut dyn JavaScriptHostRuntime,
    store: &'a window_store::WindowWrapperStore,
}

impl NodeFilterHost for ScriptNodeFilter<'_> {
    fn CallFilter(
        &mut self,
        filter: &JavaScriptFunction,
        node: HostObjectRef,
    ) -> webapi_bindings::idl::IDLResult<HostValue> {
        use webapi_bindings::idl::{IDLException, ScriptException};
        let node = self.store.NativeValue(node.id);
        let result = self.runtime.CallValue(
            &HostValue::JavaScriptFunction(filter.clone()),
            &HostValue::Undefined(Default::default()),
            &[node],
        );
        let script = |result: HostResult| {
            IDLException::Script(ScriptException {
                thrown: result.thrown,
                exception: result.exception,
            })
        };
        if result.thrown.is_some() || result.exception.is_some() {
            return Err(script(result));
        }
        // The unsigned short conversion of the callback's return value
        // (ToNumber, then modulo 2^16, as ToInt32's low 16 bits).
        let converted = self.runtime.ToInt32(&result.value);
        if converted.thrown.is_some() || converted.exception.is_some() {
            return Err(script(converted));
        }
        let value = match converted.value {
            HostValue::Number(value) => value as i32 as u16,
            _ => 0,
        };
        Ok(HostValue::Number(value as f64))
    }
}

/// The filter of a traversal member that never runs it (attribute reads
/// and the currentNode setter).
struct NoNodeFilter;

impl NodeFilterHost for NoNodeFilter {
    fn CallFilter(
        &mut self,
        _: &JavaScriptFunction,
        _: HostObjectRef,
    ) -> webapi_bindings::idl::IDLResult<HostValue> {
        Err(webapi_bindings::idl::IDLException::TypeError(
            "NodeFilter requires a script invocation".into(),
        ))
    }
}

impl DOMJavaScriptBindings {
    /// The DOM-area interface of wrapper `receiver`, if it is one of this
    /// module's objects.
    pub(super) fn DOMObjectInterface(&self, receiver: HostObjectId) -> Option<&'static str> {
        self.native_store
            .NativeFromValue::<NativeDOMObject>(&HostValue::Object(HostObjectRef { id: receiver }))
            .map(|native| native.interface)
    }

    /// Whether wrapper `receiver` implements `interface`. `None` when it is
    /// not one of this module's objects.
    pub(super) fn DOMObjectImplements(&self, receiver: HostObjectId, interface: &str) -> Option<bool> {
        let actual = self.DOMObjectInterface(receiver)?;
        Some(
            actual == interface
                || (actual == "StaticRange" && matches!(interface, "NodeRange" | "AbstractRange"))
                // attr.idl: `interface Attr : Node`.
                || (actual == "Attr" && interface == "Node"),
        )
    }

    /// A member of the generated DOM-object interfaces on wrapper
    /// `receiver` (a getter, a setter or an operation that runs no script).
    /// `None` when `receiver` is not one of this module's objects.
    pub(super) fn DispatchDOMObject(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let interface = self.DOMObjectInterface(receiver)?;
        Some(
            self.DispatchDOMObjectAs(interface, receiver, operation, member, arguments)
                .unwrap_or_else(Self::unhandled),
        )
    }

    fn DispatchDOMObjectAs(
        &self,
        interface: &str,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let store = &*self.native_store;
        match interface {
            "TreeWalker" | "NodeIterator" => webapi_dom::traversal::DispatchTraversal(
                &self.document,
                store,
                &mut NoNodeFilter,
                interface,
                receiver,
                operation,
                member,
                arguments,
            ),
            "MutationObserver" | "MutationRecord" => {
                let result = webapi_dom::mutation_observer_binding::DispatchMutationObserver(
                    &self.native_mutation_observers,
                    store,
                    &|nodes| self.StaticNodeList(nodes),
                    interface,
                    receiver,
                    operation,
                    member,
                    arguments,
                )?;
                // An observing MutationObserver stays alive with its
                // registrations; disconnect releases it.
                if interface == "MutationObserver"
                    && operation == IDLOperation::Call
                    && result.exception.is_none()
                    && result.thrown.is_none()
                    && matches!(member, "observe" | "disconnect")
                {
                    self.native_store.PublishChange(
                        javascript::javascript_runtime::HostObjectTraceChange::Root {
                            id: receiver,
                            reason: OBSERVING_ROOT_REASON,
                            rooted: member == "observe",
                        },
                    );
                }
                Some(result)
            }
            // IntersectionObserver / ResizeObserver and their entries
            // (`webapi_dom::observers`).
            _ if webapi_dom::observers::OBSERVER_INTERFACES.contains(&interface) => {
                let host: Rc<dyn webapi_dom::observers::ObserverHost> = self.native_store.clone();
                webapi_dom::observers::DispatchObserver(
                    &host, interface, receiver, operation, member, arguments,
                )
            }
            "XMLSerializer" | "DOMImplementation" => {
                let dom_operation = {
                    let owner = self.document.borrow();
                    webapi_dom::dom_parsing::DispatchDOMParsing(
                        owner.GetDocument(),
                        store,
                        interface,
                        receiver,
                        operation,
                        member,
                        arguments,
                    )
                }?;
                Some(webapi_dom::operations::Run(&self.emit_mutation, dom_operation))
            }
            // Element.attributes' NamedNodeMap and its Attr nodes
            // (`webapi_dom::named_node_map`): a NamedNodeMap's indexed and
            // named properties, then the generated members, then an Attr's
            // Node members.
            "NamedNodeMap" | "Attr" => {
                let dom_operation = {
                    let owner = self.document.borrow();
                    let document = owner.GetDocument();
                    if interface == "NamedNodeMap" && operation == IDLOperation::Get {
                        if let Some(result) = webapi_dom::named_node_map::IndexedOrNamedProperty(
                            document,
                            store,
                            &self.attr_nodes,
                            receiver,
                            member,
                        ) {
                            return Some(result);
                        }
                    }
                    webapi_dom::named_node_map::DispatchAttr(
                        document,
                        store,
                        &self.attr_nodes,
                        interface,
                        receiver,
                        operation,
                        member,
                        arguments,
                    )
                    .or_else(|| {
                        (interface == "Attr").then(|| {
                            webapi_dom::named_node_map::AttrNodeMember(
                                document,
                                store,
                                &self.attr_nodes,
                                receiver,
                                operation,
                                member,
                                arguments,
                            )
                        })?
                    })
                }?;
                Some(webapi_dom::operations::Run(&self.emit_mutation, dom_operation))
            }
            "StaticRange" => {
                let owner = self.document.borrow();
                webapi_dom::static_range::DispatchStaticRange(
                    owner.GetDocument(),
                    store,
                    receiver,
                    operation,
                    member,
                    arguments,
                )
            }
            "Selection" => {
                let Some(host) = self.services.host.selection.clone() else {
                    return Some(Self::type_error("Selection host is unavailable"));
                };
                let host = range_selection::SelectionHostAdapter {
                    bindings: self,
                    host,
                };
                webapi_dom::selection_binding::DispatchSelection(
                    &self.document,
                    &host,
                    operation,
                    member,
                    arguments,
                )
            }
            _ => None,
        }
    }

    /// The generated constructors of this module's interfaces
    /// (`__idlConstruct`). `None` for another interface.
    pub(super) fn ConstructDOMObject(&self, interface: &str, arguments: &[HostValue]) -> Option<HostResult> {
        if !matches!(
            interface,
            "MutationObserver"
                | "XMLSerializer"
                | "StaticRange"
                | "IntersectionObserver"
                | "ResizeObserver"
        ) {
            return None;
        }
        Some(
            self.DispatchDOMObjectAs(interface, 0, IDLOperation::Construct, "constructor", arguments)
                .filter(|result| result.handled)
                .unwrap_or_else(|| Self::type_error("Illegal constructor")),
        )
    }

    /// TreeWalker / NodeIterator operations on a wrapper of this store,
    /// prepared as a continuation: the traversal calls the NodeFilter in
    /// the current script invocation with no bindings or Document borrow
    /// held.
    pub(super) fn PrepareTraversalMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver != 0 || call.operation != HostOperation::kCall || call.member != "__domInvoke" {
            return None;
        }
        let [value, HostValue::String(member), rest @ ..] = call.arguments else {
            return None;
        };
        if member.starts_with("__") {
            return None;
        }
        let receiver = self.LocalHostObject(value)?;
        let interface = self.DOMObjectInterface(receiver)?;
        if !webapi_dom::traversal::IsTraversal(interface) {
            return None;
        }
        let owner = self.document.clone();
        let store = self.native_store.clone();
        let member = member.clone();
        let arguments = rest.to_vec();
        Some(Box::new(move |runtime| {
            let mut filter = ScriptNodeFilter {
                runtime,
                store: &store,
            };
            webapi_dom::traversal::DispatchTraversal(
                &owner,
                &*store,
                &mut filter,
                interface,
                receiver,
                IDLOperation::Call,
                &member,
                &arguments,
            )
            .unwrap_or_else(Self::unhandled)
        }))
    }

    /// Document::createTreeWalker / createNodeIterator (generated host
    /// members of Document): a new traversal object of this store. The
    /// arguments are the converted root, whatToShow (undefined for the
    /// SHOW_ALL default) and filter (a callback interface function, null or
    /// undefined).
    pub(super) fn CreateTraversal(&self, member: &str, arguments: &[HostValue]) -> HostResult {
        let root = match arguments.first() {
            Some(HostValue::Object(root)) => *root,
            _ => return Self::type_error("parameter 1 is not of type 'Node'."),
        };
        let what_to_show = match arguments.get(1) {
            Some(HostValue::Number(value)) => *value as u32,
            _ => u32::MAX,
        };
        let filter = match arguments.get(2) {
            Some(HostValue::JavaScriptFunction(filter)) => Some(filter.clone()),
            _ => None,
        };
        let store = &*self.native_store;
        let created = if member == "createTreeWalker" {
            let owner = self.document.borrow();
            webapi_dom::traversal::CreateTreeWalker(store, owner.GetDocument(), root, what_to_show, filter)
        } else {
            let mut owner = self.document.borrow_mut();
            webapi_dom::traversal::CreateNodeIterator(
                store,
                owner.GetDocumentMut(),
                root,
                what_to_show,
                filter,
            )
        };
        match created {
            Ok(object) => Self::value(HostValue::Object(object)),
            Err(error) => error.IntoHostResult(),
        }
    }

    /// Document::implementation ([SameObject]): the document's one
    /// DOMImplementation.
    pub(super) fn DocumentImplementation(&self, document: HostObjectId) -> HostResult {
        let store = &*self.native_store;
        let existing = self.dom_implementations.borrow().get(&document).cloned();
        let wrapper = match existing {
            Some(object) => store.Wrap("DOMImplementation", object),
            None => {
                let wrapper = webapi_dom::dom_parsing::CreateDOMImplementation(store, document);
                if let Some(object) = store.Native(wrapper.id) {
                    self.dom_implementations.borrow_mut().insert(document, object);
                }
                wrapper
            }
        };
        Self::value(HostValue::Object(wrapper))
    }

    /// Document.getSelection: the document's one Selection (DOMSelection of
    /// its TreeScope).
    pub(super) fn DocumentSelection(&self) -> HostResult {
        let object = self.selection_object.clone();
        Self::value(HostValue::Object(self.native_store.Wrap("Selection", object)))
    }

    /// Window.getSelection (window.idl, a host member of the generated
    /// Window): LocalDOMWindow::getSelection (local_dom_window.cc:1474-1480)
    /// answers the document's DOMSelection, lent with this store's
    /// namespace to the realm global host, which reads it in invoke().
    pub(crate) fn SelectionWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        let store = Rc::downgrade(&self.native_store);
        let object = self.selection_object.clone();
        let rooted = Cell::new(false);
        Rc::new(move || {
            let store = store.upgrade()?;
            let wrapper = store.Wrap("Selection", object.clone());
            // The document's DOMSelection is traced by its TreeScope for
            // the document's lifetime: root its wrapper once, as the
            // Window's other owned wrappers (History, GPU).
            if !rooted.replace(true) {
                store.PublishChange(javascript::javascript_runtime::HostObjectTraceChange::Root {
                    id: wrapper.id,
                    reason: SELECTION_ROOT_REASON,
                    rooted: true,
                });
            }
            Some(store.NativeValue(wrapper.id))
        })
    }

    /// Whether `interface` is one of this module's interfaces (or a range
    /// interface a StaticRange implements).
    pub(super) fn IsDOMObjectInterface(interface: &str) -> bool {
        DOM_OBJECT_INTERFACES.contains(&interface)
            || matches!(interface, "NodeRange" | "AbstractRange" | "Node")
    }

    /// Element::attributesForBindings (element.cc:1773-1782): the
    /// element's one NamedNodeMap wrapper.
    pub(super) fn ElementAttributes(&self, element: HostObjectId) -> HostResult {
        let map = self.attr_nodes.NamedNodeMap(element);
        Self::value(HostValue::Object(self.native_store.Wrap("NamedNodeMap", map)))
    }

    /// Whether wrapper `receiver` is a NamedNodeMap (its indexed and named
    /// properties are intercepted).
    pub(super) fn IsNamedNodeMap(&self, receiver: HostObjectId) -> bool {
        self.DOMObjectInterface(receiver) == Some("NamedNodeMap")
    }

    /// An Attr's Node members (`webapi_dom::named_node_map::AttrNodeMember`):
    /// `None` when `receiver` is no Attr.
    pub(super) fn AttrNodeMember(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if self.DOMObjectInterface(receiver) != Some("Attr") {
            return None;
        }
        let dom_operation = {
            let owner = self.document.borrow();
            webapi_dom::named_node_map::AttrNodeMember(
                owner.GetDocument(),
                &*self.native_store,
                &self.attr_nodes,
                receiver,
                operation,
                member,
                arguments,
            )
        };
        Some(match dom_operation {
            Some(operation) => webapi_dom::operations::Run(&self.emit_mutation, operation),
            None => Self::type_error("Illegal invocation"),
        })
    }

    /// Range::createContextualFragment (a host member of the generated
    /// Range): the DOM area chooses the context element and records the
    /// fragment's creation and parse (`webapi_dom::range::
    /// CreateContextualFragment`), which the Page applies with its
    /// fragment parser; answers the new DocumentFragment. `None` when
    /// `receiver` is no live Range.
    pub(super) fn CreateContextualFragment(
        &self,
        receiver: HostObjectId,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let range = self.NativeRange(receiver)?;
        let markup = match arguments.first() {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        let created = {
            let owner = self.document.borrow();
            webapi_dom::range::CreateContextualFragment(owner.GetDocument(), &range.0, markup)
        };
        Some(match created {
            Ok((mutations, fragment)) => {
                for mutation in &mutations {
                    (self.emit_mutation.borrow_mut())(mutation);
                }
                Self::value(HostValue::Object(HostObjectRef { id: fragment }))
            }
            Err(error) => error,
        })
    }

    /// Whether node `receiver` is a Document.
    pub(super) fn IsDocumentNode(&self, receiver: HostObjectId) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(receiver)
            .is_some_and(|index| document.Node(index).Type() == DOMNodeType::kDocument)
    }
}

/// DOMSelection (dom_selection.h): its tree scope is the bindings'
/// document; the selection itself is the frame's FrameSelection.
pub(super) struct SelectionOwner;
