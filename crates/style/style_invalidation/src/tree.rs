// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Live tree-scope and flat-tree operations shared by Style passes.
use dom::{persistent_document::DOMNodeType, Document};
use std::collections::HashSet;

pub use crate::element::{
    FirstElementChild, HasComputedStyle, IsElementNode, NextElementSibling, ParentOrShadowHostNode,
};

// cpp: ElementTraversal and TreeScope traversal. Historical arena entries
// have no role in active selector invalidation. Each connected shadow scope is
// entered once through its existing DOM owner, including hidden DOM elements.
pub fn ConnectedElements(document: &Document) -> impl Iterator<Item = usize> + '_ {
    let mut stack = document.ActiveTreeScopes();
    stack.reverse();
    std::iter::from_fn(move || loop {
        let index = stack.pop()?;
        let node = document.Node(index);
        stack.extend(node.Children().iter().rev().copied());
        if node.Type() == DOMNodeType::kElement {
            return Some(index);
        }
    })
}

pub fn ConnectedElement(document: &Document, index: usize) -> bool {
    if index >= document.NodeCount() || document.Node(index).Type() != DOMNodeType::kElement {
        return false;
    }
    document.IsConnectedToDocument(index)
}

// cpp: flat_tree_traversal.cc:104-123,161-191. DOM owns both named and manual
// assignment; Style consumes only the active, ordered assigned-node view.
pub fn AssignedNodesForSlot(document: &Document, slot: usize) -> Vec<usize> {
    document.AssignedNodes(slot)
}

pub fn FlatTreeStyleParentElement(document: &Document, index: usize) -> Option<usize> {
    let parent = document.Node(index).Parent()?;
    if document.Node(parent).Type() == DOMNodeType::kElement {
        if document.ShadowRoot(parent).is_some() {
            return document.AssignedSlot(index);
        }
        if document.IsSlotSupportingAssignment(parent)
            && !AssignedNodesForSlot(document, parent).is_empty()
        {
            return None;
        }
        return Some(parent);
    }
    document.ShadowHost(parent)
}

pub fn AddSubtree(document: &Document, root: usize, targets: &mut HashSet<usize>) {
    let mut stack = vec![root];
    while let Some(index) = stack.pop() {
        let node = document.Node(index);
        if node.Type() == DOMNodeType::kElement {
            targets.insert(index);
        }
        stack.extend_from_slice(node.Children());
        if let Some(shadow_root) = document.ShadowRoot(index) {
            stack.push(shadow_root);
        }
    }
}
