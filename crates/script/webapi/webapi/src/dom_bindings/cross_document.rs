//! Node arguments of another Document's bindings: a node of a same-origin
//! frame's Document (or of a previous Document of this Window) passed to a
//! member of this Document's nodes.
//!
//! Blink has one heap: a Node of any same-origin Document is a valid Node
//! argument (V8Node::HasInstance checks the wrapper type only), and each
//! member runs its cross-document algorithm on it. Rechrom's Documents are
//! separate arenas whose node ids count independently, so such an argument
//! crosses as a wrapper still tagged with its own namespace
//! (`HostValue::Retained`) and is never read as an id of this Document
//! (`webapi_bindings::native_reference::NamesNodeOfAnotherDocument`; the
//! interface-typed conversion throws for it). The other Document's bindings
//! lend their `CrossDocumentPort` (their `NativeDocumentOwner`). The members
//! below implement Blink's algorithm over the other arena:
//!
//! - Node::contains / isSameNode: false (node.cc: `this == other` or
//!   IsDescendantOf, which never crosses Documents).
//! - Node::isEqualNode: the structural comparison across both arenas.
//! - Node::compareDocumentPosition: DISCONNECTED | IMPLEMENTATION_SPECIFIC
//!   and a consistent PRECEDING / FOLLOWING order (node.cc's
//!   different-tree branch, which orders by node address; here by arena
//!   then node id).
//! - Document::importNode: Node::Clone with this Document as the factory,
//!   reading the original in its own arena (`kImportNode` with its
//!   `DOMImportSource`).
//! - Node::moveBefore: HierarchyRequestError (node.cc:744-769: a
//!   state-preserving atomic move needs one shadow-including root).
//! - Adoption: Document::adoptNode (document.cc:1784-1840), and
//!   ContainerNode::InsertBefore / AppendChild / ReplaceChild, the
//!   ParentNode / ChildNode insertions and Element::insertAdjacentElement,
//!   whose AdoptAndInsertBefore / AdoptAndAppendChild call TreeScope::
//!   AdoptIfNeeded (container_node.cc:439-456) after the node left its old
//!   parent (CollectChildrenAndRemoveFromOldParent, :168-184). Each moved
//!   node (`AdoptForeignNode`):
//!   1. leaves its parent through its own Document's mutation path (the
//!      other frame's RemoveChild: mutation records, live Range and
//!      NodeIterator fixups, the focus step, layout detachment);
//!   2. moves into this arena (`kAdoptNode` with an import source,
//!      `PersistentDocument::AdoptNodeFromDocument`: TreeScopeAdopter::
//!      MoveTreeToNewScope), through this Document's mutation path;
//!   3. keeps its JS wrapper: the other namespace's wrapper of each moved
//!      node is rebound to its new id here (`JavaScriptHostObjectNamespace::
//!      MoveWrapper`; Blink's wrapper is the same Node's, in its creation
//!      context);
//!   4. keeps its event listeners (Node::MoveEventListenersToNewDocument,
//!      tree_scope_adopter.cc:327-329): each registration moves to the new
//!      id's EventTarget here with its options and callback context.
//!
//!   The insertion members then run as this Document's own call with the
//!   moved nodes (the same member, now given local nodes), so the insertion
//!   steps, mutation records and validity checks are the ordinary ones.
//!   The checks Blink runs before the removal (EnsurePreInsertionValidity,
//!   container_node.cc:244-330) run first for a single moved node.
//!
//! Not moved with the node (each still names the original, now a
//! parentless node of the other arena): the other Document's mutation
//! observer registrations on the moved nodes (Node::
//! MoveMutationObserversToNewDocument), its NodeIterators rooted in them,
//! the [SameObject] wrappers the other bindings keep per node (classList,
//! dataset, attributes / Attr nodes, style, ValidityState,
//! ElementInternals), an AbortSignal bound to a moved listener, and the
//! custom element definition (a defined element is recorded as failed
//! here; Rechrom has no adoptedCallback reaction).
use super::*;
use dom::dom_mutation::DOMImportSource;
use javascript::javascript_runtime::JavaScriptCallbackContext;
use webapi_bindings::binding_member::BindingMemberRef;
use webapi_dom::node_binding::{
    DOCUMENT_POSITION_DISCONNECTED, DOCUMENT_POSITION_FOLLOWING,
    DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC, DOCUMENT_POSITION_PRECEDING,
};
use webapi_events::event_listeners::{CreateListenerTarget, ListenerBindingGraph};

