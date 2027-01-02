// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license.
// Source ledger: comments and blank lines stripped; braces retained.
// Effective = mapped + omitted + production pending. All non-omitted
// effective source lines are mapped; omissions are listed exactly below.
// Omitted: includes/guards/access/forward/cast/allocation scaffolding,
// deleted copy/move/default destructors, GC Trace and inspector tracing.
// style_invalidator.h: physical 153, effective 111, mapped 81,
// omitted 30, production pending 0.
// style_invalidator.h omitted effective lines:5-6,8-12,14,16-20,27,29,32,35-36,100,102,111,113,120,132,134,138
// 144,147,151,153
// style_invalidator.cc: physical 349, effective 281, mapped 246,
// omitted 35, production pending 0.
// style_invalidator.cc omitted effective lines:5,7-16,18,20-22,56,161-162,165,182-184,210-216,247-248,301-302
// 344,349
// cpp: third_party/blink/renderer/core/css/invalidation/style_invalidator.h
// cpp: third_party/blink/renderer/core/css/invalidation/style_invalidator.cc
// Recursive checkpoints restore the source's vector size and flags. Rc retains
// sets while the queue is traversed; tracing and platform scaffolding are omitted.
// The traversal walks the live style_contracts::style_document::StyleDocument (node = arena index); the Node
// style bits it reads and writes are stored on the borrowed nodes.

use style_contracts::style_document::DirtyType;
use style_contracts::style_document::{StyleNodeState, StyleRelation};
use style_contracts::values::StyleChangeType;
use style_contracts::style_document::StyleDocument;
use style_invalidation::invalidation_flags::InvalidationFlags;
use style_invalidation::invalidation_set::InvalidationSetRef;
use style_invalidation::pending_invalidations::PendingInvalidationMap;
use style_invalidation::tree::ParentOrShadowHostNode;
use style_invalidation::tree::{
    FirstElementChild, HasComputedStyle, IsElementNode, NextElementSibling,
};

pub struct StyleInvalidator<'a> {
    pending_invalidation_map_: &'a mut PendingInvalidationMap,
    invalidation_sets_: Vec<InvalidationSetRef>,
    pending_nth_sets_: Vec<InvalidationSetRef>,
    invalidation_flags_: InvalidationFlags,
}

#[derive(Default)]
struct SiblingData {
    invalidation_entries_: Vec<SiblingEntry>,
    element_index_: u32,
}
struct SiblingEntry {
    invalidation_set_: InvalidationSetRef,
    invalidation_limit_: u32,
}
// cpp: style_invalidator.h:131-148; scope restoration is explicit at the end of
// each recursive function (there are no early returns inside either checkpoint).
struct RecursionCheckpoint {
    prev_invalidation_sets_size_: usize,
    prev_invalidation_flags_: InvalidationFlags,
}

impl SiblingData {
    // cpp: style_invalidator.h:110-116; style_invalidator.cc:119-129
    fn IsEmpty(&self) -> bool {
        self.invalidation_entries_.is_empty()
    }
    fn Advance(&mut self) {
        self.element_index_ = self.element_index_.wrapping_add(1);
    }
    fn PushInvalidationSet(&mut self, set: &InvalidationSetRef) {
        let maximum = set.borrow().MaxDirectAdjacentSelectors();
        let limit = if maximum == u32::MAX {
            u32::MAX
        } else {
            self.element_index_.wrapping_add(maximum)
        };
        self.invalidation_entries_.push(SiblingEntry {
            invalidation_set_: set.clone(),
            invalidation_limit_: limit,
        });
    }

    // cpp: style_invalidator.cc:131-175
    fn MatchCurrentInvalidationSets(
        &mut self,
        element: usize,
        invalidator: &mut StyleInvalidator<'_>,
        document: &StyleDocument,
    ) -> bool {
        let mut needs_recalc = false;
        debug_assert!(!invalidator.WholeSubtreeInvalid());
        let mut index = 0;
        while index < self.invalidation_entries_.len() {
            if self.element_index_ > self.invalidation_entries_[index].invalidation_limit_ {
                self.invalidation_entries_.swap_remove(index);
                continue;
            }
            let set = self.invalidation_entries_[index].invalidation_set_.borrow();
            index += 1;
            if !set.InvalidatesElement(document, element) {
                continue;
            }
            if set.InvalidatesSelf() {
                needs_recalc = true;
            }
            if let Some(descendants) = set.SiblingDescendants() {
                if descendants.borrow().WholeSubtreeInvalid() {
                    document.GetDirtyTraverser().SetNeedsStyleRecalc(element, StyleChangeType::SubtreeStyleChange);
                    return true;
                }
                if !descendants.borrow().IsEmpty() {
                    invalidator.PushInvalidationSet(descendants);
                }
            }
        }
        needs_recalc
    }
}

