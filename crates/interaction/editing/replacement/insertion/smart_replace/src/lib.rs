//! Smart replacement inserts trailing space before it rechecks the leading edge.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! replace_selection_command.cc:2097-2212.
#![allow(non_snake_case)]

mod characters;
use characters::IsCharacterSmartReplaceExempt;
use interaction_editing_core::core::editing::{
    commands::{
        composite_edit_command::InsertNodeAt,
        paragraph_editing_context::{EditResult, EditingAborted},
        replace_selection_command::ReplacementRange,
        structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionTree},
};

// Kept: an embedder can replace smart boundary spacing without replacing
// fragment insertion, selection tracking or undo.
pub trait ISmartReplaceEngine {
    fn AddSpaces(&self, command: &StructuralCommand, range: &mut ReplacementRange) -> EditResult;
}

pub struct SmartReplaceEngine;

fn CreateSpace(command: &StructuralCommand, space: u16) -> EditResult<u64> {
    let document = command.GetDocument();
    let node = document.CreateText(&[space]);
    document.Exists(node).then_some(node).ok_or(EditingAborted)
}

impl ISmartReplaceEngine for SmartReplaceEngine {
    fn AddSpaces(&self, c: &StructuralCommand, range: &mut ReplacementRange) -> EditResult {
        c.UpdateStyleAndLayout();
        let visible_end = c.VisibleDeepEquivalent(&range.end);
        let upstream = c.MostBackwardCaretPosition(&visible_end);
        let mut end_node = upstream.ComputeNodeBeforePosition(c);
        let mut end_offset = end_node
            .filter(|n| c.IsText(n))
            .and_then(|n| c.CharacterDataLength(&n))
            .unwrap_or(0);
        if upstream.IsOffsetInAnchor() {
            end_node = upstream.ComputeContainerNode(c);
            end_offset = upstream.ComputeOffsetInContainerNode(c);
        }
        let needs_trailing = !c.IsEndOfParagraph(&visible_end)
            && !IsCharacterSmartReplaceExempt(
                c.CharacterCodePointAtBoundary(&visible_end, false),
                false,
                c.SmartReplaceUsesMacCharacterSets(),
            );
        if let Some(node) = end_node.filter(|_| needs_trailing) {
            let facts = c.NodeFacts(node);
            let space = if facts.has_layout && facts.preserve_spaces {
                0x20
            } else {
                0xA0
            };
            if c.IsText(&node) {
                c.InsertText(node, end_offset, &[space])?;
                if range.end.ComputeContainerNode(c) == Some(node) {
                    range.end = Position::new(node, range.end.ComputeOffsetInContainerNode(c) + 1);
                }
            } else {
                let text = CreateSpace(c, space)?;
                InsertNodeAt(c, text, &Position::AfterNode(node))?;
                range.end = Position::LastPositionInNode(c, &text);
            }
        }
        c.UpdateStyleAndLayout();
        let visible_start = c.VisibleDeepEquivalent(&range.start);
        let downstream = c.MostForwardCaretPosition(&visible_start);
        let mut start_node = downstream.ComputeNodeAfterPosition(c);
        let mut start_offset = 0;
        if downstream.IsOffsetInAnchor() {
            start_node = downstream.ComputeContainerNode(c);
            start_offset = downstream.ComputeOffsetInContainerNode(c);
        }
        let needs_leading = !c.IsStartOfParagraph(&visible_start)
            && !IsCharacterSmartReplaceExempt(
                c.CharacterCodePointAtBoundary(&visible_start, true),
                true,
                c.SmartReplaceUsesMacCharacterSets(),
            );
        if let Some(node) = start_node.filter(|_| needs_leading) {
            let facts = c.NodeFacts(node);
            let space = if facts.has_layout && facts.preserve_spaces {
                0x20
            } else {
                0xA0
            };
            if c.IsText(&node) {
                c.InsertText(node, start_offset, &[space])?;
                if range.end.ComputeContainerNode(c) == Some(node)
                    && range.end.ComputeOffsetInContainerNode(c) != 0
                {
                    range.end = Position::new(node, range.end.ComputeOffsetInContainerNode(c) + 1);
                }
            } else {
                let text = CreateSpace(c, space)?;
                c.InsertBefore(text, node)?;
                range.start = Position::FirstPositionInNode(text);
            }
        }
        Ok(())
    }
}
