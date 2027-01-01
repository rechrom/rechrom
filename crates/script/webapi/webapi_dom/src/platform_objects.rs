//! This area's non-node platform objects in the Window's native wrapper
//! store: TreeWalker, NodeIterator, MutationObserver, MutationRecord,
//! XMLSerializer, DOMImplementation, StaticRange, Selection, the
//! observers and their entries, NamedNodeMap / Attr, live Ranges,
//! DOMTokenLists and DOMStringMaps, with the routing of their generated
//! members, constructors and Document factories.
//!
//! TreeWalker / NodeIterator traversals call the author's NodeFilter, so
//! their operations run as a continuation in the current script invocation
//! (`PrepareTraversalMember`); every other member answers in the host call.
//!
//! [`DOMArea`] is the facade's per-realm state of this area, lent for one
//! host call: the live Document owner, the Window's store, the realm's
//! mutation emitter and the per-object [SameObject] tables the facade
//! holds.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dom::dom_mutation::DOMMutationEmitter;
use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectRef, HostObjectTraceChange, HostResult,
    HostValue, JavaScriptFunction, JavaScriptHostRuntime, JavaScriptValue,
};
use webapi_bindings::host_result::{type_error, unhandled, value};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult, ScriptException};
use webapi_bindings::named_properties::NamedPropertyCallback;
use webapi_bindings::wrapper_store::NativeObjectStore;

use crate::dataset::{self, DatasetDOMStringMap};
use crate::doors::DOMSelectionHost;
use crate::dom_token_list::{DOMTokenListNative, DispatchDOMTokenList};
use crate::mutation_observer_binding::StaticNodeListFactory;
use crate::mutation_observers::{
    DOMNativeMutationObservers, MutationRecordOwner, ScriptMutationObserverHost,
};
use crate::named_node_map::AttrNodes;
use crate::observers::ObserverHost;
use crate::script_wrappers::{
    DOMObjectStore, DatasetObject, NativeDOMObject, NativeOfStore, NativeRange, NativeTokenList,
};
use crate::traversal::NodeFilterHost;
use crate::wrappers::DOMWrapperStore;

/// The interfaces whose objects are `NativeDOMObject`s.
const DOM_OBJECT_INTERFACES: &[&str] = &[
    "TreeWalker",
    "NodeIterator",
    "MutationObserver",
    "MutationRecord",
    "XMLSerializer",
    "DOMImplementation",
    "DOMParser",
    "StaticRange",
    "CaretPosition",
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
pub const OBSERVING_ROOT_REASON: u64 = 11;

/// Root reason of the document's Selection wrapper (a Window-owned
/// wrapper's, as History's and the GPU's).
const SELECTION_ROOT_REASON: u64 = 9;

/// DOMSelection (dom_selection.h): its tree scope is the bindings'
/// document; the selection itself is the frame's FrameSelection.
pub struct SelectionOwner;

/// Whether `interface` is one of this module's interfaces (or a range
/// interface a StaticRange implements).
pub fn IsDOMObjectInterface(interface: &str) -> bool {
    DOM_OBJECT_INTERFACES.contains(&interface)
        || (crate::xpath_binding::AVAILABLE && crate::xpath_binding::XPATH_INTERFACES.contains(&interface))
        || (crate::svg_element::AVAILABLE && crate::svg_types::SVG_TYPE_INTERFACES.contains(&interface))
        || matches!(interface, "NodeRange" | "AbstractRange" | "Node")
}

/// The generated MutationObserver's delivery half
/// (`DOMNativeMutationObservers::DeliverScriptObserver`): record wrappers
/// in the Window's store and V8MutationCallback's exception report.
pub struct MutationObserverScriptHost<S> {
    pub store: Rc<S>,
}

impl<S: DOMObjectStore> ScriptMutationObserverHost for MutationObserverScriptHost<S> {
    fn WrapRecord(&self, record: MutationRecordOwner) -> HostObjectRef {
        DOMWrapperStore::Wrap(&*self.store, "MutationRecord", Rc::new(record))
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
struct ScriptNodeFilter<'a, S> {
    runtime: &'a mut dyn JavaScriptHostRuntime,
    store: &'a S,
}

impl<S: DOMObjectStore> NodeFilterHost for ScriptNodeFilter<'_, S> {
    fn CallFilter(&mut self, filter: &JavaScriptFunction, node: HostObjectRef) -> IDLResult<HostValue> {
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
    fn CallFilter(&mut self, _: &JavaScriptFunction, _: HostObjectRef) -> IDLResult<HostValue> {
        Err(IDLException::TypeError(
            "NodeFilter requires a script invocation".into(),
        ))
    }
}

/// The facade's per-realm state of this area, lent for one host call.
pub struct DOMArea<'a, S> {
    pub xpath: bool,
    pub document: &'a Rc<RefCell<DOM>>,
    pub store: &'a Rc<S>,
    pub emit_mutation: &'a Rc<RefCell<DOMMutationEmitter>>,
    pub mutation_observers: &'a Rc<DOMNativeMutationObservers>,
    pub attr_nodes: &'a AttrNodes,
    /// Each Document's DOMImplementation ([SameObject] implementation).
    pub dom_implementations: &'a RefCell<foundation::IdMap<u64, Rc<dyn Any>>>,
    /// The document's DOMSelection ([SameObject] getSelection).
    pub selection_object: &'a Rc<dyn Any>,
    /// Each element's DOMTokenList per attribute ([SameObject] classList;
    /// Blink keeps it in the element's rare data).
    pub token_lists: &'a RefCell<HashMap<(u64, &'static str), Rc<DOMTokenListNative>>>,
    /// Each element's DOMStringMap ([SameObject] dataset) and the ids whose
    /// named-property wrapper exists.
    pub datasets: &'a RefCell<foundation::IdMap<u64, Rc<DatasetDOMStringMap>>>,
    pub dataset_wrappers: &'a RefCell<HashSet<u64>>,
    /// Each SVG element's animated properties by attribute ([SameObject]
    /// className, href, viewBox, the SVGAnimatedLengths; Blink's
    /// element-owned SVGAnimatedPropertyBase members, `svg_types`).
    pub svg_properties: Option<&'a RefCell<HashMap<(u64, &'static str), Rc<dyn Any>>>>,
}

