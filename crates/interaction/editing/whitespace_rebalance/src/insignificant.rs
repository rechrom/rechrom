// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:954-1029.
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionTree},
    text_offset_mapping,
};
use std::cmp::Ordering;
pub(super) fn DeleteInsignificant(
    ctx: &StructuralCommand,
    start: &Position<u64>,
    end: &Position<u64>,
) -> EditResult {
    if start.IsNull() || end.IsNull() || ctx.Compare(start, end) != Some(Ordering::Less) {
        return Ok(());
    }
    let mut nodes = Vec::new();
    let mut node = start.AnchorNode().copied();
    while let Some(current) = node {
        if ctx.IsText(&current) {
            nodes.push(current);
        }
        if Some(&current) == end.AnchorNode() {
            break;
        }
        node = text_offset_mapping::NextNode(ctx, &current, None);
    }
    for node in nodes {
        let from = if Some(&node) == start.AnchorNode() {
            start.ComputeOffsetInContainerNode(ctx)
        } else {
            0
        };
        let to = if Some(&node) == end.AnchorNode() {
            end.ComputeOffsetInContainerNode(ctx)
        } else {
            ctx.CharacterDataLength(&node).unwrap_or(0)
        };
        if from >= to {
            continue;
        }
        ctx.UpdateStyleAndLayout();
        let facts = ctx.NodeFacts(node);
        if !facts.has_layout {
            continue;
        }
        if facts.insignificant_text {
            ctx.Remove(node)?;
            continue;
        }
        if to > ctx.CharacterDataLength(&node).unwrap_or(0) {
            continue;
        }
        let text = ctx.OriginalPlainText(&Position::new(node, from), &Position::new(node, to))?;
        if text.is_empty() {
            ctx.DeleteText(node, from, to - from)?;
        } else {
            ctx.ReplaceText(node, from, to - from, &text)?;
        }
    }
    Ok(())
}
pub(super) fn Downstream(ctx: &StructuralCommand, position: &Position<u64>) -> EditResult {
    let next = ctx.NextPosition(position);
    let end = ctx.MostForwardCaretPosition(&next);
    DeleteInsignificant(ctx, position, &end)
}
