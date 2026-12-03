// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/dom/node.h:640-646,667,744-765,1251-1252
// cpp: third_party/blink/renderer/core/dom/node.cc (Node::SetNeedsStyleRecalc 1687-1720,
// Node::SetNeedsStyleInvalidation 1460-1465,
// Node::MarkAncestorsWithChildNeedsStyleInvalidation 1467-1487)
//
// Blink keeps StyleChangeType and the kNeedsStyleInvalidation /
// kChildNeedsStyleInvalidation bits in Node::node_flags_. They live here on
// DOMNode as one `Cell<u8>`, so PendingInvalidations and StyleInvalidator
// (style_invalidation) set and clear them through the shared `&Document` they
// already walk, exactly where Blink does.
//
// Rechrom gap: Blink's SetNeedsStyleRecalc also marks ChildNeedsStyleRecalc
// on the ancestors and updates the StyleEngine style recalc root, and
// RecalcStyle finds the dirty nodes by walking those bits. Rechrom's style
// recalc instead takes the invalidated elements as candidates right after
// StyleInvalidator::Invalidate. The Document lists every node whose style
// bits became non-zero, and TakeStyleChanges hands the StyleChangeType nodes
// to the style engine and clears every bit (Element::ClearNeedsStyleRecalc),
// so no bit outlives the invalidation pass that set it.

use super::PersistentDocument;

/// cpp: node.h:114-134 StyleChangeType (kNoStyleChange .. kSubtreeStyleChange),
/// ordered as the invalidation scheduler compares it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum StyleChangeType {
    #[default]
    NoStyleChange = 0,
    InlineIndependentStyleChange = 1,
    LocalStyleChange = 2,
    SubtreeStyleChange = 3,
}

// cpp: node.h:1252-1254 NodeFlags kStyleChangeMask, kNeedsStyleInvalidationFlag,
// kChildNeedsStyleInvalidationFlag.
const STYLE_CHANGE_MASK: u8 = 0b11;
const NEEDS_STYLE_INVALIDATION: u8 = 1 << 2;
const CHILD_NEEDS_STYLE_INVALIDATION: u8 = 1 << 3;

impl StyleChangeType {
    fn FromFlags(flags: u8) -> Self {
        match flags & STYLE_CHANGE_MASK {
            0 => Self::NoStyleChange,
            1 => Self::InlineIndependentStyleChange,
            2 => Self::LocalStyleChange,
            _ => Self::SubtreeStyleChange,
        }
    }
}

impl PersistentDocument {
    fn NodeStyleFlags(&self, node: usize) -> u8 {
        self.arena[node].style_flags.get()
    }
    fn SetNodeStyleFlags(&self, node: usize, flags: u8) {
        let cell = &self.arena[node].style_flags;
        if cell.get() == 0 && flags != 0 {
            self.style_flag_nodes.borrow_mut().push(node);
        }
        cell.set(flags);
    }

    // cpp: node.h:644-646 Node::GetStyleChangeType
    pub fn GetStyleChangeType(&self, node: usize) -> StyleChangeType {
        StyleChangeType::FromFlags(self.NodeStyleFlags(node))
    }
    // cpp: node.h:641-643 Node::NeedsStyleRecalc
    pub fn NeedsStyleRecalc(&self, node: usize) -> bool {
        self.GetStyleChangeType(node) != StyleChangeType::NoStyleChange
    }
    // cpp: node.cc:1687-1720 Node::SetNeedsStyleRecalc: the stored change type only
    // grows. Ancestor ChildNeedsStyleRecalc marking belongs to the style
    // engine's recalc, which consumes TakeStyleChanges().
    pub fn SetNeedsStyleRecalc(&self, node: usize, change: StyleChangeType) {
        let flags = self.NodeStyleFlags(node);
        if change > StyleChangeType::FromFlags(flags) {
            self.SetNodeStyleFlags(node, (flags & !STYLE_CHANGE_MASK) | change as u8);
        }
    }
    // cpp: node.h:759-762 Node::NeedsStyleInvalidation
    pub fn NeedsStyleInvalidation(&self, node: usize) -> bool {
        self.NodeStyleFlags(node) & NEEDS_STYLE_INVALIDATION != 0
    }
    // cpp: node.h:763-765 Node::ClearNeedsStyleInvalidation
    pub fn ClearNeedsStyleInvalidation(&self, node: usize) {
        let flags = self.NodeStyleFlags(node);
        self.SetNodeStyleFlags(node, flags & !NEEDS_STYLE_INVALIDATION);
    }
    // cpp: node.h:747-749 Node::ChildNeedsStyleInvalidation
    pub fn ChildNeedsStyleInvalidation(&self, node: usize) -> bool {
        self.NodeStyleFlags(node) & CHILD_NEEDS_STYLE_INVALIDATION != 0
    }
    // cpp: node.h:753-755 Node::ClearChildNeedsStyleInvalidation
    pub fn ClearChildNeedsStyleInvalidation(&self, node: usize) {
        let flags = self.NodeStyleFlags(node);
        self.SetNodeStyleFlags(node, flags & !CHILD_NEEDS_STYLE_INVALIDATION);
    }
    // cpp: node.cc:1460-1465 Node::SetNeedsStyleInvalidation
    pub fn SetNeedsStyleInvalidation(&self, node: usize) {
        let flags = self.NodeStyleFlags(node);
        self.SetNodeStyleFlags(node, flags | NEEDS_STYLE_INVALIDATION);
        self.MarkAncestorsWithChildNeedsStyleInvalidation(node);
    }
    // cpp: node.cc:1467-1487 Node::MarkAncestorsWithChildNeedsStyleInvalidation: walk
    // ParentOrShadowHostNode until an ancestor already carries the bit, and
    // stop after an ancestor that itself needs invalidation.
    fn MarkAncestorsWithChildNeedsStyleInvalidation(&self, node: usize) {
        let mut ancestor = self.ParentOrShadowHostNode(node);
        while let Some(current) = ancestor {
            if self.ChildNeedsStyleInvalidation(current) {
                break;
            }
            let flags = self.NodeStyleFlags(current);
            self.SetNodeStyleFlags(current, flags | CHILD_NEEDS_STYLE_INVALIDATION);
            if self.NeedsStyleInvalidation(current) {
                break;
            }
            ancestor = self.ParentOrShadowHostNode(current);
        }
    }
    // cpp: node.h:1450-1454 Node::ParentOrShadowHostNode: a ShadowRoot's
    // parent slot holds its host.
    fn ParentOrShadowHostNode(&self, node: usize) -> Option<usize> {
        self.arena[node].parent.or_else(|| self.ShadowHost(node))
    }

    /// Hands every node an invalidation pass marked with SetNeedsStyleRecalc
    /// to `visit`, with its change type, and clears all style bits of every
    /// node the pass touched (cpp: Element::ClearNeedsStyleRecalc and
    /// StyleInvalidator's ClearNeedsStyleInvalidation, see the file comment).
    pub fn TakeStyleChanges(&self, mut visit: impl FnMut(usize, StyleChangeType)) {
        let mut nodes = std::mem::take(&mut *self.style_flag_nodes.borrow_mut());
        for &node in &nodes {
            let change = StyleChangeType::FromFlags(self.arena[node].style_flags.replace(0));
            if change != StyleChangeType::NoStyleChange {
                visit(node, change);
            }
        }
        nodes.clear();
        let mut slot = self.style_flag_nodes.borrow_mut();
        if slot.is_empty() {
            *slot = nodes;
        }
    }
}