impl<'a, S: DOMObjectStore + ObserverHost> DOMArea<'a, S> {
    fn node(&self, id: u64) -> Option<usize> {
        self.document.borrow().GetDocument().FindNodeById(id)
    }

    /// The DOM-area interface of wrapper `receiver`, if it is one of this
    /// module's objects.
    pub fn DOMObjectInterface(&self, receiver: u64) -> Option<&'static str> {
        NativeOfStore::<NativeDOMObject>(&**self.store, receiver).map(|native| native.interface)
    }

    /// Whether wrapper `receiver` implements `interface`. `None` when it is
    /// not one of this module's objects.
    pub fn DOMObjectImplements(&self, receiver: u64, interface: &str) -> Option<bool> {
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
    pub fn DispatchDOMObject(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
        static_node_list: StaticNodeListFactory<'_>,
        selection: &DOMSelectionHost<'_>,
    ) -> Option<HostResult> {
        let interface = self.DOMObjectInterface(receiver)?;
        Some(
            self.DispatchDOMObjectAs(
                interface,
                receiver,
                operation,
                member,
                arguments,
                static_node_list,
                Some(selection),
            )
            .unwrap_or_else(unhandled),
        )
    }

    fn DispatchDOMObjectAs(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
        static_node_list: StaticNodeListFactory<'_>,
        selection: Option<&DOMSelectionHost<'_>>,
    ) -> Option<HostResult> {
        let store: &S = self.store;
        match interface {
            "TreeWalker" | "NodeIterator" => crate::traversal::DispatchTraversal(
                self.document,
                store,
                &mut NoNodeFilter,
                interface,
                receiver,
                operation,
                member,
                arguments,
            ),
            "MutationObserver" | "MutationRecord" => {
                let result = crate::mutation_observer_binding::DispatchMutationObserver(
                    self.mutation_observers,
                    store,
                    static_node_list,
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
                    store.Publish(vec![HostObjectTraceChange::Root {
                        id: receiver,
                        reason: OBSERVING_ROOT_REASON,
                        rooted: member == "observe",
                    }]);
                }
                Some(result)
            }
            // IntersectionObserver / ResizeObserver and their entries
            // (`observers`).
            _ if crate::observers::OBSERVER_INTERFACES.contains(&interface) => {
                let host: Rc<dyn ObserverHost> = self.store.clone();
                crate::observers::DispatchObserver(&host, interface, receiver, operation, member, arguments)
            }
            "XMLSerializer" | "DOMImplementation" | "DOMParser" => {
                let dom_operation = {
                    let owner = self.document.borrow();
                    crate::dom_parsing::DispatchDOMParsing(
                        owner.GetDocument(),
                        store,
                        interface,
                        receiver,
                        operation,
                        member,
                        arguments,
                    )
                }?;
                Some(crate::operations::Run(self.emit_mutation, dom_operation))
            }
            // Element.attributes' NamedNodeMap and its Attr nodes
            // (`named_node_map`): a NamedNodeMap's indexed and named
            // properties, then the generated members, then an Attr's Node
            // members.
            "NamedNodeMap" | "Attr" => {
                let dom_operation = {
                    let owner = self.document.borrow();
                    let document = owner.GetDocument();
                    if interface == "NamedNodeMap" && operation == IDLOperation::Get {
                        if let Some(result) = crate::named_node_map::IndexedOrNamedProperty(
                            document,
                            store,
                            self.attr_nodes,
                            receiver,
                            member,
                        ) {
                            return Some(result);
                        }
                    }
                    crate::named_node_map::DispatchAttr(
                        document,
                        store,
                        self.attr_nodes,
                        interface,
                        receiver,
                        operation,
                        member,
                        arguments,
                    )
                    .or_else(|| {
                        (interface == "Attr").then(|| {
                            crate::named_node_map::AttrNodeMember(
                                document,
                                store,
                                self.attr_nodes,
                                receiver,
                                operation,
                                member,
                                arguments,
                            )
                        })?
                    })
                }?;
                Some(crate::operations::Run(self.emit_mutation, dom_operation))
            }
            "CaretPosition" => {
                let owner = self.document.borrow();
                crate::caret_position::DispatchCaretPosition(
                    owner.GetDocument(),
                    store,
                    receiver,
                    operation,
                    member,
                    arguments,
                )
            }
            "StaticRange" => {
                let owner = self.document.borrow();
                crate::static_range::DispatchStaticRange(
                    owner.GetDocument(),
                    store,
                    receiver,
                    operation,
                    member,
                    arguments,
                )
            }
            // The SVG basic types (`svg_types`): a base-value write is one
            // setAttribute mutation on the property's element.
            _ if crate::svg_element::AVAILABLE && crate::svg_types::SVG_TYPE_INTERFACES.contains(&interface) => {
                let dom_operation = {
                    let owner = self.document.borrow();
                    crate::svg_types::DispatchSVGType(
                        owner.GetDocument(),
                        store,
                        interface,
                        receiver,
                        operation,
                        member,
                        arguments,
                    )
                }?;
                Some(crate::operations::Run(self.emit_mutation, dom_operation))
            }
            // XPathExpression / XPathResult (and the XPathEvaluator
            // constructor): XPathEvaluator's operations run as a
            // continuation (`PrepareXPathMember`).
            _ if crate::xpath_binding::AVAILABLE && self.xpath
                && crate::xpath_binding::XPATH_INTERFACES.contains(&interface) => {
                crate::xpath_binding::DispatchXPath(
                    self.document,
                    store,
                    self.attr_nodes,
                    interface,
                    receiver,
                    operation,
                    member,
                    arguments,
                )
            }
            "Selection" => {
                let Some(host) = selection.and_then(|resolve| resolve()) else {
                    return Some(type_error("Selection host is unavailable"));
                };
                let host = SelectionHostAdapter { area: self, host };
                crate::selection_binding::DispatchSelection(self.document, &host, operation, member, arguments)
            }
            _ => None,
        }
    }

    /// The generated constructors of this module's interfaces
    /// (`__idlConstruct`). `None` for another interface.
    pub fn ConstructDOMObject(
        &self,
        interface: &str,
        arguments: &[HostValue],
        static_node_list: StaticNodeListFactory<'_>,
    ) -> Option<HostResult> {
        // Range::Create ([CallWith=Document] constructor, range.cc:142-145):
        // a new live range collapsed at (the Window's document, 0).
        if interface == "Range" {
            let document_id = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                document.Node(document.Root()).Id()
            };
            return Some(self.CreateRange(document_id));
        }
        if !matches!(
            interface,
            "MutationObserver"
                | "XMLSerializer"
                | "DOMParser"
                | "StaticRange"
                | "IntersectionObserver"
                | "ResizeObserver"
        ) && !(crate::xpath_binding::AVAILABLE && self.xpath && interface == "XPathEvaluator") {
            return None;
        }
        Some(
            self.DispatchDOMObjectAs(
                interface,
                0,
                IDLOperation::Construct,
                "constructor",
                arguments,
                static_node_list,
                None,
            )
            .filter(|result| result.handled)
            .unwrap_or_else(|| type_error("Illegal constructor")),
        )
    }

    /// TreeWalker / NodeIterator operations on a wrapper of this store,
    /// prepared as a continuation: the traversal calls the NodeFilter in
    /// the current script invocation with no bindings or Document borrow
    /// held. `local` reads the local wrapper id of the receiver value.
    pub fn PrepareTraversalMember(
        &self,
        call: &HostCall<'_>,
        local: &dyn Fn(&HostValue) -> Option<u64>,
    ) -> Option<HostContinuation> {
        let Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
            receiver: value,
            member,
            arguments: rest,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        else {
            return None;
        };
        if member.starts_with("__") {
            return None;
        }
        let receiver = local(value)?;
        let interface = self.DOMObjectInterface(receiver)?;
        if !crate::traversal::IsTraversal(interface) {
            return None;
        }
        let owner = self.document.clone();
        let store = self.store.clone();
        let member = member.to_owned();
        let arguments = rest.to_vec();
        Some(Box::new(move |runtime| {
            let mut filter = ScriptNodeFilter {
                runtime,
                store: &*store,
            };
            crate::traversal::DispatchTraversal(
                &owner,
                &*store,
                &mut filter,
                interface,
                receiver,
                IDLOperation::Call,
                &member,
                &arguments,
            )
            .unwrap_or_else(unhandled)
        }))
    }

    /// XPathEvaluator's operations and Document's document_xpath_evaluator.idl
    /// host members (DocumentXPathEvaluator), prepared as a continuation:
    /// parsing calls the author's XPathNSResolver in the current script
    /// invocation with no bindings or Document borrow held. `local` reads
    /// the local wrapper id of the receiver value.
    pub fn PrepareXPathMember(
        &self,
        call: &HostCall<'_>,
        local: &dyn Fn(&HostValue) -> Option<u64>,
    ) -> Option<HostContinuation> {
        let Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
            receiver: value,
            member,
            arguments: rest,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        else {
            return None;
        };
        if !crate::xpath_binding::DOCUMENT_XPATH_MEMBERS.contains(&member) {
            return None;
        }
        let receiver = local(value)?;
        let document_receiver = webapi_bindings::binding_member::BindingMemberRef::Of(call)
            .is_some_and(|binding| binding.interface.name == "Document");
        if document_receiver {
            if !self.IsDocumentNode(receiver) {
                return None;
            }
        } else if self.DOMObjectInterface(receiver) != Some("XPathEvaluator") {
            return None;
        }
        let owner = self.document.clone();
        let store = self.store.clone();
        let member = member.to_owned();
        let arguments = rest.to_vec();
        Some(Box::new(move |runtime| {
            crate::xpath_binding::RunXPathEvaluatorOperation(
                &owner,
                &*store,
                runtime,
                receiver,
                document_receiver,
                &member,
                &arguments,
            )
            .unwrap_or_else(unhandled)
        }))
    }

    /// Document::createTreeWalker / createNodeIterator (generated host
    /// members of Document): a new traversal object of this store. The
    /// arguments are the converted root, whatToShow (undefined for the
    /// SHOW_ALL default) and filter (a callback interface function, null or
    /// undefined).
    pub fn CreateTraversal(&self, member: &str, arguments: &[HostValue]) -> HostResult {
        let root = match arguments.first() {
            Some(HostValue::Object(root)) => *root,
            _ => return type_error("parameter 1 is not of type 'Node'."),
        };
        let what_to_show = match arguments.get(1) {
            Some(HostValue::Number(value)) => *value as u32,
            _ => u32::MAX,
        };
        let filter = match arguments.get(2) {
            Some(HostValue::JavaScriptFunction(filter)) => Some(filter.clone()),
            _ => None,
        };
        let store: &S = self.store;
        let created = if member == "createTreeWalker" {
            let owner = self.document.borrow();
            crate::traversal::CreateTreeWalker(store, owner.GetDocument(), root, what_to_show, filter)
        } else {
            let mut owner = self.document.borrow_mut();
            crate::traversal::CreateNodeIterator(store, owner.GetDocumentMut(), root, what_to_show, filter)
        };
        match created {
            Ok(object) => value(HostValue::Object(object)),
            Err(error) => error.IntoHostResult(),
        }
    }

    /// Document::implementation ([SameObject]): the document's one
    /// DOMImplementation.
    pub fn DocumentImplementation(&self, document: u64) -> HostResult {
        let store: &S = self.store;
        let existing = self.dom_implementations.borrow().get(&document).cloned();
        let wrapper = match existing {
            Some(object) => DOMWrapperStore::Wrap(store, "DOMImplementation", object),
            None => {
                let wrapper = crate::dom_parsing::CreateDOMImplementation(store, document);
                if let Some(object) = DOMWrapperStore::Native(store, wrapper.id) {
                    self.dom_implementations.borrow_mut().insert(document, object);
                }
                wrapper
            }
        };
        value(HostValue::Object(wrapper))
    }

    /// Document.getSelection: the document's one Selection (DOMSelection of
    /// its TreeScope).
    pub fn DocumentSelection(&self) -> HostResult {
        let object = self.selection_object.clone();
        value(HostValue::Object(DOMWrapperStore::Wrap(&**self.store, "Selection", object)))
    }

    /// Window.getSelection (window.idl, a host member of the generated
    /// Window): LocalDOMWindow::getSelection (local_dom_window.cc:1474-1480)
    /// answers the document's DOMSelection, lent with this store's
    /// namespace to the realm global host, which reads it in invoke().
    pub fn SelectionWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        let store = Rc::downgrade(self.store);
        let object = self.selection_object.clone();
        let rooted = Cell::new(false);
        Rc::new(move || {
            let store = store.upgrade()?;
            let wrapper = DOMWrapperStore::Wrap(&*store, "Selection", object.clone());
            // The document's DOMSelection is traced by its TreeScope for
            // the document's lifetime: root its wrapper once, as the
            // Window's other owned wrappers (History, GPU).
            if !rooted.replace(true) {
                store.Publish(vec![HostObjectTraceChange::Root {
                    id: wrapper.id,
                    reason: SELECTION_ROOT_REASON,
                    rooted: true,
                }]);
            }
            Some(store.NativeValue(wrapper.id))
        })
    }

    /// Element::attributesForBindings (element.cc:1773-1782): the
    /// element's one NamedNodeMap wrapper.
    pub fn ElementAttributes(&self, element: u64) -> HostResult {
        let map = self.attr_nodes.NamedNodeMap(element);
        value(HostValue::Object(DOMWrapperStore::Wrap(&**self.store, "NamedNodeMap", map)))
    }

    /// Element's Attr node members (`named_node_map::ElementAttrNode`) on
    /// element `element` of the borrowed `document`.
    pub fn ElementAttrNode(
        &self,
        document: &dom::Document,
        element: u64,
        operation: crate::named_node_map::ElementAttrOperation,
    ) -> IDLResult<(Option<HostObjectRef>, Option<dom::dom_mutation::DOMMutation>)> {
        crate::named_node_map::ElementAttrNode(document, &**self.store, self.attr_nodes, element, operation)
    }

    /// An Attr's Node members (`named_node_map::AttrNodeMember`): `None`
    /// when `receiver` is no Attr.
    pub fn AttrNodeMember(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if self.DOMObjectInterface(receiver) != Some("Attr") {
            return None;
        }
        let dom_operation = {
            let owner = self.document.borrow();
            crate::named_node_map::AttrNodeMember(
                owner.GetDocument(),
                &**self.store,
                self.attr_nodes,
                receiver,
                operation,
                member,
                arguments,
            )
        };
        Some(match dom_operation {
            Some(operation) => crate::operations::Run(self.emit_mutation, operation),
            None => type_error("Illegal invocation"),
        })
    }

    // ---- Range (range.cc) ----

    /// The live Range of wrapper `id`.
    pub fn NativeRange(&self, id: u64) -> Option<Rc<NativeRange>> {
        NativeOfStore(&**self.store, id)
    }

    fn NewNativeRange(
        &self,
        start: dom::DOMBoundaryPoint,
        end: dom::DOMBoundaryPoint,
    ) -> Result<u64, dom::DOMRangeError> {
        let range = self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .CreateRange(start, end)?;
        Ok(self.store.EnsureObject(Rc::new(NativeRange(range))))
    }

    fn RangeCall(&self, receiver: u64, member: &str, arguments: &[HostValue]) -> Option<HostResult> {
        if member == "__rangeCreate" {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            // Document::createRange (document.cc) is Range::Create(*this)
            // for any Document: the window's, or one made by
            // DOMImplementation / DOMParser / XMLHttpRequest in this arena.
            let is_document = document
                .FindNodeById(receiver)
                .is_some_and(|index| document.Node(index).Type() == DOMNodeType::kDocument);
            if !is_document {
                return Some(type_error("Illegal Document invocation"));
            }
            let point = dom::DOMBoundaryPoint {
                node_id: receiver,
                offset: 0,
            };
            drop(owner);
            return Some(match self.NewNativeRange(point, point) {
                Ok(id) => value(self.store.NativeValue(id)),
                Err(error) => crate::dom_exception::ThrowRangeError(error),
            });
        }
        let range = self.NativeRange(receiver)?;
        let mut owner = self.document.borrow_mut();
        crate::range::CallRange(owner.GetDocumentMut(), &range.0, member, arguments)
    }

    /// Range::cloneRange (range.cc): a new live range with this range's
    /// boundary points. `None` when `receiver` is not a Range.
    pub fn CloneRange(&self, receiver: u64) -> Option<HostResult> {
        let range = self.NativeRange(receiver)?;
        let boundaries = self.document.borrow().GetDocument().Range(&range.0);
        let Some(boundaries) = boundaries else {
            return Some(crate::dom_exception::ThrowRangeError(dom::DOMRangeError::WrongDocument));
        };
        Some(match self.NewNativeRange(boundaries.start, boundaries.end) {
            Ok(id) => value(self.store.NativeValue(id)),
            Err(error) => crate::dom_exception::ThrowRangeError(error),
        })
    }

    /// A member of the generated Range / NodeRange / AbstractRange
    /// interfaces (`range_binding`) on Range wrapper `receiver`. `None`
    /// when `receiver` is not a Range or the member is not bound.
    pub fn DispatchGeneratedRange(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        // The Range host members (dom/build.rs `host`): cloneRange makes a
        // new live Range wrapper (range.cc:617-620 Range::cloneRange) and
        // createContextualFragment records the fragment parse, so neither
        // runs under the document borrow the generated members take.
        if operation == IDLOperation::Call {
            match member {
                "cloneRange" => return self.CloneRange(receiver),
                "createContextualFragment" => {
                    return self.CreateContextualFragment(receiver, arguments)
                }
                _ => {}
            }
        }
        let range = self.NativeRange(receiver)?;
        let ranges = |id: u64| self.NativeRange(id).map(|range| range.0.clone());
        let mut owner = self.document.borrow_mut();
        crate::bindings::DispatchRange(owner.GetDocumentMut(), &range.0, &ranges, operation, member, arguments)
    }

    /// Document::CreateCaretPosition (document.cc:1172-1175): a new
    /// CaretPosition at (`node_id`, `offset`) of this Document.
    pub fn CreateCaretPosition(&self, node_id: u64, offset: usize) -> HostResult {
        value(HostValue::Object(crate::caret_position::CreateCaretPosition(
            &**self.store,
            node_id,
            offset,
        )))
    }

    /// Range::Create(document, position, position) for Document::
    /// caretRangeFromPoint (document.cc): a new live range collapsed at
    /// (`node_id`, `offset`) of this Document.
    pub fn CreateCollapsedRange(&self, node_id: u64, offset: usize) -> HostResult {
        let point = dom::DOMBoundaryPoint { node_id, offset };
        match self.NewNativeRange(point, point) {
            Ok(id) => value(self.store.NativeValue(id)),
            Err(error) => crate::dom_exception::ThrowRangeError(error),
        }
    }

    /// Document::createRange and the Range constructor ([CallWith=Document]):
    /// a new live range collapsed at (document, 0).
    pub fn CreateRange(&self, document_id: u64) -> HostResult {
        self.RangeCall(document_id, "__rangeCreate", &[])
            .unwrap_or_else(|| type_error("Illegal Document invocation"))
    }

    /// A legacy Range call, answered now and returned by the continuation.
    pub fn PrepareRangeSelection(
        &self,
        receiver: u64,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        let result = self.RangeCall(receiver, member, arguments)?;
        Some(Box::new(move |_| result))
    }

    /// Range::createContextualFragment (a host member of the generated
    /// Range): `range::CreateContextualFragment` chooses the context
    /// element and records the fragment's creation and parse, which the
    /// Page applies with its fragment parser; answers the new
    /// DocumentFragment. `None` when `receiver` is no live Range.
    pub fn CreateContextualFragment(&self, receiver: u64, arguments: &[HostValue]) -> Option<HostResult> {
        let range = self.NativeRange(receiver)?;
        let markup = match arguments.first() {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        let created = {
            let owner = self.document.borrow();
            crate::range::CreateContextualFragment(owner.GetDocument(), &range.0, markup)
        };
        Some(match created {
            Ok((mutations, fragment)) => {
                for mutation in &mutations {
                    (self.emit_mutation.borrow_mut())(mutation);
                }
                value(HostValue::Object(HostObjectRef { id: fragment }))
            }
            Err(error) => error,
        })
    }

    /// Whether node `receiver` is a Document.
    pub fn IsDocumentNode(&self, receiver: u64) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(receiver)
            .is_some_and(|index| document.Node(index).Type() == DOMNodeType::kDocument)
    }

    // ---- DOMTokenList (dom_token_list.cc) ----

    fn TokenList(&self, id: u64) -> Option<Rc<NativeTokenList>> {
        NativeOfStore(&**self.store, id)
    }

    /// Whether wrapper `receiver` is a DOMTokenList.
    pub fn IsTokenList(&self, receiver: u64) -> bool {
        self.TokenList(receiver).is_some()
    }

    /// Element `element`'s DOMTokenList over `attribute` ([SameObject]).
    pub fn TokenListFor(&self, element: u64, attribute: &'static str) -> HostResult {
        if self.node(element).is_none() {
            return type_error("Illegal invocation");
        }
        let native = self
            .token_lists
            .borrow_mut()
            .entry((element, attribute))
            .or_insert_with(|| Rc::new(DOMTokenListNative { element, attribute }))
            .clone();
        // [SameObject]: Blink's generated getter returns the wrapper the
        // element's rare data already holds. The wrapper the store bound to
        // this native's identity (`NativeTokenList::ScriptIdentity`, the
        // address of `native`) is the one `EnsureObject` would return
        // without binding anything, so only a list without a live wrapper
        // allocates its store object.
        let identity = Rc::as_ptr(&native) as *const () as usize;
        let id = match self.store.WrapperId(identity) {
            Some(id) => id,
            None => self.store.EnsureObject(Rc::new(NativeTokenList(native))),
        };
        value(HostValue::Object(HostObjectRef { id }))
    }

    /// A member of the generated DOMTokenList on wrapper `receiver` (an
    /// index reads `item`). Its setAttribute mutation is emitted after the
    /// document borrow is released. `None` when `receiver` is not a
    /// DOMTokenList.
    pub fn DispatchGeneratedTokenList(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let list = self.TokenList(receiver)?;
        let index = (operation == IDLOperation::Get)
            .then(|| {
                member
                    .parse::<u32>()
                    .ok()
                    .filter(|index| *index != u32::MAX && index.to_string() == member)
            })
            .flatten();
        let index_argument;
        let (operation, member, arguments) = match index {
            Some(index) => {
                index_argument = [HostValue::Number(index as f64)];
                (IDLOperation::Call, "item", &index_argument[..])
            }
            None => (operation, member, arguments),
        };
        let dom_operation = {
            let owner = self.document.borrow();
            DispatchDOMTokenList(owner.GetDocument(), &list.0, operation, member, arguments)
        };
        let Some(dom_operation) = dom_operation else {
            return Some(unhandled());
        };
        let result = crate::operations::Run(self.emit_mutation, dom_operation);
        // A missing index is not a property (undefined).
        if index.is_some() && matches!(result.value, HostValue::Null(_)) {
            return Some(unhandled());
        }
        Some(result)
    }

    // ---- SVG animated properties (core/svg) ----

    /// Element `element`'s animated property `kind` over `attribute`
    /// ([SameObject]: the element owns it, svg_element.h), a wrapper of
    /// this store.
    pub fn SVGAnimatedProperty(
        &self,
        element: u64,
        attribute: &'static str,
        kind: crate::svg_types::SVGAnimatedPropertyKind,
    ) -> HostResult {
        if self.node(element).is_none() {
            return type_error("Illegal invocation");
        }
        let Some(properties) = self.svg_properties else {
            return type_error("Illegal invocation");
        };
        let object = properties
            .borrow_mut()
            .entry((element, attribute))
            .or_insert_with(|| crate::svg_types::CreateAnimatedProperty(element, attribute, kind))
            .clone();
        let store: &S = self.store;
        value(HostValue::Object(DOMWrapperStore::Wrap(store, kind.InterfaceName(), object)))
    }

    /// SVGPointTearOff::CreateDetached: a new SVGPoint of this store.
    pub fn CreateSVGPoint(&self, x: f32, y: f32) -> HostResult {
        let store: &S = self.store;
        value(HostValue::Object(crate::svg_types::CreateDetachedPoint(store, x, y)))
    }

    /// SVGRectTearOff::CreateDetached (svg_rect_tear_off.cc:83-90).
    pub fn CreateSVGRect(&self) -> HostResult {
        let store: &S = self.store;
        value(HostValue::Object(crate::svg_types::CreateDetachedRect(store)))
    }

    // ---- DOMStringMap (dataset_dom_string_map.cc) ----

    fn DatasetOf(&self, holder: u64) -> Option<Rc<DatasetDOMStringMap>> {
        NativeOfStore::<DatasetObject>(&**self.store, holder).map(|object| object.0.clone())
    }

    /// The element's dataset ([SameObject]): its named-property wrapper
    /// (V8DOMStringMap's named-property interceptors over `prototype`),
    /// created on the first read.
    pub fn PrepareDataset(&self, element: u64, prototype: Option<JavaScriptValue>) -> HostContinuation {
        let native = self
            .datasets
            .borrow_mut()
            .entry(element)
            .or_insert_with(|| Rc::new(DatasetDOMStringMap { element }))
            .clone();
        let id = self.store.EnsureObject(Rc::new(DatasetObject(native)));
        if !self.dataset_wrappers.borrow_mut().insert(id) {
            return Box::new(move |_| value(HostValue::Object(HostObjectRef { id })));
        }
        // dom_string_map.idl's named getter / setter / deleter (the
        // generated registry entry); V8DOMStringMap::
        // NamedPropertySetterCallback converts the value with
        // NativeValueTraits<IDLString>; the supported property names are
        // the data-* attributes (dataset_dom_string_map.cc).
        let binding = webapi_bindings::named_properties::NamedPropertiesBinding(
            &crate::idl::DOMStringMap_INTERFACE,
            HostValue::Object(HostObjectRef { id }),
            prototype.map_or_else(HostValue::default, HostValue::JavaScriptValue),
            javascript::javascript_runtime::HostNamedSetterConversion::DOMString,
            true,
        );
        Box::new(move |runtime| runtime.CreateNamedPropertiesObject(&binding))
    }

    /// Element::setAttribute / removeAttribute on the dataset's element
    /// (the attribute mutation through this realm's emitter).
    fn DatasetAttribute(&self, element: u64, member: &str, arguments: &[HostValue]) -> HostResult {
        let operation = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let Some(index) = document.FindNodeById(element) else {
                return type_error("Illegal invocation");
            };
            crate::element::AttributeOperation(document, index, element, member, arguments)
        };
        crate::operations::Run(self.emit_mutation, operation)
    }

    /// One named-property callback of DOMStringMap wrapper `holder`
    /// (dataset_dom_string_map.cc:153-203). `dom_exception` creates the
    /// realm's DOMException value of (name, message).
    pub fn CallDataset(
        &self,
        holder: u64,
        callback: NamedPropertyCallback,
        arguments: &[HostValue],
        dom_exception: &dyn Fn(HostValue, HostValue) -> HostValue,
    ) -> HostResult {
        let Some(map) = self.DatasetOf(holder) else {
            return type_error("Illegal invocation");
        };
        let element = map.element;
        if callback == NamedPropertyCallback::Enumerator {
            let owner = self.document.borrow();
            let names = dataset::Names(owner.GetDocument(), element);
            return value(HostValue::Array(names.into_iter().map(HostValue::String).collect()));
        }
        let name = match arguments.first() {
            Some(HostValue::String(name)) => name.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => return unhandled(),
        };
        match callback {
            NamedPropertyCallback::Getter => {
                let owner = self.document.borrow();
                match dataset::Item(owner.GetDocument(), element, &name) {
                    Some(item) => value(HostValue::String(item)),
                    None => unhandled(),
                }
            }
            NamedPropertyCallback::Query => {
                let owner = self.document.borrow();
                value(HostValue::Boolean(dataset::Contains(owner.GetDocument(), element, &name)))
            }
            NamedPropertyCallback::Setter => match dataset::SetItemAttribute(&name) {
                Err(message) => HostResult {
                    thrown: Some(dom_exception(
                        HostValue::String("SyntaxError".into()),
                        HostValue::String(message),
                    )),
                    ..Default::default()
                },
                Ok(attribute) => {
                    let item = arguments.get(1).cloned().unwrap_or_default();
                    self.DatasetAttribute(element, "setAttribute", &[HostValue::String(attribute), item])
                }
            },
            NamedPropertyCallback::Deleter => {
                let attribute = {
                    let owner = self.document.borrow();
                    dataset::DeleteItemAttribute(owner.GetDocument(), element, &name)
                };
                match attribute {
                    Some(attribute) => {
                        let result =
                            self.DatasetAttribute(element, "removeAttribute", &[HostValue::String(attribute)]);
                        if result.exception.is_some() || result.thrown.is_some() {
                            return result;
                        }
                        value(HostValue::Boolean(true))
                    }
                    None => value(HostValue::Boolean(false)),
                }
            }
            NamedPropertyCallback::Enumerator => type_error("Illegal invocation"),
        }
    }
}

