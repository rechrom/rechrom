// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! One pending invalidation batch. The scheduling engine owns the batch and
//! consumes the node flags, even when scheduling left no sets to walk.
use super::*;
use crate::invalidation::pending_invalidations::{PendingInvalidationMap, PendingInvalidations};
use dom::persistent_document::StyleChangeType;

/// Walk the scheduled sets and mark affected elements on this document.
/// Leave collection and clearing of the recalc marks to the caller.
// Kept: StyleInvalidator traversal embedder service, default impl in style.
pub trait IInvalidationTraversalEngine {
    fn Invalidate(&self, context: &mut InvalidationTraversalContext<'_>);

    /// The same engine can still be serving a different document.
    fn DidDetach(&self, _document: dom::Node) {}
}

/// Blink StyleInvalidator::Invalidate (style_invalidator.cc:24-50).
#[derive(Default)]
pub struct InvalidationTraversalEngine;

impl IInvalidationTraversalEngine for InvalidationTraversalEngine {
    fn Invalidate(&self, context: &mut InvalidationTraversalContext<'_>) {
        crate::invalidation::style_invalidator::StyleInvalidator::new(context.pending)
            .Invalidate(context.document, context.root);
    }
}

/// The live root and pending sets for a single traversal. A scheduled node
/// can be the document or a shadow root as well as an element.
pub struct InvalidationTraversalContext<'a> {
    document: &'a Document,
    root: Option<usize>,
    pending: &'a mut PendingInvalidationMap,
}

impl<'a> InvalidationTraversalContext<'a> {
    pub fn GetDocument(&self) -> &'a Document {
        self.document
    }

    pub fn RootElement(&self) -> Option<dom::Element> {
        self.root.and_then(|root| self.document.ElementHandle(root))
    }

    /// Invalidation sources in unspecified order. Use the document tree for
    /// traversal order, including sibling order.
    pub fn PendingNodes(&self) -> impl Iterator<Item = dom::Node> + '_ {
        self.pending
            .keys()
            .map(|&index| self.document.NodeHandle(index))
    }

    pub fn HasSiblingInvalidations(&self, node: dom::Node) -> bool {
        node.Index(self.document)
            .and_then(|index| self.pending.get(&index))
            .is_some_and(|sets| !sets.Siblings().is_empty())
    }

    /// Match a candidate against the compiled descendant sets scheduled on
    /// this node. The traversal chooses the candidate and its tree scope.
    pub fn MatchesDescendant(&self, node: dom::Node, candidate: dom::Element) -> bool {
        let Some(element) = candidate.Index(self.document) else {
            return false;
        };
        node.Index(self.document)
            .and_then(|index| self.pending.get(&index))
            .is_some_and(|sets| {
                sets.Descendants()
                    .iter()
                    .any(|set| set.borrow().InvalidatesElement(self.document, element))
            })
    }

    pub fn SetNeedsStyleRecalc(&self, element: dom::Element) {
        self.Mark(element, StyleChangeType::LocalStyleChange);
    }

    pub fn SetNeedsSubtreeStyleRecalc(&self, element: dom::Element) {
        self.Mark(element, StyleChangeType::SubtreeStyleChange);
    }

    fn Mark(&self, element: dom::Element, change: StyleChangeType) {
        if let Some(index) = element
            .Index(self.document)
            .filter(|&i| ConnectedElement(self.document, i))
        {
            self.document.SetNeedsStyleRecalc(index, change);
        }
    }
}

impl StyleInvalidationEngine {
    // cpp: style_engine.cc:2448-2454, pending_invalidations.cc:21-128.
    // Scheduling can set local and subtree bits even when the map stays empty.
    // Each caller supplies a fresh batch. Unvisited sets expire with it.
    pub(super) fn InvalidatePending(
        &self,
        document: &Document,
        mut pending: PendingInvalidations,
        candidates: &mut HashSet<usize>,
    ) {
        self.traversal
            .Invalidate(&mut InvalidationTraversalContext {
                document,
                root: document.DocumentElement(),
                pending: pending.GetPendingInvalidationMap(),
            });
        document.TakeStyleChanges(|index, change| {
            if change == StyleChangeType::SubtreeStyleChange {
                AddSubtree(document, index, candidates);
            } else {
                candidates.insert(index);
            }
        });
    }
}