/// What another Document's bindings reach of these bindings when a node
/// moves between them: the Document, its mutation path (the frame's
/// `ApplyDOMMutation` through the scoped emitter) and its listener targets.
/// The bindings answer it as their `NativeDocumentOwner`.
pub(super) struct CrossDocumentPort {
    pub(super) document: Rc<RefCell<DOM>>,
    emit_mutation: Rc<RefCell<DOMMutationEmitter>>,
    scoped_emit_mutation: RefCell<Option<ScopedDOMMutationEmitter>>,
    listeners: ListenerTargets,
    host_graph: Rc<DOMHostGraph>,
    next_listener_slot: Rc<Cell<u64>>,
    callback_context: Rc<RefCell<Option<JavaScriptCallbackContext>>>,
    native_store: Rc<window_store::WindowWrapperStore>,
    event_handler_registry: Rc<EventHandlerRegistryTargets>,
    event_handler_document: dom::Node,
    event_handler_attributes: Rc<event_handler_attributes::EventHandlerAttributes>,
}

impl CrossDocumentPort {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        document: Rc<RefCell<DOM>>,
        emit_mutation: Rc<RefCell<DOMMutationEmitter>>,
        listeners: ListenerTargets,
        host_graph: Rc<DOMHostGraph>,
        next_listener_slot: Rc<Cell<u64>>,
        callback_context: Rc<RefCell<Option<JavaScriptCallbackContext>>>,
        native_store: Rc<window_store::WindowWrapperStore>,
        event_handler_registry: Rc<EventHandlerRegistryTargets>,
        event_handler_document: dom::Node,
        event_handler_attributes: Rc<event_handler_attributes::EventHandlerAttributes>,
    ) -> Self {
        Self {
            document,
            emit_mutation,
            scoped_emit_mutation: RefCell::new(None),
            listeners,
            host_graph,
            next_listener_slot,
            callback_context,
            native_store,
            event_handler_registry,
            event_handler_document,
            event_handler_attributes,
        }
    }

    // V8PerIsolateData::HasInstance (v8_per_isolate_data.cc:236-254)
    // uses the wrapper's own type, even for a method borrowed from a
    // different realm. As for nodes, only its owner can interpret its id.
    pub(super) fn NativeImplements(value: &HostValue, interface: &str) -> bool {
        use webapi_bindings::native_reference::{LocalHostObject, RetainedNamespace};
        let Some(owner) = RetainedNamespace(value) else { return false };
        let Some(id) = LocalHostObject(value, &|| Some(owner.clone())) else { return false };
        owner.Upgrade()
            .and_then(|namespace| namespace.NativeDocumentOwner())
            .and_then(|port| port.downcast::<Self>().ok())
            .is_some_and(|port| match interface {
                "EventTarget" => port.native_store.NativeTarget(id).is_some(),
                _ => webapi_window::window_members::PerformanceObjectImplements(
                    &*port.native_store, id, interface,
                ),
            })
    }

    /// The bindings' scoped emitter (`SetScopedMutationEmitter`).
    pub(super) fn SetScopedMutationEmitter(&self, emitter: Option<ScopedDOMMutationEmitter>) {
        *self.scoped_emit_mutation.borrow_mut() = emitter;
    }

    /// One mutation through this Document's mutation path, in `runtime`'s
    /// turn (the frame's ApplyDOMMutation, as the bindings' own scoped
    /// mutations go).
    fn Emit(
        &self,
        mutation: &DOMMutation,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<(), dom::error::DOMException> {
        let scoped = self.scoped_emit_mutation.borrow().clone();
        match scoped {
            Some(emit) => emit(mutation, runtime),
            None => {
                (self.emit_mutation.borrow_mut())(mutation);
                Ok(())
            }
        }
    }

    /// The EventTarget of node `id` of this Document (the bindings'
    /// `ListenerTarget`).
    fn ListenerTarget(&self, id: HostObjectId) -> Rc<interaction::events::EventTarget> {
        self.event_handler_attributes.Apply();
        self.listeners
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                CreateListenerTarget(
                    id,
                    &self.document,
                    self.event_handler_document,
                    None,
                    Rc::downgrade(&self.host_graph) as std::rc::Weak<dyn ListenerBindingGraph>,
                    &self.event_handler_registry,
                )
            })
            .clone()
    }

    /// Node::MoveEventListenersToNewDocument (tree_scope_adopter.cc:327-329)
    /// of one moved node: its registrations leave `source`'s EventTarget of
    /// `from` and are registered, in order and with the same options and
    /// callback context, on `destination`'s EventTarget of `to`. Event
    /// handler content attribute listeners are not moved: the adopted
    /// element's own attributes recreate them here (AttributeChanged
    /// during the adoption's clone of the attributes).
    fn MoveEventListeners(
        source: &CrossDocumentPort,
        destination: &CrossDocumentPort,
        from: HostObjectId,
        to: HostObjectId,
    ) {
        source.event_handler_attributes.Apply();
        let Some(target) = source.listeners.borrow_mut().remove(&from) else {
            return;
        };
        // Each callback is held strongly until the destination traces it.
        let mut moved = Vec::new();
        for event_type in target.EventTypes() {
            let Some(registered) = target.GetEventListeners(&event_type) else {
                continue;
            };
            for registered in registered.borrow().iter() {
                if registered.Removed() {
                    continue;
                }
                let Some(callback) = registered.Callback() else {
                    continue;
                };
                let Some(listener) =
                    (callback.as_ref() as &dyn std::any::Any).downcast_ref::<Listener>()
                else {
                    continue;
                };
                if listener.callback.ContentAttributeHandler().is_some() {
                    continue;
                }
                let Some(function) = listener.callback.Resolve() else {
                    continue;
                };
                moved.push((
                    event_type.clone(),
                    registered.Options(),
                    function,
                    listener.attribute,
                    listener.context.clone(),
                ));
            }
        }
        target.RemoveAllEventListeners();
        if moved.is_empty() {
            return;
        }
        let destination_target = destination.ListenerTarget(to);
        for (event_type, options, function, attribute, context) in moved {
            let slot = destination.next_listener_slot.get();
            assert!(slot < 1 << 62, "listener reference slots exhausted");
            destination.next_listener_slot.set(slot + 1);
            destination
                .host_graph
                .ListenerReference(to, slot, Some(function.clone()));
            let listener = Rc::new(Listener::new(
                to,
                ListenerCallback::Traced(function.Downgrade()),
                slot,
                attribute,
                context,
                destination.callback_context.clone(),
                {
                    let weak = Rc::downgrade(&destination.native_store);
                    let weak: std::rc::Weak<dyn std::any::Any> = weak;
                    weak
                },
            ));
            let added = if attribute {
                destination_target.SetAttributeEventListener(&event_type, Some(listener));
                true
            } else {
                destination_target.AddEventListenerInternal(&event_type, Some(listener), &options)
            };
            if !added {
                destination.host_graph.ListenerReference(to, slot, None);
            }
        }
    }
}

