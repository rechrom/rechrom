// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Element::RecalcStyle (element.cc:5248-5284) and
//! StyleRecalcChange::TraverseChild / ShouldRecalcStyleFor
//! (style_recalc_change.cc:33-67). Resolution and commit stay with the document.

use style_contracts::{style_document::IStyleDocument, Element, Node};

/// Schedule work for a normal style update. The document supplies live
/// inheritance and invalidation facts. An EnsureComputedStyle request is
/// restricted to its missing ancestor chain by the caller.
// Kept: Element::RecalcStyle scheduling embedder service, default impl in recalc.
pub trait IStyleRecalcEngine {
    /// A scheduler may select an otherwise clean ancestor or widen its
    /// children. Preserve those callbacks for injected schedulers.
    fn NeedsAncestorTraversal(&self) -> bool {
        true
    }

    fn ShouldRecalcStyleFor(&self, context: &StyleRecalcContext<'_>) -> bool;

    fn TraverseChildren(&self, context: &RecalcChildrenContext<'_>) -> RecalcTraversal;

    /// Release this document's state only. Other frames can still be live.
    fn DidDetach(&self, _document: Node) {}
}

/// Reasons remaining after custom-property pass-through and the check
/// for an explicit inheritance dependency on this element.
pub struct StyleRecalcContext<'a> {
    pub document: &'a dyn IStyleDocument,
    pub element: Element,
    pub dirty: bool,
    pub inherited: bool,
    pub inherited_custom: bool,
    pub explicit_inheritance: bool,
    pub subtree: bool,
    pub missing_style: bool,
    pub ensured_style: bool,
}

/// One group of siblings with the same style parent and propagation.
/// An inactive fallback or an unassigned light-DOM root has no style parent.
pub struct RecalcChildrenContext<'a> {
    pub document: &'a dyn IStyleDocument,
    pub container: Node,
    pub style_parent: Option<Element>,
    pub inherited: bool,
    pub inherited_custom: bool,
    pub explicit_inheritance: bool,
    pub subtree: bool,
}

/// Traversal always includes marked paths. Visiting a child lets it reuse
/// its style unless the element decision also requests a fresh resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecalcTraversal {
    Marked,
    AllChildren,
    RecalcSubtree,
}

#[derive(Default)]
pub struct StyleRecalcEngine;

impl IStyleRecalcEngine for StyleRecalcEngine {
    fn NeedsAncestorTraversal(&self) -> bool {
        false
    }

    #[inline]
    fn ShouldRecalcStyleFor(&self, context: &StyleRecalcContext<'_>) -> bool {
        context.dirty
            || context.inherited
            || context.inherited_custom
            || context.subtree
            || context.missing_style
            || context.ensured_style
            || context.explicit_inheritance
    }

    #[inline]
    fn TraverseChildren(&self, context: &RecalcChildrenContext<'_>) -> RecalcTraversal {
        if context.inherited
            || context.inherited_custom
            || context.explicit_inheritance
            || context.subtree
        {
            RecalcTraversal::AllChildren
        } else {
            RecalcTraversal::Marked
        }
    }
}
