// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! ContainerNode removal transactions across the shared canonical arena borrow.
//! Source: container_node.cc:995-1032,1105-1155,1408-1423. Source class
//! callbacks finish synchronously before the unlink commit, with no DOM borrow
//! across native event-target/task/platform entry. Page does no tree traversal.
use crate::{
    dom_mutation::{DOMMutation, DOMMutationError, DOMMutationType, ValidateDOMMutation},
    node_removal_observer::MutationFocusTurn,
    persistent_document::{DOMNodeType, PersistentDocument},
    DOM,
};
use std::{cell::RefCell, rc::Rc};

/// Same source algorithms support an exclusively borrowed parser arena and
/// the script-visible shared arena; only the primitive borrow boundary differs.
pub(crate) trait TreeMutation {
    fn Read<R>(&self, read: impl FnOnce(&PersistentDocument) -> R) -> R;
    fn Write<R>(&mut self, write: impl FnOnce(&mut PersistentDocument) -> R) -> R;
    /// Document::RemoveFocusedElementOfSubtree, with no document borrow held.
    fn RemoveFocusedElementOfSubtree(&mut self, node: usize, among_children_only: bool);
    /// ContainerNode::RemoveChild (container_node.cc:968-1032): the focus
    /// step, then the parent re-check, then the removal. False when blur or
    /// focusout listeners moved `node` out of its parent (the source's
    /// NotFoundError, container_node.cc:984-993); nothing was removed then.
    fn RemoveNode(&mut self, node: usize) -> bool {
        let Some(parent) = self.Read(|d| d.Node(node).Parent()) else {
            return true;
        };
        self.RemoveFocusedElementOfSubtree(node, false);
        if self.Read(|d| d.Node(node).Parent()) != Some(parent) {
            return false;
        }
        self.DetachChild(node);
        true
    }
    /// The removal of one child after its focus step: RemoveChild from
    /// WillRemoveChild on, and each child of RemoveChildren, whose focus step
    /// ran once for the container (container_node.cc:1105-1125).
    fn DetachChild(&mut self, node: usize);
}
impl TreeMutation for PersistentDocument {
    fn Read<R>(&self, read: impl FnOnce(&PersistentDocument) -> R) -> R {
        read(self)
    }
    fn Write<R>(&mut self, write: impl FnOnce(&mut PersistentDocument) -> R) -> R {
        write(self)
    }
    // An exclusively borrowed arena (the parser's) has no frame whose focus
    // listeners could run during the borrow.
    fn RemoveFocusedElementOfSubtree(&mut self, _node: usize, _among_children_only: bool) {}
    fn DetachChild(&mut self, node: usize) {
        self.Remove(node);
    }
}
/// The script-visible shared arena, with the turn that applies the mutation
/// (`MutationFocusTurn`) when its caller has one.
pub(crate) struct SharedTree<'a, 't>(
    pub &'a Rc<RefCell<DOM>>,
    pub Option<&'t mut (dyn MutationFocusTurn + 't)>,
);
impl TreeMutation for SharedTree<'_, '_> {
    fn Read<R>(&self, read: impl FnOnce(&PersistentDocument) -> R) -> R {
        read(self.0.borrow().GetDocument())
    }
    fn Write<R>(&mut self, write: impl FnOnce(&mut PersistentDocument) -> R) -> R {
        write(self.0.borrow_mut().GetDocumentMut())
    }
    // Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822) belongs
    // to the frame's focus owner; the document hands it the node with no
    // borrow held, so blur/focusout listeners can reenter the tree. Only a
    // Document observed by a frame has a focus owner. The step runs in the
    // caller's turn when the mutation carries one (blur and focusout reach
    // the turn's JavaScript listeners, nested in removeChild() as in Blink);
    // otherwise the frame's observer runs it outside any script turn.
    fn RemoveFocusedElementOfSubtree(&mut self, node: usize, among_children_only: bool) {
        let (observer, id) = self.Read(|d| (d.NodeRemovalObserver(), d.Node(node).Id()));
        let Some(observer) = observer else {
            return;
        };
        match self.1.as_deref_mut() {
            Some(turn) => turn.RemoveFocusedElementOfSubtree(id, among_children_only),
            None => observer.RemoveFocusedElementOfSubtree(id, among_children_only),
        }
    }
    fn DetachChild(&mut self, node: usize) {
        let preparation = self.Read(|d| {
            let parent = d.Node(node).Parent()?;
            Some((
                d.RootHandle(),
                parent,
                d.RemovalDescendants(node),
                d.AttributeLifecycle().clone(),
                d.TrackChildRemoval(node),
            ))
        });
        let Some((document, parent, descendants, lifecycle, _removal)) = preparation else {
            return;
        };
        // This is the removal walk's existing source identity list, also used
        // by the commit. It is not another tree model or a document-wide scan.
        for &element in &descendants {
            let id = self.Read(|d| {
                assert_eq!(
                    d.RootHandle(),
                    document,
                    "removal keeps the same document arena"
                );
                d.Node(element).Id()
            });
            lifecycle.WillRemove(id);
        }
        self.Write(|d| {
            assert_eq!(
                d.RootHandle(),
                document,
                "removal keeps the same document arena"
            );
            d.RemoveWithDescendants(node, parent, descendants);
        });
    }
}

