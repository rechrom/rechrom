// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/css/check_pseudo_has_argument_context.h
// cpp: third_party/blink/renderer/core/css/check_pseudo_has_cache_scope.h
// cpp: third_party/blink/renderer/core/css/check_pseudo_has_fast_reject_filter.h
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//
// The `:has()` argument facts, argument traversal, per-check result cache and
// fast-reject filter SelectorChecker::CheckPseudoHas drives. Elements are the
// live dom arena indices; the traversal reads the DOM through SelectorDocument.
#![allow(non_snake_case)]

use style_contracts::style_document::StyleRelation;
use crate::css_selector::{CSSSelectorComplex, MatchType, RelationType};
use crate::selector_document::SelectorDocument;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

// cpp: check_pseudo_has_argument_context.h:91-297 CheckPseudoHasArgumentContext.
pub struct CheckPseudoHasArgumentContext {
    relation: RelationType,
    depth: i32,
    adjacent: i32,
    sibling_right: bool,
    sibling_between: bool,
    shadow: bool,
    hashes: HashSet<u32>,
}
impl CheckPseudoHasArgumentContext {
    pub fn new(selector: CSSSelectorComplex<'_>, shadow: bool) -> Self {
        let mut result = Self {
            relation: RelationType::kSubSelector,
            depth: 0,
            adjacent: 0,
            sibling_right: false,
            sibling_between: false,
            shadow,
            hashes: HashSet::new(),
        };
        let mut child_seen = false;
        let mut sibling_left = false;
        for simple in selector.SimpleSelectors() {
            match simple.Match() {
                MatchType::kId => {
                    result.hashes.insert(simple.Value().Hash().wrapping_mul(17));
                }
                MatchType::kClass => {
                    result.hashes.insert(simple.Value().Hash().wrapping_mul(19));
                }
                MatchType::kTag => {
                    result
                        .hashes
                        .insert(simple.TagQName().LocalName().Hash().wrapping_mul(13));
                }
                _ => {}
            }
            use RelationType::*;
            let relation = simple.Relation();
            match relation {
                kRelativeChild | kChild => {
                    if relation == kRelativeChild {
                        result.relation = relation;
                    }
                    if sibling_left {
                        result.sibling_between = true;
                        sibling_left = false;
                    }
                    child_seen = true;
                    if result.depth != i32::MAX {
                        result.depth += 1;
                    }
                    result.adjacent = 0;
                }
                kRelativeDescendant | kDescendant => {
                    if relation == kRelativeDescendant {
                        result.relation = relation;
                    }
                    if sibling_left {
                        result.sibling_between = true;
                        sibling_left = false;
                    }
                    child_seen = true;
                    result.depth = i32::MAX;
                    result.adjacent = 0;
                }
                kRelativeDirectAdjacent | kDirectAdjacent => {
                    if relation == kRelativeDirectAdjacent {
                        result.relation = relation;
                    }
                    if child_seen {
                        sibling_left = true;
                    } else {
                        result.sibling_right = true;
                    }
                    if result.adjacent != i32::MAX {
                        result.adjacent += 1;
                    }
                }
                kRelativeIndirectAdjacent | kIndirectAdjacent => {
                    if relation == kRelativeIndirectAdjacent {
                        result.relation = relation;
                    }
                    if child_seen {
                        sibling_left = true;
                    } else {
                        result.sibling_right = true;
                    }
                    result.adjacent = i32::MAX;
                }
                _ => {}
            }
        }
        result
    }
    // cpp: CheckPseudoHasArgumentContext::TraversalScope is kInvalidShadowTreeTraversal.
    pub fn InvalidShadowTraversal(&self) -> bool {
        self.shadow
            && !matches!(
                self.relation,
                RelationType::kRelativeChild | RelationType::kRelativeDescendant
            )
    }
    pub fn LeftmostRelation(&self) -> RelationType {
        self.relation
    }
    pub fn DepthLimit(&self) -> i32 {
        self.depth
    }
    pub fn DepthFixed(&self) -> bool {
        self.depth != i32::MAX
    }
    pub fn AdjacentDistanceLimit(&self) -> i32 {
        self.adjacent
    }
    pub fn AdjacentDistanceFixed(&self) -> bool {
        self.adjacent != i32::MAX
    }
    pub fn SiblingCombinatorAtRightmost(&self) -> bool {
        self.sibling_right
    }
    pub fn SiblingCombinatorBetweenChildOrDescendantCombinator(&self) -> bool {
        self.sibling_between
    }
    pub fn GetSiblingsAffectedByHasFlags(&self) -> u8 {
        if self.adjacent == 0 {
            0
        } else if self.depth == 0 {
            1
        } else {
            2
        }
    }
}

