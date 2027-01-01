// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:1277-1373,1498-1577.
use crate::{
    cleanup::{CleanupAfterDeletion, Track, VisibleTracked},
    ParagraphCloneContext, ParagraphMoveResult,
};
use interaction_editing_core::core::editing::{
    commands::{
        composite_edit_command::{InsertAfter, InsertNodeAt},
        paragraph_editing_context::{EditResult, EditingAborted},
        structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionDOM, PositionTree},
    text_offset_mapping::{IsDescendantOf, NextSkippingChildren},
};
/// composite_edit_command.cc:1277-1373.
fn CloneParagraphUnderNewElement(
    c: &StructuralCommand,
    start: &Position<u64>,
    end: &Position<u64>,
    mut outer: u64,
    block: u64,
) -> EditResult {
    let start_node = *start.AnchorNode().ok_or(EditingAborted)?;
    let end_node = *end.AnchorNode().ok_or(EditingAborted)?;
    let mut last = if c.RootEditable(outer) == Some(outer) {
        block
    } else {
        let clone = c.CloneNode(outer, c.IsDisplayInsideTable(&outer))?;
        c.Append(clone, block)?;
        clone
    };
    if start_node != outer && c.IsElement(last) && IsDescendantOf(c, &start_node, &outer) {
        let mut ancestors = Vec::new();
        let mut runner = Some(start_node);
        while let Some(node) = runner.filter(|n| *n != outer) {
            ancestors.push(node);
            runner = c.Parent(&node);
        }
        for node in ancestors.into_iter().rev() {
            let clone = c.CloneNode(node, c.IsDisplayInsideTable(&node))?;
            c.Append(clone, last)?;
            last = clone;
        }
    }
    if !c.IsConnected(&outer) {
        return Ok(());
    }
    if start_node != end_node && !IsDescendantOf(c, &start_node, &end_node) {
        while !IsDescendantOf(c, &end_node, &outer) {
            let Some(parent) = c.Parent(&outer) else {
                return Ok(());
            };
            outer = parent;
        }
        let mut start_node = start_node;
        let mut runner = NextSkippingChildren(c, &start_node, Some(&outer));
        while let Some(node) = runner {
            while c.Parent(&start_node) != c.Parent(&node) {
                start_node = c.Parent(&start_node).ok_or(EditingAborted)?;
                last = c.Parent(&last).ok_or(EditingAborted)?;
            }
            if c.Parent(&last).is_none() {
                return Ok(());
            }
            let clone = c.CloneNode(node, true)?;
            InsertAfter(c, clone, last)?;
            last = clone;
            if node == end_node || IsDescendantOf(c, &end_node, &node) {
                break;
            }
            runner = NextSkippingChildren(c, &node, Some(&outer));
        }
    }
    Ok(())
}
/// composite_edit_command.cc:1498-1577. Cloning and source deletion are kept in
/// this order: moving the original children is not an equivalent operation.
pub(super) fn Move(context: ParagraphCloneContext<'_>) -> ParagraphMoveResult {
    let ParagraphCloneContext {
        command: c,
        start,
        end,
        block,
        outer,
    } = context;
    if start.IsNull() || end.IsNull() {
        return Err(EditingAborted);
    }
    let before = c.PreviousPosition(start);
    let after = c.NextPosition(end);
    let before = Track(c, before)?;
    let after = Track(c, after)?;
    let from = c.MostForwardCaretPosition(start);
    let mut to = if start == end {
        from.clone()
    } else {
        c.MostBackwardCaretPosition(end)
    };
    if c.Compare(&from, &to) == Some(std::cmp::Ordering::Greater) {
        to = from.clone();
    }
    CloneParagraphUnderNewElement(c, &from, &to, outer, block)?;
    c.SetEndingRange(&from, &to);
    let caret = c.DeleteSelection((from, to), Default::default())?;
    CleanupAfterDeletion(c, &caret, None)?;
    c.UpdateStyleAndLayout();
    let before = VisibleTracked(c, &before);
    let after = VisibleTracked(c, &after);
    if !before.IsNull()
        && before
            .AnchorNode()
            .is_some_and(|n| !c.IsDisplayInsideTable(n))
        && ((!c.IsStartOfParagraph(&before) && !c.IsEndOfParagraph(&before)) || before == after)
    {
        let br = c.CreateElement("br")?;
        InsertNodeAt(c, br, &before)?;
    }
    Ok(())
}
