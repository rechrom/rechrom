// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:106-117,757-866
//! and insert_text_command.cc:410-425.
use crate::WhitespaceRebalanceMode;
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand,
    },
    editing_utilities::{IsWhitespace, StringWithRebalancedWhitespace},
    position::{Position, PositionAnchorType, PositionTree},
    visible_units_paragraph::IsParagraphEdge,
};
use std::borrow::Cow;

pub(super) fn Inserted(
    command: &StructuralCommand,
    start: &Position<u64>,
    end: &Position<u64>,
    text: &[u16],
    mode: WhitespaceRebalanceMode,
) -> EditResult {
    if mode == WhitespaceRebalanceMode::All {
        return RebalanceRange(command, start, Some(end));
    }
    At(command, end)?;
    // A whitespace-only insertion belongs to a single run.
    if !text.iter().all(|unit| matches!(*unit, 0x20 | 0x09..=0x0D)) {
        At(command, start)?;
    }
    Ok(())
}

pub(super) fn At(command: &StructuralCommand, position: &Position<u64>) -> EditResult {
    RebalanceRange(command, position, None)
}

struct TextNode {
    id: u64,
    preserve_breaks: bool,
}

fn EditableText(command: &StructuralCommand, position: &Position<u64>) -> Option<TextNode> {
    command.UpdateStyleAndLayout();
    let id = position.ComputeContainerNode(command)?;
    if position.AnchorType() != PositionAnchorType::OffsetInAnchor || !command.IsText(&id) {
        return None;
    }
    let facts = command.NodeFacts(id);
    if !facts.richly_editable
        || facts.has_layout && facts.preserve_spaces
        || command.CharacterDataLength(&id).unwrap_or(0) == 0
    {
        return None;
    }
    Some(TextNode {
        id,
        preserve_breaks: facts.has_layout && facts.preserve_breaks,
    })
}

// An ordinary boundary starts with an empty range. Composition starts
// with the full inserted run. Both expand to include adjacent whitespace.
fn RebalanceRange(
    command: &StructuralCommand,
    start: &Position<u64>,
    end: Option<&Position<u64>>,
) -> EditResult {
    let Some(node) = EditableText(command, start) else {
        return Ok(());
    };
    let end = if let Some(end) = end {
        if EditableText(command, end).is_none_or(|other| other.id != node.id) {
            return Ok(());
        }
        end
    } else {
        start
    };
    // Keep the immutable UTF-16 owner across layout without holding a DOM
    // borrow. The two scans and the replacement comparison share its slice.
    let Some(data) = command.GetDocument().TextNodeData(node.id) else {
        return Ok(());
    };
    let mut upstream = start.ComputeEditingOffset(command);
    let mut downstream = end.ComputeEditingOffset(command);
    if upstream > downstream || downstream > data.len() {
        return Ok(());
    }
    let whitespace = |unit: u16| IsWhitespace(unit) && (unit != 10 || !node.preserve_breaks);
    while upstream > 0 && whitespace(data[upstream - 1]) {
        upstream -= 1;
    }
    while downstream < data.len() && whitespace(data[downstream]) {
        downstream += 1;
    }
    if upstream == downstream {
        return Ok(());
    }
    command.UpdateStyleAndLayout();
    let start_visible = command.VisibleDeepEquivalent(&Position::new(node.id, upstream));
    let end_visible = command.VisibleDeepEquivalent(&Position::new(node.id, downstream));
    let at_start = !start_visible.IsNull() && IsParagraphEdge(command, &start_visible, true);
    let at_end = !end_visible.IsNull() && IsParagraphEdge(command, &end_visible, false);
    let next_is_nonwhitespace_text = command
        .NextSibling(&node.id)
        .and_then(|next| command.GetDocument().TextNodeData(next))
        .is_some_and(|next| next.first().is_some_and(|&unit| !IsWhitespace(unit)));
    if let Cow::Owned(replacement) = StringWithRebalancedWhitespace(
        &data[upstream..downstream],
        at_start || upstream == 0,
        (at_end || downstream == data.len()) && !next_is_nonwhitespace_text,
    ) {
        command.ReplaceText(node.id, upstream, downstream - upstream, &replacement)?;
    }
    Ok(())
}