impl<'a> StyleInvalidator<'a> {
    // cpp: style_invalidator.cc:52-56
    pub fn new(pending_invalidation_map: &'a mut PendingInvalidationMap) -> Self {
        Self {
            pending_invalidation_map_: pending_invalidation_map,
            invalidation_sets_: Vec::new(),
            pending_nth_sets_: Vec::new(),
            invalidation_flags_: InvalidationFlags::default(),
        }
    }

    // cpp: style_invalidator.cc:24-50. The Document node is `document.Root()`;
    // `root_element` is Document::documentElement().
    pub fn Invalidate(&mut self, document: &StyleDocument, root_element: Option<usize>) {
        let mut trace = trace_event::span("style_invalidation", "StyleInvalidator.Invalidate");
        trace.set("pending_nodes", self.pending_invalidation_map_.len() as f64);
        trace.set("has_root", root_element.is_some() as u8 as f64);
        let document_node = document.Root();
        let mut siblings = SiblingData::default();
        let document_flags = document.DirtyFlags(document_node);
        if document_flags.NeedsStyleInvalidation() {
            debug_assert!(root_element == document.DocumentElement());
            self.PushInvalidationSetsForContainerNode(document_node, &mut siblings, document);
            document_flags.Clear(DirtyType::StyleInvalidation);
            debug_assert!(siblings.IsEmpty());
        }
        if let Some(root) = root_element {
            self.InvalidateElement(root, &mut siblings, document);
            if !siblings.IsEmpty() {
                let mut child = NextElementSibling(document, root);
                while let Some(element) = child {
                    self.InvalidateElement(element, &mut siblings, document);
                    child = NextElementSibling(document, element);
                }
            }
            let mut ancestor = Some(root);
            while let Some(node) = ancestor {
                document.DirtyFlags(node).Clear(DirtyType::ChildStyleInvalidation);
                ancestor = ParentOrShadowHostNode(document, node);
            }
        }
        document_flags.Clear(DirtyType::ChildStyleInvalidation);
        self.pending_invalidation_map_.clear();
        self.pending_nth_sets_.clear();
    }

    fn WholeSubtreeInvalid(&self) -> bool {
        self.invalidation_flags_.WholeSubtreeInvalid()
    }
    fn SetWholeSubtreeInvalid(&mut self) {
        self.invalidation_flags_.SetWholeSubtreeInvalid(true);
    }
    fn HasInvalidationSets(&self) -> bool {
        !self.WholeSubtreeInvalid()
            && (!self.invalidation_sets_.is_empty() || !self.pending_nth_sets_.is_empty())
    }
    fn TreeBoundaryCrossing(&self) -> bool {
        self.invalidation_flags_.TreeBoundaryCrossing()
    }
    fn InsertionPointCrossing(&self) -> bool {
        self.invalidation_flags_.InsertionPointCrossing()
    }
    fn InvalidatesSlotted(&self) -> bool {
        self.invalidation_flags_.InvalidatesSlotted()
    }
    fn InvalidatesParts(&self) -> bool {
        self.invalidation_flags_.InvalidatesParts()
    }
    // cpp: style_invalidator.h:78-88
    fn AddPendingNthSiblingInvalidationSet(&mut self, set: &InvalidationSetRef) {
        self.pending_nth_sets_.push(set.clone());
    }
    fn PushNthSiblingInvalidationSets(&mut self, siblings: &mut SiblingData) {
        for set in &self.pending_nth_sets_ {
            siblings.PushInvalidationSet(set);
        }
        self.ClearPendingNthSiblingInvalidationSets();
    }
    fn ClearPendingNthSiblingInvalidationSets(&mut self) {
        self.pending_nth_sets_.clear();
    }