/// The canonical mutation entry used by DocumentEngine. Fragment parsing only
/// allocates the fragment; replacement/removal uses this same transaction.
/// `turn` is the caller's script turn, lent for this one mutation
/// (`MutationFocusTurn`) and never retained.
pub fn ApplyMutation(
    owner: &Rc<RefCell<DOM>>,
    mutation: &DOMMutation,
    parse_fragment: impl FnOnce(
        &mut PersistentDocument,
        &DOMMutation,
    ) -> Result<(usize, usize), DOMMutationError>,
    turn: Option<&mut dyn MutationFocusTurn>,
) -> Result<(), DOMMutationError> {
    let mut tree = SharedTree(owner, turn);
    tree.Read(|d| ValidateDOMMutation(d, mutation, true))?;
    let target = tree.Read(|d| {
        d.FindNodeById(mutation.target_node_id)
            .expect("validated target")
    });
    match mutation.mutation_type {
        DOMMutationType::kSetPopoverOpen => {
            let lifecycle = tree.Read(|d| d.AttributeLifecycle().clone());
            lifecycle.SetPopoverOpen(
                mutation.target_node_id,
                mutation.bool_value,
                (mutation.source_node_id != 0).then_some(mutation.source_node_id),
            )?;
        }
        DOMMutationType::kSetDialogModal => {
            let lifecycle = tree.Read(|d| d.AttributeLifecycle().clone());
            lifecycle.SetDialogModal(
                mutation.target_node_id,
                mutation.bool_value,
                mutation.utf16_value.as_deref(),
            )?;
        }
        DOMMutationType::kRemoveChild => {
            let child = tree.Read(|d| d.FindNodeById(mutation.child_node_id).unwrap());
            if !tree.RemoveNode(child) {
                return Err(MovedByFocusListener());
            }
        }
        DOMMutationType::kAppendChild | DOMMutationType::kInsertBefore => {
            let (children, before) = tree.Read(|d| {
                let child = d.FindNodeById(mutation.child_node_id).unwrap();
                (
                    if d.Node(child).Type() == DOMNodeType::kDocumentFragment {
                        d.Node(child).Children().to_vec()
                    } else {
                        vec![child]
                    },
                    d.FindNodeById(mutation.before_node_id),
                )
            });
            for child in children {
                if Some(child) == before {
                    continue;
                }
                // CollectChildrenAndRemoveFromOldParent (container_node.cc:
                // 168-184): node.remove() is the old parent's RemoveChild.
                if !tree.RemoveNode(child) {
                    return Err(MovedByFocusListener());
                }
                tree.Write(|d| {
                    if let Some(before) = before {
                        d.InsertBefore(target, child, before);
                    } else {
                        d.AppendChild(target, child);
                    }
                });
            }
        }
        DOMMutationType::kSetTextContent => {
            // ContainerNode::RemoveChildren (container_node.cc:1105-1125):
            // one focus step for the container, children only.
            tree.RemoveFocusedElementOfSubtree(target, true);
            let children = tree.Read(|d| {
                if matches!(
                    d.Node(target).Type(),
                    DOMNodeType::kElement | DOMNodeType::kDocumentFragment
                ) {
                    d.Node(target).Children().to_vec()
                } else {
                    Vec::new()
                }
            });
            for child in children {
                tree.DetachChild(child);
            }
            tree.Write(|d| d.ApplyTextContentMutation(target, mutation));
        }
        DOMMutationType::kSetInnerHTML => {
            let (target, fragment) = tree.Write(|d| parse_fragment(d, mutation))?;
            // ReplaceChildrenWithFragment → ContainerNode::RemoveChildren
            // (container_node.cc:1105-1125): one focus step, children only.
            tree.RemoveFocusedElementOfSubtree(target, true);
            loop {
                let child = tree.Read(|d| d.Node(target).Children().last().copied());
                let Some(child) = child else {
                    break;
                };
                tree.DetachChild(child);
            }
            // The parser fragment is disconnected. Its ordinary source
            // insertion performs no connected removal lifecycle.
            tree.Write(|d| d.TakeAllChildren(fragment, target));
        }
        DOMMutationType::kReplaceChild => ReplaceChild(&mut tree, target, mutation)?,
        DOMMutationType::kSetOuterHTML => {
            // Element::setOuterHTML (element.cc): parse with the parent as
            // context, then ReplaceChild(fragment, this).
            let Some(parent) = tree.Read(|d| d.Node(target).Parent()) else {
                return Ok(());
            };
            let parse = DOMMutation {
                mutation_type: DOMMutationType::kSetInnerHTML,
                target_node_id: tree.Read(|d| d.Node(parent).Id()),
                value: mutation.value.clone(),
                utf16_value: mutation.utf16_value.clone(),
                ..Default::default()
            };
            let (_, fragment) = tree.Write(|d| parse_fragment(d, &parse))?;
            let nodes = tree.Read(|d| d.Node(fragment).Children().to_vec());
            // The parser fragment is disconnected: moving its children out
            // runs no connected removal lifecycle.
            tree.Write(|d| {
                for node in nodes {
                    d.Remove(node);
                    d.InsertBefore(parent, node, target);
                }
            });
            if !tree.RemoveNode(target) {
                return Err(MovedByFocusListener());
            }
        }
        DOMMutationType::kDeleteRangeContents => {
            crate::range::DeleteContents(&mut tree, mutation.range.as_ref().unwrap())?;
        }
        DOMMutationType::kInsertRangeNode => {
            crate::range::InsertNode(
                &mut tree,
                mutation.range.as_ref().unwrap(),
                mutation.child_node_id,
            )?;
        }
        _ => tree.Write(|d| {
            crate::dom_mutation::TryApplyDOMMutations(d, std::slice::from_ref(mutation))
        })?,
    }
    Ok(())
}
/// ContainerNode::ReplaceChild (container_node.cc, DOM "replace a child"):
/// the reference child is the old child's next sibling (skipping the new
/// node), the old child is removed, then the new node (or a fragment's
/// children) is inserted before the reference.
pub(crate) fn ReplaceChild<T: TreeMutation>(
    tree: &mut T,
    target: usize,
    mutation: &DOMMutation,
) -> Result<(), DOMMutationError> {
    let (node, old) = tree.Read(|d| {
        (
            d.FindNodeById(mutation.child_node_id).unwrap(),
            d.FindNodeById(mutation.before_node_id).unwrap(),
        )
    });
    if node == old {
        return Ok(());
    }
    let sibling = |d: &PersistentDocument, n: usize| {
        let parent = d.Node(n).Parent()?;
        let children = d.Node(parent).Children();
        let index = children.iter().position(|&c| c == n)?;
        children.get(index + 1).copied()
    };
    let mut reference = tree.Read(|d| sibling(d, old));
    if reference == Some(node) {
        reference = tree.Read(|d| sibling(d, node));
    }
    let nodes = tree.Read(|d| {
        if d.Node(node).Type() == DOMNodeType::kDocumentFragment {
            d.Node(node).Children().to_vec()
        } else {
            vec![node]
        }
    });
    if !tree.RemoveNode(old) {
        return Err(MovedByFocusListener());
    }
    for child in nodes {
        if !tree.RemoveNode(child) {
            return Err(MovedByFocusListener());
        }
        tree.Write(|d| match reference.filter(|&r| d.Node(r).Parent() == Some(target)) {
            Some(reference) => d.InsertBefore(target, child, reference),
            None => d.AppendChild(target, child),
        });
    }
    Ok(())
}

/// ContainerNode::RemoveChild's NotFoundError after the focus step
/// (container_node.cc:984-993).
fn MovedByFocusListener() -> DOMMutationError {
    crate::error::DOMException {
        kind: crate::error::DOMExceptionKind::NotFoundError,
        message: "The node to be removed is no longer a child of this node. Perhaps it was \
                  moved in a 'blur' event handler?",
    }
}
impl PersistentDocument {
    fn ApplyTextContentMutation(&mut self, target: usize, mutation: &DOMMutation) {
        if let Some(units) = &mutation.utf16_value {
            self.SetTextContentUTF16(target, units);
        } else {
            self.SetTextContent(target, mutation.value.clone());
        }
    }
}
