// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Invalidation marks paths to dirty elements after narrowing a query.
//! The document owns the result and lends these same marks to recalc.

/// The recalc traversal's ChildNeedsStyleRecalc / NeedsStyleRecalc marks.
///
/// cpp: node.h:649-651 ChildNeedsStyleRecalc and
/// container_node.cc:1588-1621 ContainerNode::RecalcDescendantStyles. Blink keeps one flag bit on
/// each Node and tests it for every child of a visited parent. The traversal
/// here tests every child of every visited node too, so the marks are a
/// node-indexed bit vector rather than a SipHash set: membership is one load,
/// as in Blink, instead of a hash per child of every ancestor of a dirty node.
/// Nodes created after the marks were taken (generated pseudo owners) are
/// unmarked, exactly as they were absent from the former set.
pub struct DirtyPathVisitSet {
    marks: Vec<bool>,
    len: usize,
}

impl DirtyPathVisitSet {
    pub fn new(node_count: usize) -> Self {
        Self {
            marks: vec![false; node_count],
            len: 0,
        }
    }
    /// Marks `index`; returns false when it was already marked.
    pub fn insert(&mut self, index: usize) -> bool {
        if index >= self.marks.len() {
            self.marks.resize(index + 1, false);
        }
        let mark = &mut self.marks[index];
        if *mark {
            return false;
        }
        *mark = true;
        self.len += 1;
        true
    }
    pub fn contains(&self, index: &usize) -> bool {
        self.marks.get(*index).copied().unwrap_or(false)
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
