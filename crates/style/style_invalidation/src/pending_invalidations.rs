// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license.
// Source ledger: comments and blank lines stripped; braces retained.
// Effective = mapped + omitted + production pending. All non-omitted
// effective source lines are mapped; omissions are listed exactly below.
// Omitted: includes/guards/access/forward/cast/allocation scaffolding,
// deleted copy/move/default destructors, GC Trace and inspector tracing.
// pending_invalidations.h: physical 101, effective 38, mapped 17,
// omitted 21, production pending 0.
// pending_invalidations.h omitted effective lines:5-6,8,10-13,15,17-18,70,72,74-76,90-92,94,99,101
// pending_invalidations.cc: physical 234, effective 189, mapped 152,
// omitted 37, production pending 0.
// pending_invalidations.cc omitted effective lines:5,7-17,19,24-25,32-33,43-47,50,56-58,60-61,152-154,161-162
// 165-166,172,234
// cpp: third_party/blink/renderer/core/css/invalidation/pending_invalidations.h
// cpp: third_party/blink/renderer/core/css/invalidation/pending_invalidations.cc
// Node style bits live on dom (Document::SetNeedsStyleInvalidation, ...); Element/Node reads go to the live
// style_contracts::style_document::StyleDocument (node = arena index). Box retains NodeInvalidationSets
// allocation identity across HashMap growth.

use style_contracts::style_document::DirtyType;
use style_contracts::style_document::StyleRelation;
use super::element::{HasComputedStyle, IsDocumentNode, IsElementNode};
use super::invalidation_set::InvalidationLists;
use super::node_invalidation_sets::{Contains, NodeInvalidationSets};
use style_contracts::values::StyleChangeType;
use style_contracts::style_document::StyleDocument;
use std::collections::HashMap;

pub type PendingInvalidationMap = HashMap<usize, Box<NodeInvalidationSets>>;
#[derive(Default)]
pub struct PendingInvalidations {
    pending_invalidation_map_: PendingInvalidationMap,
}

// cpp: pending_invalidations.cc:21-128 (node.GetDocument().GetStyleEngine()
// .PossiblyScheduleNthPseudoInvalidations(node)). StyleEngine collects and
// schedules nth sets on its own separate path; they are not admitted here.
fn PossiblyScheduleNthPseudoInvalidations(_: usize) {
    unreachable!("nth and sibling invalidation are retained on the owner's separate path")
}

impl PendingInvalidations {
    pub fn GetPendingInvalidationMap(&mut self) -> &mut PendingInvalidationMap {
        &mut self.pending_invalidation_map_
    }

    // cpp: pending_invalidations.cc:21-128
    pub fn ScheduleInvalidationSetsForNode(
        &mut self,
        invalidation_lists: &InvalidationLists,
        node: usize,
        document: &StyleDocument,
    ) {
        let mut requires_descendant_invalidation = false;
        if document.DirtyFlags(node).GetStyleChangeType() < StyleChangeType::SubtreeStyleChange {
            for set in &invalidation_lists.descendants {
                let invalidation_set = set.borrow();
                if invalidation_set.InvalidatesNth() {
                    PossiblyScheduleNthPseudoInvalidations(node);
                }
                if invalidation_set.WholeSubtreeInvalid() {
                    let subtree_root = document.Traverse(node, StyleRelation::ShadowHost).First().unwrap_or(node);
                    document.GetDirtyTraverser().SetNeedsStyleRecalc(subtree_root, StyleChangeType::SubtreeStyleChange);
                    requires_descendant_invalidation = false;
                    break;
                }
                if invalidation_set.InvalidatesSelf() && IsElementNode(document, node) {
                    document.GetDirtyTraverser().SetNeedsStyleRecalc(node, StyleChangeType::LocalStyleChange);
                }
                if !invalidation_set.IsEmpty() {
                    requires_descendant_invalidation = true;
                }
            }
            if requires_descendant_invalidation
                && IsElementNode(document, node)
                && !HasComputedStyle(document, node)
            {
                requires_descendant_invalidation = false;
            }
        }
        if !requires_descendant_invalidation && invalidation_lists.siblings.is_empty() {
            return;
        }

        let nth_only = document.Traverse(node, StyleRelation::NextSibling).First().is_none();
        let mut requires_sibling_invalidation = false;
        // Do not allocate an entry before finding a schedulable sibling set:
        // otherwise DOM removal cannot clear an orphaned entry (crbug 40257823).
        for set in &invalidation_lists.siblings {
            let invalidation_set = set.borrow();
            if nth_only && !invalidation_set.IsNthSiblingInvalidationSet() {
                continue;
            }
            let pending = self.EnsurePendingInvalidations(node);
            if Contains(pending.Siblings(), set) {
                continue;
            }
            if invalidation_set.InvalidatesNth() {
                PossiblyScheduleNthPseudoInvalidations(node);
            }
            pending.SiblingsMut().push(set.clone());
            requires_sibling_invalidation = true;
        }
        if requires_sibling_invalidation || requires_descendant_invalidation {
            document.GetDirtyTraverser().SetNeedsStyleInvalidation(node);
        }
        if !requires_descendant_invalidation {
            return;
        }
        let pending = self.EnsurePendingInvalidations(node);
        for set in &invalidation_lists.descendants {
            let invalidation_set = set.borrow();
            debug_assert!(!invalidation_set.WholeSubtreeInvalid());
            if invalidation_set.IsEmpty() || Contains(pending.Descendants(), set) {
                continue;
            }
            pending.DescendantsMut().push(set.clone());
        }
    }

