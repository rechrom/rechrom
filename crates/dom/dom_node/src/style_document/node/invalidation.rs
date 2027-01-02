// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink node.h:640-646,744-765 and node.cc:1460-1487,1687-1720.
//! Every style host uses the node's own bits. The dirty traverser owns
//! scheduling because only it can relate a node to its ancestor chain.
use super::StyleNode;
use crate::persistent_document::{ResolvedNodeStyle, StyleChangeType};
use crate::style_document::{StyleDirtyTraverser, StyleRelation};

impl<'a> StyleNode<'a> {
    #[inline]
    pub fn SelectorFilterRevisions(self) -> (u64, u64) {
        self.0.SelectorFilterRevisions()
    }

    #[inline]
    pub fn ResourceInvalidatedStyle(self) -> Option<&'a ResolvedNodeStyle> {
        self.0.ResourceInvalidatedStyle()
    }

    #[inline]
    pub fn GetStyleChangeType(self) -> StyleChangeType {
        self.0.StyleChangeType()
    }

    #[inline]
    pub fn NeedsStyleInvalidation(self) -> bool {
        self.0.NeedsStyleInvalidation()
    }

    #[inline]
    pub fn ChildNeedsStyleInvalidation(self) -> bool {
        self.0.ChildNeedsStyleInvalidation()
    }

    #[inline]
    pub fn ClearNeedsStyleInvalidation(self) {
        self.0.ClearNeedsStyleInvalidation()
    }

    #[inline]
    pub fn ClearChildNeedsStyleInvalidation(self) {
        self.0.ClearChildNeedsStyleInvalidation()
    }
}

impl<'a> StyleDirtyTraverser<'a> {
    // Node::SetNeedsStyleRecalc. Subsequent requests can only widen the change.
    #[inline]
    pub fn SetNeedsStyleRecalc(self, index: usize, change: StyleChangeType) {
        self.document
            .Query(index)
            .node
            .0
            .RequestRecalc(self.state, index, change);
    }

    // Node::MarkAncestorsWithChildNeedsStyleInvalidation follows
    // ParentOrShadowHostNode, not slot distribution or inheritance.
    pub fn SetNeedsStyleInvalidation(self, index: usize) {
        let mut current = index;
        self.document
            .Query(index)
            .node
            .0
            .MarkInvalidation(self.state, index, false);
        while let Some(i) = self
            .document
            .Traverse(current, StyleRelation::Parent)
            .First()
            .or_else(|| {
                self.document
                    .Traverse(current, StyleRelation::ShadowHost)
                    .First()
            })
        {
            let node = self.document.Query(i).node;
            if node.ChildNeedsStyleInvalidation() {
                break;
            }
            node.0.MarkInvalidation(self.state, i, true);
            if node.NeedsStyleInvalidation() {
                break;
            }
            current = i;
        }
    }

    /// Expand the current sparse scheduling batch. Return the backing vector
    /// to the document on drop. No borrow guard spans an iterator step.
    pub fn DrainStyleChanges(self) -> impl Iterator<Item = (usize, StyleChangeType)> + 'a {
        let nodes = std::mem::take(&mut *self.state.style_flag_nodes.borrow_mut());
        StyleChangeDrain {
            dirty: self,
            nodes,
            next: 0,
        }
    }
}

struct StyleChangeDrain<'a> {
    dirty: StyleDirtyTraverser<'a>,
    nodes: Vec<usize>,
    next: usize,
}

impl Iterator for StyleChangeDrain<'_> {
    type Item = (usize, StyleChangeType);
    fn next(&mut self) -> Option<Self::Item> {
        while let Some(&index) = self.nodes.get(self.next) {
            self.next += 1;
            let change = self.dirty.document.Query(index).node.0.TakeStyleChange();
            if change != StyleChangeType::NoStyleChange {
                return Some((index, change));
            }
        }
        None
    }
}

impl Drop for StyleChangeDrain<'_> {
    fn drop(&mut self) {
        // Do not lose unvisited changes on an early return. On the regular
        // path return the vector's capacity to its owner.
        let mut slot = self.dirty.state.style_flag_nodes.borrow_mut();
        if slot.is_empty() {
            self.nodes.drain(..self.next);
            std::mem::swap(&mut *slot, &mut self.nodes);
        } else {
            slot.extend_from_slice(&self.nodes[self.next..]);
        }
    }
}
