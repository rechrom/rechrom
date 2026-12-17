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
//! interface-typed conversion throws for it). The members below implement
//! Blink's algorithm over the other arena, lent read-only:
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
//!
//! Adoption (ContainerNode::InsertBefore / AppendChild / ReplaceChild and
//! the ParentNode / ChildNode insertions -> Document::AdoptIfNeeded ->
//! TreeScopeAdopter::MoveTreeToNewScope, and Document::adoptNode) moves the
//! subtree into this Document. That needs the DOM to move node payload and
//! side tables between arenas, renumber the moved nodes, rebind each moved
//! node's wrapper (its JS object, owned by the other realm's namespace) to
//! the new id in this namespace, and transfer listeners, Range / selection
//! endpoints and the observers' registrations; none of which the arenas
//! support yet, so these members throw NotSupportedError instead of acting
//! on the wrong node.
use super::*;
use webapi_bindings::binding_member::BindingMemberRef;
use webapi_dom::node_binding::{
    DOCUMENT_POSITION_DISCONNECTED, DOCUMENT_POSITION_FOLLOWING,
    DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC, DOCUMENT_POSITION_PRECEDING,
};

/// A node of another Document arena an argument names.
pub(super) struct ForeignNode {
    document: Rc<RefCell<DOM>>,
    id: HostObjectId,
}

/// A node argument of another Document whose Document cannot be reached
/// (its realm is gone or its bindings are mid-call).
pub(super) struct UnreachableDocument;

fn NotSupported(message: &str) -> HostResult {
    webapi_bindings::dom_exception::DOMExceptionRecord("NotSupportedError", message)
}

fn Unreachable() -> HostResult {
    NotSupported("The node belongs to another document that can no longer be reached.")
}

impl DOMJavaScriptBindings {
    /// The node of another Document `value` names, `None` when it names
    /// none (a wrapper of this Document, or no node).
    pub(super) fn ForeignNodeArgument(
        &self,
        value: &HostValue,
    ) -> Option<Result<ForeignNode, UnreachableDocument>> {
        if !webapi_bindings::native_reference::NamesNodeOfAnotherDocument(value) {
            return None;
        }
        let resolved = (|| -> Option<ForeignNode> {
            let namespace = webapi_bindings::native_reference::RetainedNamespace(value)?.Upgrade()?;
            let document = namespace
                .NativeDocumentOwner()?
                .downcast::<RefCell<DOM>>()
                .ok()?;
            if Rc::ptr_eq(&document, &self.document) {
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
            document.try_borrow().ok()?.GetDocument().FindNodeById(id)?;
            Some(ForeignNode { document, id })
        })();
        Some(resolved.ok_or(UnreachableDocument))
    }

    /// A generated Node member called with a node of another Document: the
    /// read members answer Blink's cross-document result, the adoption
    /// members throw (module comment). `None` leaves the call to the
    /// ordinary dispatch (Document::importNode reaches `call`, whose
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
        let [receiver, arguments @ ..] = call.arguments else {
            return None;
        };
        let foreign = arguments
            .iter()
            .find_map(|argument| self.ForeignNodeArgument(argument))?;
        let member = binding.HostMember();
        let receiver = match receiver {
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
                Ok(foreign) => match foreign.document.try_borrow() {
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
                Ok(foreign) => match foreign.document.try_borrow() {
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
            // ContainerNode::InsertBefore / AppendChild / ReplaceChild and
            // the ParentNode / ChildNode insertions adopt the node
            // (Document::AdoptIfNeeded -> TreeScopeAdopter); Element::
            // insertAdjacentElement inserts it the same way; Document::
            // adoptNode moves it. Cross-arena adoption is not implemented.
            "appendChild" | "insertBefore" | "replaceChild" | "append" | "prepend"
            | "replaceChildren" | "before" | "after" | "replaceWith"
            | "insertAdjacentElement" | "adoptNode" | "moveBefore" => NotSupported(
                "Moving a node of another document (a same-origin frame's) into this \
                 document is not supported yet; use importNode to copy it.",
            ),
            _ => return None,
        };
        Some(Box::new(move |_| result))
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
            let Ok(owner) = foreign.document.try_borrow() else {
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
            import_source: Some(dom::dom_mutation::DOMImportSource(foreign.document)),
            child_node_id,
            bool_value: deep,
            ..Default::default()
        });
        Some(Self::value(HostValue::Object(HostObjectRef { id: child_node_id })))
    }
}