    // cpp: pending_invalidations.cc:130-186
    pub fn ScheduleSiblingInvalidationsAsDescendants(
        &mut self,
        invalidation_lists: &InvalidationLists,
        scheduling_parent: usize,
        document: &StyleDocument,
    ) {
        debug_assert!(invalidation_lists.descendants.is_empty());
        if invalidation_lists.siblings.is_empty() {
            return;
        }
        let pending = self.EnsurePendingInvalidations(scheduling_parent);
        document.GetDirtyTraverser().SetNeedsStyleInvalidation(scheduling_parent);
        let subtree_root = if IsElementNode(document, scheduling_parent) {
            scheduling_parent
        } else {
            document
                .Traverse(scheduling_parent, StyleRelation::ShadowHost).First()
                .expect("scheduling parent is an element or shadow root")
        };
        for set in &invalidation_lists.siblings {
            let invalidation_set = set.borrow();
            let descendants = invalidation_set.SiblingDescendants();
            if invalidation_set.WholeSubtreeInvalid()
                || descendants.is_some_and(|d| d.borrow().WholeSubtreeInvalid())
            {
                document.GetDirtyTraverser().SetNeedsStyleRecalc(subtree_root, StyleChangeType::SubtreeStyleChange);
                return;
            }
            if invalidation_set.InvalidatesSelf() && !Contains(pending.Descendants(), set) {
                pending.DescendantsMut().push(set.clone());
            }
            if let Some(descendants) = descendants {
                if !Contains(pending.Descendants(), descendants) {
                    pending.DescendantsMut().push(descendants.clone());
                }
            }
        }
    }

    // cpp: pending_invalidations.cc:188-214
    pub fn RescheduleSiblingInvalidationsAsDescendants(
        &mut self,
        element: usize,
        document: &StyleDocument,
    ) {
        let parent = document
            .Traverse(element, StyleRelation::Parent).First()
            .expect("removed element still has its parent");
        if IsDocumentNode(document, parent) {
            return;
        }
        let Some(pending) = self.pending_invalidation_map_.get(&element) else {
            return;
        };
        if pending.Siblings().is_empty() {
            return;
        }
        let mut lists = InvalidationLists::default();
        for set in pending.Siblings() {
            lists.descendants.push(set.clone());
            if let Some(descendants) = set.borrow().SiblingDescendants() {
                lists.descendants.push(descendants.clone());
            }
        }
        self.ScheduleInvalidationSetsForNode(&lists, parent, document);
    }

    // cpp: pending_invalidations.cc:216-232
    pub fn ClearInvalidation(&mut self, node: usize, document: &StyleDocument) {
        debug_assert!(document.DirtyFlags(node).NeedsStyleInvalidation());
        self.pending_invalidation_map_.remove(&node);
        document.DirtyFlags(node).Clear(DirtyType::StyleInvalidation);
    }
    fn EnsurePendingInvalidations(&mut self, node: usize) -> &mut NodeInvalidationSets {
        self.pending_invalidation_map_.entry(node).or_default()
    }
}