/// The Window's frame and this
/// store's Range wrappers, lent to the generated Selection
/// (`selection_binding`).
struct SelectionHostAdapter<'a, 'b, S> {
    area: &'a DOMArea<'b, S>,
    host: interaction::Interaction<'static>,
}

impl<S: DOMObjectStore + ObserverHost> crate::selection_binding::SelectionHost
    for SelectionHostAdapter<'_, '_, S>
{
    fn Read(&self) -> Option<crate::selection_binding::SelectionPoints> {
        self.host.Query().DOMSelectionSnapshot(self.area.document)
    }
    fn ReadRange(&self) -> Option<crate::selection_binding::SelectionPoints> {
        self.host
            .Query()
            .DOMSelectionRangeSnapshot(self.area.document)
    }
    fn Write(&self, selection: Option<crate::selection_binding::SelectionPoints>) {
        // The FrameSelection write keeps the anchor / focus order.
        self.host
            .SetDOMSelectionFromRange(selection.map(|selection| dom::DOMStaticRange {
                start: selection.anchor,
                end: selection.focus,
            }));
    }
    fn Text(&self) -> Vec<u16> {
        self.host.Query().DOMSelectionText()
    }
    /// DomSelection::CreateRange: a new live Range wrapper.
    fn NewRange(&self, range: dom::DOMStaticRange) -> IDLResult<HostObjectRef> {
        self.area
            .NewNativeRange(range.start, range.end)
            .map(|id| HostObjectRef { id })
            .map_err(crate::range_binding::Exception)
    }
    fn LiveRange(&self, id: u64) -> Option<dom::DOMRangeHandle> {
        self.area.NativeRange(id).map(|range| range.0.clone())
    }
}
