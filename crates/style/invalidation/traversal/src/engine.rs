// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use style_contracts::values::StyleChangeType;
use style_contracts::style_document::StyleDocument;
use style_invalidation::pending_invalidations::{PendingInvalidationMap, PendingInvalidations};
use style_invalidation::tree::ConnectedElement;

/// Walk the scheduled sets and mark affected elements on this document.
/// Leave collection and clearing of the recalc marks to the caller.
// Kept: StyleInvalidator traversal embedder service, default impl in traversal.
pub trait IInvalidationTraversalEngine {
    fn Invalidate(&self, context: &mut InvalidationTraversalContext<'_>);

    /// The same engine can still be serving a different document.
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

/// Blink StyleInvalidator::Invalidate (style_invalidator.cc:24-50).
#[derive(Default)]
pub struct InvalidationTraversalEngine;

impl IInvalidationTraversalEngine for InvalidationTraversalEngine {
    fn Invalidate(&self, context: &mut InvalidationTraversalContext<'_>) {
        crate::style_invalidator::StyleInvalidator::new(context.pending)
            .Invalidate(context.document, context.root);
    }
}

/// The live root and pending sets for a single traversal. A scheduled node
/// can be the document or a shadow root as well as an element.
pub struct InvalidationTraversalContext<'a> {
    document: &'a StyleDocument,
    root: Option<usize>,
    pending: &'a mut PendingInvalidationMap,
}

impl<'a> InvalidationTraversalContext<'a> {
    pub fn new(document: &'a StyleDocument, pending: &'a mut PendingInvalidations) -> Self {
        Self {
            document,
            root: document.DocumentElement(),
            pending: pending.GetPendingInvalidationMap(),
        }
    }

    pub fn GetDocument(&self) -> &'a StyleDocument {
        self.document
    }

    pub fn RootElement(&self) -> Option<style_contracts::Element> {
        self.root.and_then(|root| self.document.ElementHandle(root))
    }

    /// Invalidation sources in unspecified order. Use the document tree for
    /// traversal order, including sibling order.
    pub fn PendingNodes(&self) -> impl Iterator<Item = style_contracts::Node> + '_ {
        self.pending
            .keys()
            .map(|&index| self.document.NodeHandle(index))
    }

    pub fn HasSiblingInvalidations(&self, node: style_contracts::Node) -> bool {
        node.StyleIndex(self.document)
            .and_then(|index| self.pending.get(&index))
            .is_some_and(|sets| !sets.Siblings().is_empty())
    }

    /// Match a candidate against the compiled descendant sets scheduled on
    /// this node. The traversal chooses the candidate and its tree scope.
    pub fn MatchesDescendant(&self, node: style_contracts::Node, candidate: style_contracts::Element) -> bool {
        let Some(element) = candidate.StyleIndex(self.document) else {
            return false;
        };
        node.StyleIndex(self.document)
            .and_then(|index| self.pending.get(&index))
            .is_some_and(|sets| {
                sets.Descendants()
                    .iter()
                    .any(|set| set.borrow().InvalidatesElement(self.document, element))
            })
    }

    pub fn SetNeedsStyleRecalc(&self, element: style_contracts::Element) {
        self.Mark(element, StyleChangeType::LocalStyleChange);
    }

    pub fn SetNeedsSubtreeStyleRecalc(&self, element: style_contracts::Element) {
        self.Mark(element, StyleChangeType::SubtreeStyleChange);
    }

    fn Mark(&self, element: style_contracts::Element, change: StyleChangeType) {
        if let Some(index) = element
            .StyleIndex(self.document)
            .filter(|&i| ConnectedElement(self.document, i))
        {
            self.document.GetDirtyTraverser().SetNeedsStyleRecalc(index, change);
        }
    }
}