/// A node of another Document arena an argument names.
pub(super) struct ForeignNode {
    port: Rc<CrossDocumentPort>,
    namespace: JavaScriptHostObjectNamespace,
    id: HostObjectId,
}

impl ForeignNode {
    pub(super) fn Resolve(
        value: &HostValue,
        document: &Rc<RefCell<DOM>>,
    ) -> Option<Result<Self, UnreachableDocument>> {
        if !webapi_bindings::native_reference::NamesNodeOfAnotherDocument(value) {
            return None;
        }
        let resolved = (|| -> Option<ForeignNode> {
            let namespace = webapi_bindings::native_reference::RetainedNamespace(value)?.Upgrade()?;
            let port = namespace
                .NativeDocumentOwner()?
                .downcast::<CrossDocumentPort>()
                .ok()?;
            if Rc::ptr_eq(&port.document, document) {
                return None;
            }
            let mut inner = value;
            while let HostValue::Retained(_, next) = inner {
                inner = next;
            }
            let HostValue::Object(object) = inner else {
                return None;
            };
            let id = object.id;
            port.document.try_borrow().ok()?.GetDocument().FindNodeById(id)?;
            Some(ForeignNode {
                port,
                namespace,
                id,
            })
        })();
        Some(resolved.ok_or(UnreachableDocument))
    }

    /// Element::GetDocument() for an observer in a different Window.
    /// Only the target lookup uses this store. Registration and callbacks
    /// stay with the creating Window (resize_observer.cc:31-41,69-97).
    pub(super) fn ObserverElement(self) -> webapi_dom::observers::ForeignObserverElement {
        webapi_dom::observers::ForeignObserverElement {
            owner: self.port.native_store.clone(),
            namespace: self.namespace.Downgrade(),
            wrapper: HostObjectRef { id: self.id },
        }
    }
}

/// A node argument of another Document whose Document cannot be reached
/// (its realm is gone or its bindings are mid-call).
pub(super) struct UnreachableDocument;

fn NotSupported(message: &str) -> HostResult {
    webapi_bindings::dom_exception::DOMExceptionRecord("NotSupportedError", message)
}

fn HierarchyRequest(message: &str) -> HostResult {
    webapi_bindings::dom_exception::DOMExceptionRecord("HierarchyRequestError", message)
}

fn NotFound(message: &str) -> HostResult {
    webapi_bindings::dom_exception::DOMExceptionRecord("NotFoundError", message)
}

fn Unreachable() -> HostResult {
    NotSupported("The node belongs to another document that can no longer be reached.")
}

/// Node::nodeName of a node, for Blink's hierarchy error messages.
fn NodeName(document: &dom::persistent_document::PersistentDocument, index: usize) -> String {
    match document.Node(index).Type() {
        DOMNodeType::kText => "#text".into(),
        DOMNodeType::kComment => "#comment".into(),
        DOMNodeType::kDocument => "#document".into(),
        DOMNodeType::kDocumentFragment => "#document-fragment".into(),
        _ => document.Node(index).Name().to_owned(),
    }
}

