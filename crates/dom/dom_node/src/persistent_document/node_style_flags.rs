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
// Invalidation batches are consumed by DrainStyleChanges. Once the final
// targets are known, the same node byte carries the local and ancestor flags
// through RecalcStyle, independently of the next invalidation batch.

use super::PersistentDocument;
use crate::style_document::IStyleDocument;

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

// Node::MarkAncestorsWithChildNeedsStyleRecalc, node.cc:1568-1616.
// Keep the in-flight pass separate from new invalidation requests. These
// marks belong to live nodes, including those supplied by standalone hosts.
const RECALC_SELF: u8 = 1 << 4;
const RECALC_CHILD: u8 = 1 << 5;
const RECALC_MASK: u8 = RECALC_SELF | RECALC_CHILD;

/// The one canonical byte on a native node or an embedder's record.
/// Scheduling and traversal share the byte but consume separate bit ranges.
#[derive(Default, Debug, Clone)]
#[repr(transparent)]
pub struct StyleDirtyFlags(std::cell::Cell<u8>);

impl StyleDirtyFlags {
    #[inline]
    pub fn Clear(&self, kind: crate::style_state::DirtyType) {
        use crate::style_state::DirtyType::*;
        let mask = match kind {
            StyleRecalc => RECALC_SELF,
            ChildStyleRecalc => RECALC_CHILD,
            StyleInvalidation => NEEDS_STYLE_INVALIDATION,
            ChildStyleInvalidation => CHILD_NEEDS_STYLE_INVALIDATION,
            StyleChanges(_) => unreachable!("document notifications belong to the root"),
        };
        self.0.set(self.0.get() & !mask);
    }

    #[inline]
    pub fn MarkStyleRecalc(&self) {
        self.0.set(self.0.get() | RECALC_SELF);
    }

    #[inline]
    pub fn MarkChildNeedsStyleRecalc(&self) {
        self.0.set(self.0.get() | RECALC_CHILD);
    }

    #[inline]
    pub fn NeedsStyleRecalc(&self) -> bool {
        self.0.get() & RECALC_SELF != 0
    }

    #[inline]
    pub fn ChildNeedsStyleRecalc(&self) -> bool {
        self.0.get() & RECALC_CHILD != 0
    }

    #[inline]
    pub fn IsDirtyForStyleRecalc(&self) -> bool {
        self.0.get() & RECALC_MASK != 0
    }
}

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

impl StyleDirtyFlags {
    #[inline]
    pub fn GetStyleChangeType(&self) -> StyleChangeType {
        StyleChangeType::FromFlags(self.0.get())
    }

    #[inline]
    pub fn NeedsStyleInvalidation(&self) -> bool {
        self.0.get() & NEEDS_STYLE_INVALIDATION != 0
    }

    #[inline]
    pub fn ChildNeedsStyleInvalidation(&self) -> bool {
        self.0.get() & CHILD_NEEDS_STYLE_INVALIDATION != 0
    }

    #[inline]
    pub(crate) fn TakeStyleChange(&self) -> StyleChangeType {
        StyleChangeType::FromFlags(self.0.replace(self.0.get() & RECALC_MASK))
    }

    #[inline]
    pub(crate) fn MarkInvalidation(
        &self,
        state: &crate::style_state::StyleInputs,
        index: usize,
        descendant: bool,
    ) {
        let flag = if descendant {
            CHILD_NEEDS_STYLE_INVALIDATION
        } else {
            NEEDS_STYLE_INVALIDATION
        };
        self.SetNodeStyleFlags(state, index, self.0.get() | flag);
    }

    #[inline]
    pub(crate) fn RequestRecalc(
        &self,
        state: &crate::style_state::StyleInputs,
        index: usize,
        change: StyleChangeType,
    ) {
        let flags = self.0.get();
        if change > StyleChangeType::FromFlags(flags) {
            self.SetNodeStyleFlags(state, index, (flags & !STYLE_CHANGE_MASK) | change as u8);
        }
    }

    #[inline]
    fn SetNodeStyleFlags(&self, state: &crate::style_state::StyleInputs, index: usize, flags: u8) {
        if self.0.get() & !RECALC_MASK == 0 && flags & !RECALC_MASK != 0 {
            state.style_flag_nodes.borrow_mut().push(index);
        }
        self.0.set(flags);
    }
}

// DOM callers and injected style documents share the same node bits.
impl PersistentDocument {
    pub fn GetStyleChangeType(&self, node: usize) -> StyleChangeType {
        self.arena[node].style_flags.GetStyleChangeType()
    }
    pub fn NeedsStyleRecalc(&self, node: usize) -> bool {
        self.GetStyleChangeType(node) != StyleChangeType::NoStyleChange
    }
    pub fn SetNeedsStyleRecalc(&self, node: usize, change: StyleChangeType) {
        self.GetDirtyTraverser().SetNeedsStyleRecalc(node, change);
    }
    pub fn NeedsStyleInvalidation(&self, node: usize) -> bool {
        self.arena[node].style_flags.NeedsStyleInvalidation()
    }
    pub fn ChildNeedsStyleInvalidation(&self, node: usize) -> bool {
        self.arena[node].style_flags.ChildNeedsStyleInvalidation()
    }
}
