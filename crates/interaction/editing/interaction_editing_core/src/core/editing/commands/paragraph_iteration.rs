// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! editing_commands_utilities.cc:487-542 and editing_utilities.cc:1049-1094.
//! Shared by block formatting, composite paragraph moves and list edits.
use super::structural_editing_context::{StructuralCommand, StructuralPositionQuery as Q};
use crate::core::editing::position::{Position, PositionDOM as _, PositionTree as _};
use std::cmp::Ordering;

pub fn EnclosingTableCell(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    let mut node = p.ComputeContainerNode(c);
    while let Some(n) = node {
        if c.NodeFacts(n).table_cell {
            return Some(n);
        }
        node = c.Parent(&n);
    }
    None
}
/// editing_commands_utilities.cc:487-542; editing_utilities.cc:1049-1094.
pub fn SelectionForParagraphIteration(
    c: &StructuralCommand,
    mut start: Position<u64>,
    mut end: Position<u64>,
) -> (Position<u64>, Position<u64>) {
    let upstream = c.QueryPosition(&end, Q::Backward);
    if upstream
        .AnchorNode()
        .is_some_and(|n| c.IsDisplayInsideTable(n))
        && upstream.AtLastEditingPositionForNode(c)
    {
        if let (Some(table), Some(node)) = (upstream.AnchorNode(), start.AnchorNode()) {
            if crate::core::editing::text_offset_mapping::IsDescendantOf(c, node, table) {
                let previous = c.QueryPosition(&end, Q::PreviousWithinEditable);
                end = if previous.IsNull() {
                    start.clone()
                } else {
                    previous
                };
            }
        }
    }
    let downstream = c.QueryPosition(&start, Q::Forward);
    if downstream
        .AnchorNode()
        .is_some_and(|n| c.IsDisplayInsideTable(n))
        && downstream.AtFirstEditingPositionForNode(c)
    {
        if let (Some(table), Some(node)) = (downstream.AnchorNode(), end.AnchorNode()) {
            if crate::core::editing::text_offset_mapping::IsDescendantOf(c, node, table) {
                let next = c.QueryPosition(&start, Q::NextWithinEditable);
                start = if next.IsNull() { end.clone() } else { next };
            }
        }
    }
    (start, end)
}
pub fn Ordered(c: &StructuralCommand, a: &Position<u64>, b: &Position<u64>) -> bool {
    c.Compare(a, b).is_some_and(|o| o != Ordering::Greater)
}