/// The adoption members and the arguments each moves.
fn AdoptedArguments(member: &str, count: usize) -> Option<Vec<usize>> {
    Some(match member {
        "adoptNode" | "appendChild" | "insertBefore" | "replaceChild" => vec![0],
        "insertAdjacentElement" => vec![1],
        "append" | "prepend" | "replaceChildren" | "before" | "after" | "replaceWith" => {
            (0..count).collect()
        }
        _ => return None,
    })
}

impl DOMJavaScriptBindings {
    /// The generated bootstrap's brand check (`__domHasInterface`) of a node
    /// of another Document: the interfaces it implements in its own arena
    /// (every node is an EventTarget). Without this the bootstrap's
    /// `idlInterfaceValue` rejects the node before any member sees it.
    pub(super) fn ForeignNodeImplements(foreign: &ForeignNode, interface: &str) -> bool {
        if interface == "EventTarget" {
            return true;
        }
        let Ok(owner) = foreign.port.document.try_borrow() else {
            return false;
        };
        let document = owner.GetDocument();
        document
            .FindNodeById(foreign.id)
            .is_some_and(|index| NodeImplements(interface, document, index))
    }

    /// The node of another Document `value` names, `None` when it names
    /// none (a wrapper of this Document, or no node).
    pub(super) fn ForeignNodeArgument(
        &self,
        value: &HostValue,
    ) -> Option<Result<ForeignNode, UnreachableDocument>> {
        ForeignNode::Resolve(value, &self.document)
    }

    /// A generated Node member called with a node of another Document: the
    /// read members answer Blink's cross-document result, the adoption
    /// members move the node (module comment). `None` leaves the call to
    /// the ordinary dispatch (Document::importNode reaches `call`, whose
    /// `CallImportNodeOfAnotherDocument` runs it inside the [CEReactions]
    /// scope of its scoped mutation).
    pub(super) fn PrepareCrossDocumentNodeMember(
        &self,
        call: &HostCall<'_>,
    ) -> Option<HostContinuation> {
        if call.operation != HostOperation::kCall {
            return None;
        }
        let binding = BindingMemberRef::Of(call)?;
        let [receiver_value, arguments @ ..] = call.arguments else {
            return None;
        };
        let foreign = arguments
            .iter()
            .find_map(|argument| self.ForeignNodeArgument(argument))?;
        let member = binding.HostMember();
        let receiver = match receiver_value {
            HostValue::Object(object) => object.id,
            other => self.LocalHostObject(other)?,
        };
        let index = self.node(receiver)?;
        let result = match member {
            // node.cc Node::contains: `this == node || node->IsDescendantOf
            // (this)`; IsDescendantOf compares GetTreeScope() first, which
            // differs for nodes of different Documents. Node::isSameNode:
            // `this == other_node`.
            "contains" | "isSameNode" => match foreign {
                Ok(_) => Self::value(HostValue::Boolean(false)),
                Err(UnreachableDocument) => Unreachable(),
            },
            // node.cc Node::isEqualNode: type, names, values, attributes and
            // children, wherever each node lives.
            "isEqualNode" => match foreign {
                Ok(foreign) => match foreign.port.document.try_borrow() {
                    Ok(other) => {
                        let other = other.GetDocument();
                        let equal = other.FindNodeById(foreign.id).is_some_and(|other_index| {
                            self.document
                                .borrow()
                                .GetDocument()
                                .IsEqualNode(index, other, other_index)
                        });
                        Self::value(HostValue::Boolean(equal))
                    }
                    Err(_) => Unreachable(),
                },
                Err(UnreachableDocument) => Unreachable(),
            },
            // node.cc Node::compareDocumentPosition: nodes without a common
            // root (here: of different Documents) are DISCONNECTED |
            // IMPLEMENTATION_SPECIFIC with `(this > other_node) ? PRECEDING
            // : FOLLOWING`, a consistent order by node address; Rechrom's
            // address is (arena, node id).
            "compareDocumentPosition" => match foreign {
                Ok(foreign) => match foreign.port.document.try_borrow() {
                    Ok(other) => {
                        let this_key = (self.document.borrow().GetDocument().ArenaId(), receiver);
                        let other_key = (other.GetDocument().ArenaId(), foreign.id);
                        let direction = if this_key > other_key {
                            DOCUMENT_POSITION_PRECEDING
                        } else {
                            DOCUMENT_POSITION_FOLLOWING
                        };
                        Self::value(HostValue::Number(f64::from(
                            DOCUMENT_POSITION_DISCONNECTED
                                | DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC
                                | direction,
                        )))
                    }
                    Err(_) => Unreachable(),
                },
                Err(UnreachableDocument) => Unreachable(),
            },
            // node.cc:744-769: nodes of different shadow-including roots
            // never move atomically.
            "moveBefore" => HierarchyRequest(
                "State-preserving atomic move cannot be performed on nodes participating in \
                 an invalid hierarchy.",
            ),
            _ => {
                return self.PrepareCrossDocumentAdoption(
                    member,
                    receiver_value,
                    receiver,
                    index,
                    arguments,
                )
            }
        };
        Some(Box::new(move |_| result))
    }

