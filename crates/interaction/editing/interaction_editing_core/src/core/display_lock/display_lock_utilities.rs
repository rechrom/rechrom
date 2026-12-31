// Copyright 2026 The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source: core/display_lock/display_lock_utilities.cc:730-780.
use dom::Document;
use std::collections::HashSet;

/// Source temporary sets, returned to the caller solely to release its live
/// DOM read before notifying native contexts. No range/tree is retained.
pub struct SelectionChangedContexts<C> {
    pub lost: HashSet<C>,
    pub gained: HashSet<C>,
}

/// The DisplayLockContexts of `node`'s inclusive flat-tree ancestors, read
/// from the live Document (display_lock_utilities.cc:745-760).
fn InclusiveAncestorContexts(document: &Document, node: u64) -> Vec<u64> {
    document
        .FindNodeById(node)
        .map_or_else(Vec::new, |node| document.DisplayLockSelectionAncestors(node))
}

pub fn SelectionChanged(
    document: &Document,
    old_nodes: impl Iterator<Item = u64>,
    new_nodes: impl Iterator<Item = u64>,
) -> SelectionChangedContexts<u64> {
    let mut new_nodes: HashSet<_> = new_nodes.collect();
    let mut lost = HashSet::new();
    let mut gained = HashSet::new();
    for node in old_nodes {
        if new_nodes.remove(&node) {
            continue;
        }
        lost.extend(InclusiveAncestorContexts(document, node));
    }
    for node in new_nodes {
        gained.extend(InclusiveAncestorContexts(document, node));
    }
    lost.retain(|context| !gained.remove(context));
    SelectionChangedContexts { lost, gained }
}
