// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink 6c1d401fcca5e1b0030563a90c2f2bba168e0c15, node.cc:1568-1616,
//! style_traversal_root.cc:12-57, style_recalc_root.cc:15-35.
use style_contracts::style_document::{DirtyType, IStyleDocument, StyleRelation};
use std::collections::HashSet;

/// One root per pass. Keep the existing invalidation targets only for
/// rollback on an interrupted pass. Traversal reads bits on the nodes.
pub struct StyleRecalcRoot {
    root: Option<usize>,
    common: bool,
    pub marked: usize,
    targets: HashSet<usize>,
}

fn parent(document: &dyn IStyleDocument, node: usize) -> Option<usize> {
    // Active distribution goes through the slot. Unassigned light children
    // and inactive fallback still need a carrier for clearing retained style.
    if let Some(slot) = document.Traverse(node, StyleRelation::AssignedSlot).First() {
        return Some(slot);
    }
    let parent = document.Traverse(node, StyleRelation::Parent).First()?;
    if document.Query(parent).node.Type() == style_contracts::values::DOMNodeType::kElement {
        return Some(parent);
    }
    document.Traverse(parent, StyleRelation::ShadowHost).First()
}

impl StyleRecalcRoot {
    pub fn new(document: &dyn IStyleDocument, targets: HashSet<usize>) -> Self {
        let mut result = Self {
            root: None,
            common: false,
            marked: 0,
            targets: HashSet::new(),
        };
        for &index in &targets {
            result.Mark(document, index);
        }
        result.targets = targets;
        result
    }

    fn Mark(&mut self, document: &dyn IStyleDocument, index: usize) {
        let node = document.DirtyFlags(index);
        let above_root = node.ChildNeedsStyleRecalc();
        self.marked += usize::from(!node.IsDirtyForStyleRecalc());
        node.MarkStyleRecalc();
        let mut ancestor = parent(document, index);
        while let Some(i) = ancestor {
            let parent_node = document.DirtyFlags(i);
            let marked = parent_node.IsDirtyForStyleRecalc();
            parent_node.MarkChildNeedsStyleRecalc();
            if marked {
                if !above_root && (parent_node.NeedsStyleRecalc() || self.root == Some(i)) {
                    self.common = true;
                    return;
                }
                break;
            }
            self.marked += 1;
            ancestor = parent(document, i);
        }
        self.root = Some(match self.root {
            None => index,
            Some(_) if self.common => document.Root(),
            Some(_) if above_root => index,
            Some(_) => ancestor.unwrap_or(document.Root()),
        });
        self.common |= ancestor.is_some() || above_root;
    }

    pub fn len(&self) -> usize {
        self.targets.len()
    }
    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// StyleEngine::RecalcStyle enters the selected subtree, including a
    /// document root for disjoint trees. No ancestor path is materialized.
    pub fn Root(&self) -> Option<usize> {
        self.root
    }

    /// The skipped ancestors still carry ChildNeedsStyleRecalc. Follow the
    /// marking edges even when an inactive slot breaks style inheritance.
    pub fn ClearAncestors(document: &mut dyn IStyleDocument, entry: usize) {
        let mut next = parent(document, entry);
        while let Some(i) = next {
            document.ClearDirty(i, DirtyType::ChildStyleRecalc);
            next = parent(document, i);
        }
    }

    /// An early resolver error can leave unvisited descendants. Clear the
    /// remaining marks, preserving Document's inputs for the retry.
    pub fn Abort(&self, document: &mut dyn IStyleDocument) {
        for &target in &self.targets {
            let mut next = Some(target);
            while let Some(i) = next {
                let node = document.DirtyFlags(i);
                // A target may already have completed its own style while
                // its ancestors still await a subtree exit.
                if i != target && !node.IsDirtyForStyleRecalc() {
                    break;
                }
                document.ClearDirty(i, DirtyType::StyleRecalc);
                document.ClearDirty(i, DirtyType::ChildStyleRecalc);
                next = parent(document, i);
            }
        }
    }
}