    // cpp: style_invalidator.cc:58-76
    fn PushInvalidationSet(&mut self, set: &InvalidationSetRef) {
        let value = set.borrow();
        debug_assert!(!self.WholeSubtreeInvalid());
        debug_assert!(!value.WholeSubtreeInvalid());
        debug_assert!(!value.IsEmpty());
        if value.TreeBoundaryCrossing() {
            self.invalidation_flags_.SetTreeBoundaryCrossing(true);
        }
        if value.InsertionPointCrossing() {
            self.invalidation_flags_.SetInsertionPointCrossing(true);
        }
        if value.InvalidatesSlotted() {
            self.invalidation_flags_.SetInvalidatesSlotted(true);
        }
        if value.InvalidatesParts() {
            self.invalidation_flags_.SetInvalidatesParts(true);
        }
        self.invalidation_sets_.push(set.clone());
    }

    // cpp: style_invalidator.cc:78-117
    fn MatchesCurrentInvalidationSets(&self, element: usize, document: &StyleDocument) -> bool {
        self.invalidation_sets_
            .iter()
            .any(|set| set.borrow().InvalidatesElement(document, element))
    }
    fn MatchesCurrentInvalidationSetsAsSlotted(&self, element: usize, document: &StyleDocument) -> bool {
        debug_assert!(self.InvalidatesSlotted());
        self.invalidation_sets_.iter().any(|set| {
            let value = set.borrow();
            value.InvalidatesSlotted() && value.InvalidatesElement(document, element)
        })
    }
    fn MatchesCurrentInvalidationSetsAsParts(&self, element: usize, document: &StyleDocument) -> bool {
        debug_assert!(self.InvalidatesParts());
        self.invalidation_sets_.iter().any(|set| {
            let value = set.borrow();
            value.InvalidatesParts() && value.InvalidatesElement(document, element)
        })
    }

    // cpp: style_invalidator.cc:177-218
    fn PushInvalidationSetsForContainerNode(
        &mut self,
        node: usize,
        siblings: &mut SiblingData,
        document: &StyleDocument,
    ) {
        let Some(pending) = self.pending_invalidation_map_.get(&node) else {
            // Blink emits a diagnostic, then returns; retain its recovery branch.
            return;
        };
        let sibling_sets = pending.Siblings().clone();
        let descendant_sets = pending.Descendants().clone();
        debug_assert!(self.pending_nth_sets_.is_empty());
        for set in &sibling_sets {
            if set.borrow().IsNthSiblingInvalidationSet() {
                self.AddPendingNthSiblingInvalidationSet(set);
            } else {
                siblings.PushInvalidationSet(set);
            }
        }
        if document.DirtyFlags(node).GetStyleChangeType() == StyleChangeType::SubtreeStyleChange {
            return;
        }
        for set in &descendant_sets {
            self.PushInvalidationSet(set);
        }
    }

    // cpp: style_invalidator.cc:220-234. Evaluate both: siblings can mark a
    // subtree even when the descendant match already returned true.
    fn CheckInvalidationSetsAgainstElement(
        &mut self,
        element: usize,
        siblings: &mut SiblingData,
        document: &StyleDocument,
    ) -> bool {
        let current = self.MatchesCurrentInvalidationSets(element, document);
        let sibling =
            !siblings.IsEmpty() && siblings.MatchCurrentInvalidationSets(element, self, document);
        current || sibling
    }

    fn Checkpoint(&self) -> RecursionCheckpoint {
        RecursionCheckpoint {
            prev_invalidation_sets_size_: self.invalidation_sets_.len(),
            prev_invalidation_flags_: self.invalidation_flags_,
        }
    }
    fn Restore(&mut self, checkpoint: RecursionCheckpoint) {
        self.invalidation_sets_
            .truncate(checkpoint.prev_invalidation_sets_size_);
        self.invalidation_flags_ = checkpoint.prev_invalidation_flags_;
    }