    /// The adoption members (module comment): the checks Blink runs before
    /// the node leaves its old parent, then a continuation that moves every
    /// node argument of another Document here (`AdoptForeignNode`) and
    /// runs the member with the moved nodes. `None` for a member that moves
    /// no node.
    fn PrepareCrossDocumentAdoption(
        &self,
        member: &str,
        receiver_value: &HostValue,
        receiver: HostObjectId,
        index: usize,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        let positions = AdoptedArguments(member, arguments.len())?;
        let mut adopted = Vec::new();
        for position in positions {
            let Some(argument) = arguments.get(position) else {
                continue;
            };
            match self.ForeignNodeArgument(argument) {
                Some(Ok(foreign)) => adopted.push((position, foreign)),
                Some(Err(UnreachableDocument)) => return Some(Box::new(|_| Unreachable())),
                None => {}
            }
        }
        // A reference child of another Document is never a child of this
        // node (container_node.cc CheckReferenceChildParent).
        if matches!(member, "insertBefore" | "replaceChild") {
            if let Some(Some(_)) = arguments.get(1).map(|value| self.ForeignNodeArgument(value)) {
                let message = if member == "insertBefore" {
                    "The node before which the new node is to be inserted is not a child of this \
                     node."
                } else {
                    "The node to be replaced is not a child of this node."
                };
                let result = NotFound(message);
                return Some(Box::new(move |_| result));
            }
        }
        if adopted.is_empty() {
            return None;
        }
        let (owner_document, early) = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            match self.CrossDocumentInsertionParent(document, member, index, arguments) {
                Err(result) => (0, Some(result)),
                Ok(None) => (0, Some(Self::value(if member == "insertAdjacentElement" {
                    HostValue::Null(Default::default())
                } else {
                    HostValue::default()
                }))),
                Ok(Some(parent)) => {
                    // One node inserted alone is checked before it leaves
                    // its parent; several are gathered first (Node::
                    // ConvertNodeUnionsIntoNodes), then checked by the
                    // insertion itself.
                    let single = matches!(
                        member,
                        "appendChild" | "insertBefore" | "replaceChild" | "insertAdjacentElement"
                    ) || arguments.len() == 1;
                    let check = if adopted.len() == 1 && single && member != "adoptNode" {
                        Self::EnsureCrossDocumentPreInsertionValidity(
                            document,
                            member,
                            parent,
                            arguments,
                            &adopted[0].1,
                        )
                    } else if member == "adoptNode" {
                        Self::EnsureAdoptable(&adopted[0].1)
                    } else {
                        Ok(())
                    };
                    match check {
                        Err(result) => (0, Some(result)),
                        // The Document the moved nodes join (the parent's
                        // node document; Document::adoptNode's receiver).
                        Ok(()) => (Self::NodeDocumentId(document, parent), None),
                    }
                }
            }
        };
        if let Some(result) = early {
            return Some(Box::new(move |_| result));
        }
        let Some(namespace) = self.object_namespace.Upgrade() else {
            return Some(Box::new(|_| Unreachable()));
        };
        let destination = self.cross_document.clone();
        let member = member.to_owned();
        let receiver_value = match receiver_value {
            HostValue::Object(_) => receiver_value.clone(),
            _ => HostValue::Object(HostObjectRef { id: receiver }),
        };
        let mut arguments = arguments.to_vec();
        Some(Box::new(move |runtime| {
            // Document::adoptNode adopts a DocumentFragment itself; an
            // insertion moves its children (CollectChildrenAndRemoveFrom
            // OldParent, Node::ConvertNodeUnionsIntoNodes).
            let whole_fragment = member == "adoptNode";
            for (position, foreign) in &adopted {
                match Self::AdoptForeignNode(
                    &destination,
                    &namespace,
                    owner_document,
                    foreign,
                    whole_fragment,
                    runtime,
                ) {
                    Ok(id) => arguments[*position] = HostValue::Object(HostObjectRef { id }),
                    Err(result) => return result,
                }
            }
            if member == "adoptNode" {
                return Self::value(arguments[0].clone());
            }
            // The insertion itself is this Document's own member, now
            // given local nodes.
            let function = runtime.GetProperty(&receiver_value, &member);
            if function.thrown.is_some() || function.exception.is_some() {
                return function;
            }
            runtime.CallValue(&function.value, &receiver_value, &arguments)
        }))
    }

    /// The parent the moved nodes are inserted into, `None` when the member
    /// inserts nothing (ChildNode::before / after / replaceWith of a node
    /// without a parent, node.cc:1044-1046; insertAdjacentElement's
    /// beforebegin / afterend of one, element.cc InsertAdjacent). For
    /// Document::adoptNode, the receiving Document.
    fn CrossDocumentInsertionParent(
        &self,
        document: &dom::persistent_document::PersistentDocument,
        member: &str,
        index: usize,
        arguments: &[HostValue],
    ) -> Result<Option<usize>, HostResult> {
        Ok(match member {
            "adoptNode" => {
                if document.Node(index).Type() != DOMNodeType::kDocument {
                    return Err(Self::type_error("Illegal invocation"));
                }
                Some(index)
            }
            "before" | "after" | "replaceWith" => document.Node(index).Parent(),
            "insertAdjacentElement" => {
                let position = match arguments.first() {
                    Some(HostValue::String(value)) => value.to_ascii_lowercase(),
                    Some(HostValue::String16(units)) => {
                        String::from_utf16_lossy(units).to_ascii_lowercase()
                    }
                    _ => String::new(),
                };
                match position.as_str() {
                    "beforebegin" | "afterend" => document.Node(index).Parent(),
                    "afterbegin" | "beforeend" => Some(index),
                    _ => {
                        return Err(webapi_bindings::dom_exception::DOMExceptionRecord(
                            "SyntaxError",
                            &format!(
                                "The value provided ('{position}') is not one of 'beforeBegin', \
                                 'afterBegin', 'beforeEnd', or 'afterEnd'."
                            ),
                        ))
                    }
                }
            }
            _ => Some(index),
        })
    }

    /// Document::adoptNode's checks (document.cc:1787-1807).
    fn EnsureAdoptable(foreign: &ForeignNode) -> Result<(), HostResult> {
        let Ok(owner) = foreign.port.document.try_borrow() else {
            return Err(Unreachable());
        };
        let source = owner.GetDocument();
        let Some(node) = source.FindNodeById(foreign.id) else {
            return Err(Unreachable());
        };
        if source.Node(node).Type() == DOMNodeType::kDocument {
            return Err(NotSupported(&format!(
                "The node provided is of type '{}', which may not be adopted.",
                NodeName(source, node)
            )));
        }
        if source.ShadowHost(node).is_some() {
            return Err(HierarchyRequest(
                "The node provided is a shadow root, which may not be adopted.",
            ));
        }
        Ok(())
    }

    /// ContainerNode::EnsurePreInsertionValidity (container_node.cc:244-330,
    /// Document::CanAcceptChild) of one node of another Document, before it
    /// leaves its old parent: the parent's type, the node's type for this
    /// parent and the reference child. Step 2 (the node is an ancestor of
    /// the parent) never holds across Documents.
    fn EnsureCrossDocumentPreInsertionValidity(
        document: &dom::persistent_document::PersistentDocument,
        member: &str,
        parent: usize,
        arguments: &[HostValue],
        foreign: &ForeignNode,
    ) -> Result<(), HostResult> {
        let parent_type = document.Node(parent).Type();
        if !matches!(
            parent_type,
            DOMNodeType::kDocument | DOMNodeType::kDocumentFragment | DOMNodeType::kElement
        ) {
            return Err(HierarchyRequest("This node type does not support this method."));
        }
        // Step 3: the reference child is a child of the parent.
        if matches!(member, "insertBefore" | "replaceChild") {
            let reference = match arguments.get(1) {
                Some(HostValue::Object(object)) => Some(object.id),
                _ => None,
            };
            let child_of_parent = reference.is_none_or(|id| {
                document
                    .FindNodeById(id)
                    .is_some_and(|child| document.Node(child).Parent() == Some(parent))
            });
            if !child_of_parent || (member == "replaceChild" && reference.is_none()) {
                return Err(NotFound(if member == "insertBefore" {
                    "The node before which the new node is to be inserted is not a child of this \
                     node."
                } else {
                    "The node to be replaced is not a child of this node."
                }));
            }
        }
        let Ok(owner) = foreign.port.document.try_borrow() else {
            return Err(Unreachable());
        };
        let source = owner.GetDocument();
        let Some(node) = source.FindNodeById(foreign.id) else {
            return Err(Unreachable());
        };
        let node_type = source.Node(node).Type();
        // insertAdjacentElement's `element` argument is an Element.
        if member == "insertAdjacentElement" && node_type != DOMNodeType::kElement {
            return Err(Self::type_error(
                "Failed to execute 'insertAdjacentElement' on 'Element': parameter 2 is not of \
                 type 'Element'.",
            ));
        }
        let parent_name = NodeName(document, parent);
        let not_allowed = |name: String| {
            HierarchyRequest(&format!(
                "Nodes of type '{name}' may not be inserted inside nodes of type '{parent_name}'."
            ))
        };
        // Steps 4-5: the node's type.
        match node_type {
            DOMNodeType::kDocument => return Err(not_allowed(NodeName(source, node))),
            DOMNodeType::kDocumentType if parent_type != DOMNodeType::kDocument => {
                return Err(not_allowed(NodeName(source, node)))
            }
            DOMNodeType::kText if parent_type == DOMNodeType::kDocument => {
                return Err(not_allowed(NodeName(source, node)))
            }
            _ => {}
        }
        // Step 6 (Document::CanAcceptChild): one element child of a
        // Document, and no text.
        if parent_type == DOMNodeType::kDocument {
            let replaced = match (member, arguments.get(1)) {
                ("replaceChild", Some(HostValue::Object(object))) => document.FindNodeById(object.id),
                _ => None,
            };
            let has_element = document.Node(parent).Children().iter().any(|&child| {
                Some(child) != replaced && document.Node(child).Type() == DOMNodeType::kElement
            });
            let new_elements = match node_type {
                DOMNodeType::kElement => 1,
                DOMNodeType::kDocumentFragment => {
                    if source
                        .Node(node)
                        .Children()
                        .iter()
                        .any(|&child| source.Node(child).Type() == DOMNodeType::kText)
                    {
                        return Err(not_allowed("#text".into()));
                    }
                    source
                        .Node(node)
                        .Children()
                        .iter()
                        .filter(|&&child| source.Node(child).Type() == DOMNodeType::kElement)
                        .count()
                }
                _ => 0,
            };
            if new_elements > 1 || (new_elements == 1 && has_element) {
                return Err(HierarchyRequest("Only one element on document allowed."));
            }
        }
        Ok(())
    }

    /// The id of the Document node `index` belongs to (Node::GetDocument):
    /// itself for a Document, else its owner Document of this arena.
    fn NodeDocumentId(
        document: &dom::persistent_document::PersistentDocument,
        index: usize,
    ) -> HostObjectId {
        if document.Node(index).Type() == DOMNodeType::kDocument {
            return document.Node(index).Id();
        }
        document
            .Node(index)
            .OwnerDocumentNode()
            .filter(|owner| owner.ArenaId() == document.ArenaId())
            .map_or_else(|| document.Node(document.Root()).Id(), |owner| owner.Id())
    }

    /// One node argument of another Document moved into this one
    /// (`owner_document`): a DocumentFragment's children when inserted
    /// (gathered under a new fragment of this Document, which the insertion
    /// then empties), the node itself otherwise. The moved node's id here.
    fn AdoptForeignNode(
        destination: &Rc<CrossDocumentPort>,
        namespace: &JavaScriptHostObjectNamespace,
        owner_document: HostObjectId,
        foreign: &ForeignNode,
        whole_fragment: bool,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<HostObjectId, HostResult> {
        let (node_type, parent, children) = {
            let Ok(owner) = foreign.port.document.try_borrow() else {
                return Err(Unreachable());
            };
            let source = owner.GetDocument();
            let Some(node) = source.FindNodeById(foreign.id) else {
                return Err(Unreachable());
            };
            (
                source.Node(node).Type(),
                source.Node(node).Parent().map(|parent| source.Node(parent).Id()),
                source
                    .Node(node)
                    .Children()
                    .iter()
                    .map(|&child| source.Node(child).Id())
                    .collect::<Vec<_>>(),
            )
        };
        if node_type != DOMNodeType::kDocumentFragment || whole_fragment {
            return Self::AdoptNodeOfAnotherDocument(
                destination,
                namespace,
                owner_document,
                &foreign.port,
                &foreign.namespace,
                foreign.id,
                parent,
                runtime,
            );
        }
        let fragment = destination.document.borrow().GetDocument().NextNodeId();
        destination
            .Emit(
                &DOMMutation {
                    mutation_type: DOMMutationType::kCreateFragment,
                    target_node_id: owner_document,
                    child_node_id: fragment,
                    ..Default::default()
                },
                runtime,
            )
            .map_err(|error| Self::type_error(error.message))?;
        for child in children {
            let moved = Self::AdoptNodeOfAnotherDocument(
                destination,
                namespace,
                owner_document,
                &foreign.port,
                &foreign.namespace,
                child,
                Some(foreign.id),
                runtime,
            )?;
            destination
                .Emit(
                    &DOMMutation {
                        mutation_type: DOMMutationType::kAppendChild,
                        target_node_id: fragment,
                        child_node_id: moved,
                        ..Default::default()
                    },
                    runtime,
                )
                .map_err(|error| Self::type_error(error.message))?;
        }
        Ok(fragment)
    }

    /// Steps 1-4 of the module comment for node `id` of `source` (child of
    /// `parent` there, if any).
    #[allow(clippy::too_many_arguments)]
    fn AdoptNodeOfAnotherDocument(
        destination: &Rc<CrossDocumentPort>,
        namespace: &JavaScriptHostObjectNamespace,
        owner_document: HostObjectId,
        source: &Rc<CrossDocumentPort>,
        source_namespace: &JavaScriptHostObjectNamespace,
        id: HostObjectId,
        parent: Option<HostObjectId>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<HostObjectId, HostResult> {
        const NOT_REMOVED: &str = "Unable to remove the specified node from the original parent.";
        // 1. The old parent's RemoveChild, in the node's own Document
        // (document.cc:1819-1822; container_node.cc:181-183).
        if let Some(parent) = parent {
            source
                .Emit(
                    &DOMMutation {
                        mutation_type: DOMMutationType::kRemoveChild,
                        target_node_id: parent,
                        child_node_id: id,
                        ..Default::default()
                    },
                    runtime,
                )
                .map_err(|_| NotFound(NOT_REMOVED))?;
        }
        // The removal can run script (blur / focusout listeners) that put
        // the node back (document.cc:1823-1834).
        let detached = source.document.try_borrow().is_ok_and(|owner| {
            let document = owner.GetDocument();
            document
                .FindNodeById(id)
                .is_some_and(|node| document.Node(node).Parent().is_none())
        });
        if !detached {
            return Err(NotFound(NOT_REMOVED));
        }
        // 2. TreeScopeAdopter::Execute into this arena.
        let adopted = destination.document.borrow().GetDocument().NextNodeId();
        destination
            .Emit(
                &DOMMutation {
                    mutation_type: DOMMutationType::kAdoptNode,
                    target_node_id: owner_document,
                    source_node_id: id,
                    child_node_id: adopted,
                    import_source: Some(DOMImportSource(source.document.clone())),
                    ..Default::default()
                },
                runtime,
            )
            .map_err(|error| Self::type_error(error.message))?;
        // 3-4. Every moved node keeps its wrapper and its listeners.
        let moved = {
            let (Ok(from), Ok(to)) = (source.document.try_borrow(), destination.document.try_borrow())
            else {
                return Ok(adopted);
            };
            let (from, to) = (from.GetDocument(), to.GetDocument());
            match (from.FindNodeById(id), to.FindNodeById(adopted)) {
                (Some(original), Some(moved)) => to.AdoptedNodeIds(from, original, moved),
                _ => Vec::new(),
            }
        };
        for (from, to) in moved {
            source_namespace.MoveWrapper(from, namespace, to);
            CrossDocumentPort::MoveEventListeners(source, destination, from, to);
        }
        Ok(adopted)
    }

    /// Document::importNode (document.cc) of a node of another Document:
    /// a `kImportNode` whose original is read in its own arena
    /// (`DOMImportSource`), emitted like this Document's own import (inside
    /// the scoped mutation's [CEReactions] scope when one is prepared).
    /// `None` when the call is not that import.
    pub(super) fn CallImportNodeOfAnotherDocument(
        &self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if member != "importNode" {
            return None;
        }
        let foreign = match self.ForeignNodeArgument(arguments.first()?)? {
            Ok(foreign) => foreign,
            Err(UnreachableDocument) => return Some(Unreachable()),
        };
        let child_node_id = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(receiver)?;
            if document.Node(index).Type() != DOMNodeType::kDocument {
                return None;
            }
            document.NextNodeId()
        };
        let deep = match webapi_dom::node_binding::ImportNodeDeep(
            arguments.get(1).unwrap_or(&HostValue::default()),
        ) {
            Ok(deep) => deep,
            Err(error) => return Some(error.IntoHostResult()),
        };
        {
            let Ok(owner) = foreign.port.document.try_borrow() else {
                return Some(Unreachable());
            };
            let original = owner.GetDocument();
            let index = original.FindNodeById(foreign.id)?;
            if original.Node(index).Type() == DOMNodeType::kDocument
                || original.ShadowHost(index).is_some()
            {
                return Some(NotSupported(
                    "The node provided is a document or a shadow root, which may not be imported.",
                ));
            }
        }
        self.EmitOwnedMutation(DOMMutation {
            mutation_type: DOMMutationType::kImportNode,
            target_node_id: receiver,
            source_node_id: foreign.id,
            import_source: Some(DOMImportSource(foreign.port.document.clone())),
            child_node_id,
            bool_value: deep,
            ..Default::default()
        });
        Some(Self::value(HostValue::Object(HostObjectRef { id: child_node_id })))
    }
}
