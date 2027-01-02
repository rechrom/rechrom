// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Live tree-scope and flat-tree operations shared by Style passes.
use style_contracts::style_document::StyleNodeState;
use style_contracts::style_document::StyleRelation;
use style_contracts::{values::DOMNodeType, style_document::StyleDocument};
use std::collections::HashSet;

pub use crate::element::{
    FirstElementChild, HasComputedStyle, IsElementNode, NextElementSibling, ParentOrShadowHostNode,
};

// cpp: ElementTraversal and TreeScope traversal. Historical arena entries
// have no role in active selector invalidation. Each connected shadow scope is
// entered once through its existing DOM owner, including hidden DOM elements.
pub fn ConnectedElements(document: &StyleDocument) -> impl Iterator<Item = usize> + '_ {
    let mut stack = document.Traverse(document.Root(), StyleRelation::ActiveTreeScopes).IntoVec();
    stack.reverse();
    std::iter::from_fn(move || loop {
        let index = stack.pop()?;
        let node = document.Query(index).node;
        stack.extend(document.Traverse(index, StyleRelation::Children).AsSlice().iter().rev().copied());
        if node.Type() == DOMNodeType::kElement {
            return Some(index);
        }
    })
}

pub fn ConnectedElement(document: &StyleDocument, index: usize) -> bool {
    if index >= document.Query(document.Root()).DocumentInfo().node_count {
        return false;
    }
    let view = document.Query(index);
    view.node.Type() == DOMNodeType::kElement && view.Has(StyleNodeState::Connected)
}

// cpp: flat_tree_traversal.cc:104-123,161-191. DOM owns both named and manual
// assignment; Style consumes only the active, ordered assigned-node view.
pub fn FlatTreeStyleParentElement(document: &StyleDocument, index: usize) -> Option<usize> {
    document.FlatTreeParentElement(index)
}

pub fn AddSubtree(document: &StyleDocument, root: usize, targets: &mut HashSet<usize>) {
    targets.extend(style_contracts::style_state::StyleSubtree::new(document, root));
}
