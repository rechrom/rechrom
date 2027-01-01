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
use interaction_query::ISelectionTextQuery;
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

fn membership(order: u64, start: u64, end: u64) -> Option<SelectionMembership> {
    if order < start || order > end {
        return None;
    }
    Some(match (order == start, order == end) {
        (true, true) => SelectionMembership::StartAndEnd,
        (true, false) => SelectionMembership::Start,
        (false, true) => SelectionMembership::End,
        (false, false) => SelectionMembership::Inside,
    })
}

/// LayoutSelection::Commit's invalidation set (layout_selection.cc:287-337):
/// the objects whose selection state changed, a stable endpoint object whose
/// text offset alone moved, and the previous and current caret clients.
///
/// If the paint input was invalidated after publication, only the caret
/// owners are invalidated until the next lifecycle.
pub fn SelectionPaintInvalidationNodes(
    text: &dyn ISelectionTextQuery,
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
    let old = previous_selection.map(|selection| selection.Ordered());
    let new = current_selection.map(|selection| selection.Ordered());
    if old.is_some() || new.is_some() {
        // Collect both states in one traversal. Split fragments can share
        // an owner. Only the last matching fragment for each range counts.
        let mut states = HashMap::new();
        let committed = text.VisitText(&mut |node, order| {
            let before = old.and_then(|(a, b)| membership(order, a.tree_order, b.tree_order));
            let after = new.and_then(|(a, b)| membership(order, a.tree_order, b.tree_order));
            if before.is_some() || after.is_some() {
                let (previous, current) = states.entry(node).or_insert((None, None));
                if before.is_some() {
                    *previous = before;
                }
                if after.is_some() {
                    *current = after;
                }
            }
        });
        if committed {
            for (node, (previous, current)) in states {
                if previous != current {
                    affected.push(node);
                }
            }
            if let (Some((a, b)), Some((c, d))) = (old, new) {
                for (from, to) in [(a, c), (b, d)] {
                    if from.node_id == to.node_id && from.offset != to.offset {
                        affected.push(to.node_id);
                    }
                }
            }
        }
    }
    affected.stable_sort();
    affected.dedup();
    affected
}

pub struct SelectionPaintChange<'a> {
    pub text: &'a dyn ISelectionTextQuery,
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
            change.text,
            change.previous_selection,
            change.current_selection,
            change.previous_caret_node,
            change.current_caret_node,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use layout::values::DocumentSelectionPosition;
    use std::cell::Cell;

    struct Text<'a>(Option<&'a [(u64, u64)]>, Cell<usize>);

    impl ISelectionTextQuery for Text<'_> {
        fn VisitText(&self, visit: &mut dyn FnMut(u64, u64)) -> bool {
            self.1.set(self.1.get() + 1);
            let Some(entries) = self.0 else { return false };
            for &(node, order) in entries {
                visit(node, order);
            }
            true
        }
    }

    fn range(start: u64, end: u64, offset: u32) -> DocumentSelection {
        let point = |node_id, offset| DocumentSelectionPosition {
            node_id,
            tree_order: node_id,
            offset,
        };
        DocumentSelection {
            anchor: point(start, 0),
            focus: point(end, offset),
        }
    }

    #[test]
    fn one_walk_handles_split_text_reversed_ranges_and_caret_owners() {
        let text = Text(
            Some(&[(1, 1), (2, 2), (2, 2), (3, 3), (4, 4), (5, 5)]),
            Cell::new(0),
        );
        let nodes = SelectionPaintInvalidationNodes(
            &text,
            Some(range(1, 4, 1)),
            Some(range(5, 2, 1)),
            Some(5),
            Some(8),
        );
        assert_eq!(nodes, [1, 2, 4, 5, 8]);
        assert_eq!(text.1.get(), 1);
    }

    #[test]
    fn offset_only_damage_waits_for_commit_but_caret_damage_does_not() {
        for (entries, expected) in [(None, vec![7]), (Some(&[][..]), vec![2, 7])] {
            let text = Text(entries, Cell::new(0));
            let nodes = SelectionPaintInvalidationNodes(
                &text,
                Some(range(2, 2, 1)),
                Some(range(2, 2, 2)),
                Some(7),
                Some(7),
            );
            assert_eq!(nodes, expected);
        }
        let text = Text(None, Cell::new(0));
        assert_eq!(
            SelectionPaintInvalidationNodes(&text, None, None, Some(7), Some(0)),
            [7]
        );
        assert_eq!(text.1.get(), 0);
    }
}
