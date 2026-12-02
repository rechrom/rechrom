// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/dom/node.h:640-646,667,744-765,1251-1252
// cpp: third_party/blink/renderer/core/dom/node.cc
// (Node::SetNeedsStyleRecalc, Node::SetNeedsStyleInvalidation,
// Node::MarkAncestorsWithChildNeedsStyleInvalidation)
//
// Blink keeps StyleChangeType and the kNeedsStyleInvalidation /
// kChildNeedsStyleInvalidation bits in Node::node_flags_. dom::Document has no
// slot for them, so one PendingInvalidations -> StyleInvalidator pass owns
// these bits for the nodes it touches; the caller reads the marked style
// changes after StyleInvalidator::Invalidate. No element fact is stored here.

use super::element::ParentOrShadowHostNode;
use dom::Document;
use std::collections::{HashMap, HashSet};

/// Blink StyleChangeType ordering used by the invalidation scheduler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum StyleChangeType {
    #[default]
    NoStyleChange,
    InlineIndependentStyleChange,
    LocalStyleChange,
    SubtreeStyleChange,
}

/// Node::node_flags_' style bits for the nodes of one invalidation pass,
/// keyed by the node's index in its `dom::Document` arena.
#[derive(Default)]
pub struct NodeStyleFlags {
    style_change_: HashMap<usize, StyleChangeType>,
    needs_style_invalidation_: HashSet<usize>,
    child_needs_style_invalidation_: HashSet<usize>,
}

impl NodeStyleFlags {
    // cpp: node.h:644-646 GetStyleChangeType
    pub fn GetStyleChangeType(&self, node: usize) -> StyleChangeType {
        self.style_change_.get(&node).copied().unwrap_or_default()
    }
    // cpp: node.h:641-643 NeedsStyleRecalc
    pub fn NeedsStyleRecalc(&self, node: usize) -> bool {
        self.GetStyleChangeType(node) != StyleChangeType::NoStyleChange
    }
    // cpp: node.cc Node::SetNeedsStyleRecalc: the stored change type only
    // grows. Ancestor ChildNeedsStyleRecalc marking belongs to the caller's
    // recalc walk, which consumes StyleChanges().
    pub fn SetNeedsStyleRecalc(&mut self, node: usize, change: StyleChangeType) {
        let value = self.style_change_.entry(node).or_default();
        *value = (*value).max(change);
    }
    // cpp: node.h:759-762
    pub fn NeedsStyleInvalidation(&self, node: usize) -> bool {
        self.needs_style_invalidation_.contains(&node)
    }
    pub fn ClearNeedsStyleInvalidation(&mut self, node: usize) {
        self.needs_style_invalidation_.remove(&node);
    }
    // cpp: node.h:747-755
    pub fn ChildNeedsStyleInvalidation(&self, node: usize) -> bool {
        self.child_needs_style_invalidation_.contains(&node)
    }
    pub fn ClearChildNeedsStyleInvalidation(&mut self, node: usize) {
        self.child_needs_style_invalidation_.remove(&node);
    }
    // cpp: node.cc Node::SetNeedsStyleInvalidation
    pub fn SetNeedsStyleInvalidation(&mut self, document: &Document, node: usize) {
        self.needs_style_invalidation_.insert(node);
        self.MarkAncestorsWithChildNeedsStyleInvalidation(document, node);
    }
    // cpp: node.cc Node::MarkAncestorsWithChildNeedsStyleInvalidation: walk
    // ParentOrShadowHostNode until an ancestor already carries the bit, and
    // stop after an ancestor that itself needs invalidation.
    fn MarkAncestorsWithChildNeedsStyleInvalidation(&mut self, document: &Document, node: usize) {
        let mut ancestor = ParentOrShadowHostNode(document, node);
        while let Some(current) = ancestor {
            if self.ChildNeedsStyleInvalidation(current) {
                break;
            }
            self.child_needs_style_invalidation_.insert(current);
            if self.NeedsStyleInvalidation(current) {
                break;
            }
            ancestor = ParentOrShadowHostNode(document, current);
        }
    }
    /// Every node this pass marked with SetNeedsStyleRecalc, with its change.
    pub fn StyleChanges(&self) -> impl Iterator<Item = (usize, StyleChangeType)> + '_ {
        self.style_change_
            .iter()
            .map(|(&node, &change)| (node, change))
    }
}