    // cpp: style_invalidator.cc:236-268
    fn InvalidateShadowRootChildren(&mut self, element: usize, document: &StyleDocument) {
        let Some(root) = document.Traverse(element, StyleRelation::ShadowRoot).First() else {
            return;
        };
        let flags = document.DirtyFlags(root);
        if !self.TreeBoundaryCrossing()
            && !flags.ChildNeedsStyleInvalidation()
            && !flags.NeedsStyleInvalidation()
        {
            return;
        }
        let checkpoint = self.Checkpoint();
        let mut siblings = SiblingData::default();
        if !self.WholeSubtreeInvalid() && flags.NeedsStyleInvalidation() {
            debug_assert!(siblings.IsEmpty());
            self.PushInvalidationSetsForContainerNode(root, &mut siblings, document);
        }
        self.PushNthSiblingInvalidationSets(&mut siblings);
        self.InvalidateElementChildren(root, &mut siblings, document);
        flags.Clear(DirtyType::ChildStyleInvalidation);
        flags.Clear(DirtyType::StyleInvalidation);
        self.Restore(checkpoint);
    }

    // cpp: style_invalidator.cc:270-284
    fn InvalidateChildren(&mut self, element: usize, document: &StyleDocument) {
        if document.Traverse(element, StyleRelation::ShadowRoot).First().is_some() {
            self.InvalidateShadowRootChildren(element, document);
        }
        let mut siblings = SiblingData::default();
        self.PushNthSiblingInvalidationSets(&mut siblings);
        self.InvalidateElementChildren(element, &mut siblings, document);
    }

    // cpp: style_invalidator.cc:236-284, the child loop shared by
    // InvalidateShadowRootChildren and InvalidateChildren:
    // `for (Element* child = ElementTraversal::FirstChild(node); child;
    //  child = ElementTraversal::NextSibling(*child))`, read from the live DOM
    // without collecting the children first.
    fn InvalidateElementChildren(
        &mut self,
        node: usize,
        siblings: &mut SiblingData,
        document: &StyleDocument,
    ) {
        let mut child = FirstElementChild(document, node);
        while let Some(element) = child {
            self.InvalidateElement(element, siblings, document);
            child = NextElementSibling(document, element);
        }
    }

    // cpp: style_invalidator.cc:286-329
    fn InvalidateElement(
        &mut self,
        element: usize,
        siblings: &mut SiblingData,
        document: &StyleDocument,
    ) {
        let view = document.Query(element);
        let flags = document.DirtyFlags(element);
        siblings.Advance();
        let checkpoint = self.Checkpoint();
        if !self.WholeSubtreeInvalid() {
            if flags.GetStyleChangeType() == StyleChangeType::SubtreeStyleChange {
                self.SetWholeSubtreeInvalid();
            } else if self.CheckInvalidationSetsAgainstElement(element, siblings, document) {
                document.GetDirtyTraverser().SetNeedsStyleRecalc(element, StyleChangeType::LocalStyleChange);
            }
            if flags.NeedsStyleInvalidation() {
                self.PushInvalidationSetsForContainerNode(element, siblings, document);
            }
            if view.Has(StyleNodeState::Slot) && self.InvalidatesSlotted() {
                self.InvalidateSlotDistributedElements(element, document);
            }
        }
        if (!self.WholeSubtreeInvalid()
            && self.HasInvalidationSets()
            && HasComputedStyle(document, element))
            || flags.ChildNeedsStyleInvalidation()
        {
            self.InvalidateChildren(element, document);
        } else {
            self.ClearPendingNthSiblingInvalidationSets();
        }
        flags.Clear(DirtyType::ChildStyleInvalidation);
        flags.Clear(DirtyType::StyleInvalidation);
        self.Restore(checkpoint);
    }

    // cpp: style_invalidator.cc:331-347
    fn InvalidateSlotDistributedElements(&self, slot: usize, document: &StyleDocument) {
        for &node in document.Traverse(slot, StyleRelation::FlattenedAssignedNodes).AsSlice() {
            if document.DirtyFlags(node).GetStyleChangeType() != StyleChangeType::NoStyleChange
                || !IsElementNode(document, node)
            {
                continue;
            }
            if self.MatchesCurrentInvalidationSetsAsSlotted(node, document) {
                document.GetDirtyTraverser().SetNeedsStyleRecalc(node, StyleChangeType::LocalStyleChange);
            }
        }
    }
}
