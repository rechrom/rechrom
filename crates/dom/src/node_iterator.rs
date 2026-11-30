//! NodeIterator's live reference and candidate pointers, owned by the
//! Document like Range's boundaries: Document::AttachNodeIterator registers
//! the iterator weakly and Document::NodeWillBeRemoved runs
//! NodeIterator::NodeWillBeRemoved on each before the removal changes the
//! tree. The script-facing iterator (webapi_dom `traversal`) keeps only this
//! handle; the filter callback runs between steps with no Document borrow.
//!
//! Chromium 6c1d401fcca5: core/dom/node_iterator.cc:36-75,125-200;
//! core/dom/document.cc AttachNodeIterator / NodeWillBeRemoved;
//! core/dom/node_traversal.h Next / Previous / NextSkippingChildren.
#![allow(non_snake_case)]

use crate::persistent_document::{DOMOwnerHandle, PersistentDocument};
use std::cell::RefCell;
use std::rc::Rc;

/// NodeIterator::NodePointer (node_iterator.h): a node and whether the
/// pointer is before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NodePointer {
    node: Option<usize>,
    is_pointer_before_node: bool,
}

#[derive(Debug)]
pub(crate) struct NodeIteratorData {
    root: usize,
    reference: NodePointer,
    candidate: NodePointer,
}

/// A live NodeIterator registered with its Document. Clones name the same
/// iterator; dropping the last handle detaches it (Blink's weak
/// node_iterators_ set).
#[derive(Clone, Debug)]
pub struct DOMNodeIteratorHandle {
    document: DOMOwnerHandle,
    data: Rc<RefCell<NodeIteratorData>>,
}

impl PartialEq for DOMNodeIteratorHandle {
    fn eq(&self, other: &Self) -> bool {
        self.document == other.document && Rc::ptr_eq(&self.data, &other.data)
    }
}

impl Eq for DOMNodeIteratorHandle {}

impl PersistentDocument {
    // node_traversal.h NodeTraversal::Next(node, stay_within).
    pub fn NodeTraversalNext(&self, node: usize, stay_within: usize) -> Option<usize> {
        if let Some(&first) = self.Node(node).Children().first() {
            return Some(first);
        }
        self.NodeTraversalNextSkippingChildren(node, stay_within)
    }

    // node_traversal.h NodeTraversal::NextSkippingChildren(node, stay_within).
    pub fn NodeTraversalNextSkippingChildren(&self, node: usize, stay_within: usize) -> Option<usize> {
        if node == stay_within {
            return None;
        }
        if let Some(next) = self.Node(node).NextSibling() {
            return Some(next);
        }
        let mut current = node;
        while let Some(parent) = self.Node(current).Parent() {
            if parent == stay_within {
                return None;
            }
            if let Some(next) = self.Node(parent).NextSibling() {
                return Some(next);
            }
            current = parent;
        }
        None
    }

    // node_traversal.h NodeTraversal::Previous(node, stay_within): the
    // previous sibling's deepest last child, else the parent.
    pub fn NodeTraversalPrevious(&self, node: usize, stay_within: usize) -> Option<usize> {
        if node == stay_within {
            return None;
        }
        if let Some(mut previous) = self.Node(node).PreviousSibling() {
            while let Some(&last) = self.Node(previous).Children().last() {
                previous = last;
            }
            return Some(previous);
        }
        self.Node(node).Parent()
    }

    // Node::IsDescendantOf (strict).
    fn NodeIsDescendantOf(&self, node: usize, ancestor: usize) -> bool {
        let mut current = self.Node(node).Parent();
        while let Some(parent) = current {
            if parent == ancestor {
                return true;
            }
            current = self.Node(parent).Parent();
        }
        false
    }

    /// NodeIterator::NodeIterator + Document::AttachNodeIterator
    /// (node_iterator.cc:66-75): the reference pointer starts before root.
    pub fn CreateNodeIterator(&mut self, root: usize) -> DOMNodeIteratorHandle {
        let data = Rc::new(RefCell::new(NodeIteratorData {
            root,
            reference: NodePointer {
                node: Some(root),
                is_pointer_before_node: true,
            },
            candidate: NodePointer::default(),
        }));
        self.node_iterators.retain(|iterator| iterator.strong_count() != 0);
        self.node_iterators.push(Rc::downgrade(&data));
        DOMNodeIteratorHandle {
            document: self.RootHandle(),
            data,
        }
    }

    /// NodeIterator::referenceNode / pointerBeforeReferenceNode.
    pub fn NodeIteratorReference(&self, iterator: &DOMNodeIteratorHandle) -> Option<(u64, bool)> {
        if iterator.document != self.RootHandle() {
            return None;
        }
        let data = iterator.data.borrow();
        let node = data.reference.node?;
        Some((self.Node(node).Id(), data.reference.is_pointer_before_node))
    }