// cpp: check_pseudo_has_argument_context.h:338-360
// CheckPseudoHasArgumentTraversalIterator: argument candidates in reverse
// tree order with their depth from the :has() anchor.
pub struct CheckPseudoHasArgumentTraversalIterator {
    nodes: Vec<(usize, i32)>,
    position: usize,
}
impl CheckPseudoHasArgumentTraversalIterator {
    pub fn new(
        document: &SelectorDocument<'_>,
        anchor: usize,
        context: &CheckPseudoHasArgumentContext,
    ) -> Self {
        fn walk(
            document: &SelectorDocument<'_>,
            index: usize,
            depth: i32,
            limit: i32,
            out: &mut Vec<(usize, i32)>,
        ) {
            out.push((index, depth));
            if depth < limit {
                for &child in document.document().Traverse(index, StyleRelation::Children).AsSlice() {
                    if document.AsElement(child).is_some() {
                        walk(document, child, depth + 1, limit, out);
                    }
                }
            }
        }
        let mut nodes = vec![];
        if context.adjacent == 0 {
            for &child in document.document().Traverse(anchor, StyleRelation::Children).AsSlice() {
                if document.AsElement(child).is_some() {
                    walk(document, child, 1, context.depth, &mut nodes);
                }
            }
        } else {
            let mut distance = 1;
            let mut current = document.NextSibling(&anchor);
            while let Some(v) = current {
                if context.adjacent == i32::MAX || distance == context.adjacent {
                    walk(document, v, 0, context.depth, &mut nodes);
                } else {
                    nodes.push((v, 0));
                }
                if distance == context.adjacent {
                    break;
                }
                current = document.NextSibling(&v);
                distance += 1;
            }
        }
        nodes.reverse();
        Self { nodes, position: 0 }
    }
    pub fn CurrentElement(&self) -> Option<usize> {
        self.nodes.get(self.position).map(|v| v.0)
    }
    pub fn CurrentDepth(&self) -> i32 {
        self.nodes[self.position].1
    }
    // cpp: CheckPseudoHasArgumentTraversalIterator::operator++.
    pub fn Next(&mut self) {
        self.position += 1;
    }
}

// cpp: check_pseudo_has_cache_scope.h:241-290 CheckPseudoHasCacheScope::Context.
// Result bits: 1 = checked, 2 = matched.
pub struct CheckPseudoHasCacheScopeContext {
    results: RefCell<HashMap<usize, u8>>,
    hashes: HashSet<u32>,
}
impl CheckPseudoHasCacheScopeContext {
    pub fn new(context: &CheckPseudoHasArgumentContext) -> Self {
        Self {
            results: RefCell::new(HashMap::new()),
            hashes: context.hashes.clone(),
        }
    }
    pub fn CacheAllowed(&self) -> bool {
        true
    }
    pub fn GetResult(&self, e: &usize) -> u8 {
        self.results.borrow().get(e).copied().unwrap_or(0)
    }
    pub fn AlreadyChecked(&self, e: &usize) -> bool {
        self.GetResult(e) & 1 != 0
    }
    pub fn SetChecked(&self, e: &usize) {
        *self.results.borrow_mut().entry(*e).or_default() |= 1;
    }
    pub fn SetMatchedAndGetOldResult(&self, e: &usize) -> u8 {
        let mut results = self.results.borrow_mut();
        let old = results.get(e).copied().unwrap_or(0);
        *results.entry(*e).or_default() |= 3;
        old
    }
    pub fn SetAllTraversedElementsAsChecked(&self, last: &usize, _depth: i32) {
        self.SetChecked(last);
    }
    pub fn EnsureFastRejectFilter(&self, _e: &usize) -> (CheckPseudoHasFastRejectFilter, bool) {
        (
            CheckPseudoHasFastRejectFilter {
                allocated: Cell::new(false),
                hashes: RefCell::new(HashSet::new()),
            },
            true,
        )
    }
}

// cpp: check_pseudo_has_fast_reject_filter.h:38-58 CheckPseudoHasFastRejectFilter.
pub struct CheckPseudoHasFastRejectFilter {
    allocated: Cell<bool>,
    hashes: RefCell<HashSet<u32>>,
}
impl CheckPseudoHasFastRejectFilter {
    pub fn BloomFilterAllocated(&self) -> bool {
        self.allocated.get()
    }
    pub fn AllocateBloomFilter(&self) {
        self.allocated.set(true);
    }
    pub fn AddElementIdentifierHashes(&self, document: &SelectorDocument<'_>, e: &usize) {
        document.HasIdentifierHashes(*e, &mut self.hashes.borrow_mut());
    }
    pub fn FastReject(&self, context: &CheckPseudoHasArgumentContext) -> bool {
        !context.hashes.is_subset(&self.hashes.borrow())
    }
}

// cpp: check_pseudo_has_cache_scope.h:224-310 CheckPseudoHasCacheScope for selector
// checking: marks the Document as in :has() checking for its lifetime.
pub(crate) struct CheckPseudoHasCacheScope<'a, 'd> {
    document: &'a SelectorDocument<'d>,
}
impl<'a, 'd> CheckPseudoHasCacheScope<'a, 'd> {
    pub(crate) fn new(document: &'a SelectorDocument<'d>) -> Self {
        document.EnterPseudoHasChecking();
        Self { document }
    }
}
impl Drop for CheckPseudoHasCacheScope<'_, '_> {
    fn drop(&mut self) {
        self.document.ExitPseudoHasChecking();
    }
}
