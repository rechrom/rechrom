// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/layout_selection.cc:287-337
// (LayoutSelection::Commit's SetSelectionStatus / InvalidateSelection of the
// old and new selected objects).
//! The text objects whose selection paint state changed between two
//! committed document selections, plus the caret display-item clients that
//! moved. The caret parent submits the returned IDs to Layout.
#![allow(non_snake_case)]

use foundation::StableSort;
use layout::result::{FragmentKind, PaintFragmentCursor};
use layout::values::DocumentSelection;
use std::collections::HashMap;

/// SelectionState of one text object (layout_selection.cc SelectionState).
#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectionMembership {
    Start,
    End,
    StartAndEnd,
    Inside,
}

/// Each selected text fragment's SelectionState, derived from immutable
/// logical tree order.
fn CollectSelectionMembership(
    fragment: PaintFragmentCursor<'_>,
    selection: DocumentSelection,
    output: &mut HashMap<u64, SelectionMembership>,
) {
    let (start, end) = selection.Ordered();
    let order = fragment.paint.LogicalTreeOrder();
    if matches!(
        fragment.ViewKind(),
        FragmentKind::kText | FragmentKind::kGeneratedText
    ) && order >= start.tree_order
        && order <= end.tree_order
        && fragment.ViewNodeId() != 0
    {
        let state = if order == start.tree_order && order == end.tree_order {
            SelectionMembership::StartAndEnd
        } else if order == start.tree_order {
            SelectionMembership::Start
        } else if order == end.tree_order {
            SelectionMembership::End
        } else {
            SelectionMembership::Inside
        };
        output.insert(fragment.ViewNodeId(), state);
    }
    for child in fragment.Children() {
        CollectSelectionMembership(child, selection, output);
    }
}

/// LayoutSelection::Commit's invalidation set (layout_selection.cc:287-337):
/// the objects whose selection state changed, a stable endpoint object whose
/// text offset alone moved, and the previous and current caret clients.
///
/// `fragments` is `None` while the published fragment root has no committed
/// Paint input (a synchronous edit invalidated Layout after publication);
/// Chromium defers the membership walk to the next lifecycle then, and the
/// caret endpoint owners alone are invalidated now. Sorted and deduplicated.
pub fn SelectionPaintInvalidationNodes(
    fragments: Option<PaintFragmentCursor<'_>>,
    previous_selection: Option<DocumentSelection>,
    current_selection: Option<DocumentSelection>,
    previous_caret_node: Option<u64>,
    current_caret_node: Option<u64>,
) -> Vec<u64> {
    let mut affected: Vec<u64> = [previous_caret_node, current_caret_node]
        .into_iter()
        .flatten()
        .filter(|node_id| *node_id != 0)
        .collect();
    if let Some(fragments) = fragments {
        let mut old_membership = HashMap::new();
        let mut new_membership = HashMap::new();
        if let Some(selection) = previous_selection {
            CollectSelectionMembership(fragments, selection, &mut old_membership);
        }
        if let Some(selection) = current_selection {
            CollectSelectionMembership(fragments, selection, &mut new_membership);
        }
        for node_id in old_membership.keys().chain(new_membership.keys()) {
            if old_membership.get(node_id) != new_membership.get(node_id) {
                affected.push(*node_id);
            }
        }
        if let (Some(old), Some(new)) = (previous_selection, current_selection) {
            let (old_start, old_end) = old.Ordered();
            let (new_start, new_end) = new.Ordered();
            for (old_endpoint, new_endpoint) in [(old_start, new_start), (old_end, new_end)] {
                if old_endpoint.node_id == new_endpoint.node_id
                    && old_endpoint.offset != new_endpoint.offset
                {
                    affected.push(new_endpoint.node_id);
                }
            }
        }
    }
    affected.stable_sort();
    affected.dedup();
    affected
}

pub struct SelectionPaintChange<'a> {
    pub fragments: Option<PaintFragmentCursor<'a>>,
    pub previous_selection: Option<DocumentSelection>,
    pub current_selection: Option<DocumentSelection>,
    pub previous_caret_node: Option<u64>,
    pub current_caret_node: Option<u64>,
}

// Kept: the page may substitute the selection damage calculation while
// the parent keeps the frame alive and applies invalidations after the read.
pub trait ISelectionPaintEngine {
    fn InvalidationNodes(&self, change: SelectionPaintChange<'_>) -> Vec<u64>;
}

pub struct SelectionPaintEngine;

impl ISelectionPaintEngine for SelectionPaintEngine {
    fn InvalidationNodes(&self, change: SelectionPaintChange<'_>) -> Vec<u64> {
        SelectionPaintInvalidationNodes(
            change.fragments,
            change.previous_selection,
            change.current_selection,
            change.previous_caret_node,
            change.current_caret_node,
        )
    }
}