    /// nextNode / previousNode step 1: candidate_node_ = reference_node_.
    pub fn NodeIteratorBeginCandidate(&self, iterator: &DOMNodeIteratorHandle) {
        let mut data = iterator.data.borrow_mut();
        data.candidate = data.reference;
    }

    /// NodePointer::MoveToNext / MoveToPrevious on the candidate
    /// (node_iterator.cc:44-64): the candidate node after the move, `None`
    /// when the traversal left root.
    pub fn NodeIteratorMoveCandidate(
        &self,
        iterator: &DOMNodeIteratorHandle,
        forward: bool,
    ) -> Option<u64> {
        if iterator.document != self.RootHandle() {
            return None;
        }
        let mut data = iterator.data.borrow_mut();
        let root = data.root;
        let candidate = &mut data.candidate;
        let node = candidate.node?;
        if forward {
            if candidate.is_pointer_before_node {
                candidate.is_pointer_before_node = false;
            } else {
                candidate.node = self.NodeTraversalNext(node, root);
            }
        } else if !candidate.is_pointer_before_node {
            candidate.is_pointer_before_node = true;
        } else {
            candidate.node = self.NodeTraversalPrevious(node, root);
        }
        candidate.node.map(|node| self.Node(node).Id())
    }

    /// The accepted candidate becomes the reference (reference_node_ =
    /// candidate_node_); the candidate is cleared either way.
    pub fn NodeIteratorFinishCandidate(&self, iterator: &DOMNodeIteratorHandle, accepted: bool) {
        let mut data = iterator.data.borrow_mut();
        if accepted {
            data.reference = data.candidate;
        }
        data.candidate = NodePointer::default();
    }

    // Document::NodeWillBeRemoved -> NodeIterator::NodeWillBeRemoved
    // (node_iterator.cc:129-132), before the canonical parent links change.
    pub(crate) fn NodeIteratorNodeWillBeRemoved(&self, removed: usize) {
        if self.node_iterators.is_empty() {
            return;
        }
        for iterator in self.node_iterators.iter().filter_map(|i| i.upgrade()) {
            let mut data = iterator.borrow_mut();
            let root = data.root;
            let NodeIteratorData {
                candidate,
                reference,
                ..
            } = &mut *data;
            self.UpdateNodeIteratorForNodeRemoval(root, removed, candidate);
            self.UpdateNodeIteratorForNodeRemoval(root, removed, reference);
        }
    }

    // NodeIterator::UpdateForNodeRemoval (node_iterator.cc:134-200).
    fn UpdateNodeIteratorForNodeRemoval(
        &self,
        root: usize,
        removed: usize,
        reference: &mut NodePointer,
    ) {
        if !self.NodeIsDescendantOf(removed, root) {
            return;
        }
        let will_remove_reference_node = reference.node == Some(removed);
        let will_remove_reference_node_ancestor = reference
            .node
            .is_some_and(|node| self.NodeIsDescendantOf(node, removed));
        if !will_remove_reference_node && !will_remove_reference_node_ancestor {
            return;
        }
        if reference.is_pointer_before_node {
            let mut node = self.NodeTraversalNext(removed, root);
            if node.is_some() {
                // Move out from under the node being removed if the new
                // reference node is a descendant of the node being removed.
                while let Some(n) = node.filter(|&n| self.NodeIsDescendantOf(n, removed)) {
                    node = self.NodeTraversalNext(n, root);
                }
                if node.is_some() {
                    reference.node = node;
                }
            } else {
                node = self.NodeTraversalPrevious(removed, root);
                if node.is_some() {
                    if will_remove_reference_node_ancestor {
                        while let Some(n) = node.filter(|&n| self.NodeIsDescendantOf(n, removed)) {
                            node = self.NodeTraversalPrevious(n, root);
                        }
                    }
                    if node.is_some() {
                        // Removing last node: move the pointer after the
                        // node preceding the new reference node.
                        reference.node = node;
                        reference.is_pointer_before_node = false;
                    }
                }
            }
        } else {
            let mut node = self.NodeTraversalPrevious(removed, root);
            if node.is_some() {
                if will_remove_reference_node_ancestor {
                    while let Some(n) = node.filter(|&n| self.NodeIsDescendantOf(n, removed)) {
                        node = self.NodeTraversalPrevious(n, root);
                    }
                }
                if node.is_some() {
                    reference.node = node;
                }
            } else {
                // node_iterator.cc:187-196 (Blink's FIXME branch, kept as is:
                // it walks Previous after a Next).
                node = self.NodeTraversalNext(removed, root);
                if will_remove_reference_node_ancestor {
                    while let Some(n) = node.filter(|&n| self.NodeIsDescendantOf(n, removed)) {
                        node = self.NodeTraversalPrevious(n, root);
                    }
                }
                if node.is_some() {
                    reference.node = node;
                }
            }
        }
    }
}
