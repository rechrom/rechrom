// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source core/editing/editing_utilities.h:312; editing_utilities.cc:1469-1491.
use crate::core::editing::commands::structural_editing_context::StructuralCommand;
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};
use super::{
    position::{Position, PositionTree},
};

pub fn ComputePlaceholderToCollapseAt(
    c: &StructuralCommand,
    p: &Position<u64>,
) -> Position<u64> {
    let downstream = c.MostForwardCaretPosition(p);
    if c.RawLineBreakExists(&downstream)
        && c.IsEndOfBlock(p)
        && c.IsStartOfParagraph(p)
    {
        downstream
    } else {
        Position::default()
    }
}


// Source editing_utilities.h:167,176; editing_utilities.cc:1132-1135,1534-1541.
pub fn IsMailQuote(ctx: &StructuralCommand, node: u64) -> bool {
    ctx.Tag(node, "blockquote") && ctx.AttributeEquals(node, "type", "cite")
}
pub fn IsList(ctx: &StructuralCommand, node: u64) -> bool {
    ctx.Tag(node, "ul") || ctx.Tag(node, "ol")
}

/// editing_utilities.h:310-311; editing_utilities.cc:1493-1532.
/// Text siblings use the same source position
/// fixup before their original native node is removed.
pub fn ComputePositionForNodeRemoval<C: PositionTree<Node = u64>>(
    c: &C,
    p: &Position<u64>,
    node: u64,
) -> Position<u64> {
    use crate::core::editing::{position::PositionAnchorType, text_offset_mapping::IsDescendantOf};
    let Some(anchor) = p.AnchorNode() else {
        return p.clone();
    };
    if p.AnchorType() == PositionAnchorType::OffsetInAnchor
        && p.ComputeContainerNode(c) == c.Parent(&node)
        && p.ComputeOffsetInContainerNode(c) > c.NodeIndex(&node)
    {
        return Position::new(*anchor, p.ComputeOffsetInContainerNode(c) - 1);
    }
    if *anchor == node || IsDescendantOf(c, anchor, &node) {
        Position::BeforeNode(node).ToOffsetInAnchor(c)
    } else {
        p.clone()
    }
}

// Source editing_utilities.h:371-383; editing_utilities.cc:120-149,1018-1036.
pub fn IsWhitespace(unit: u16) -> bool {
    matches!(unit, 0xA0 | 0x20 | 0x0A | 0x09)
}
pub fn IsCollapsibleWhitespace(unit: u16) -> bool {
    matches!(unit, 0x20 | 0x0A)
}
pub fn StringWithRebalancedWhitespace(
    text: &[u16],
    start_of_paragraph: bool,
    nbsp_before_end: bool,
) -> std::borrow::Cow<'_, [u16]> {
    // Borrow unchanged runs in both serialization and live editing. A
    // replacement is always the same UTF-16 length as the source.
    let mut output = std::borrow::Cow::Borrowed(text);
    let mut previous = 0;
    for (index, &unit) in text.iter().enumerate() {
        let next = if !IsWhitespace(unit) {
            unit
        } else if (index == 0 && start_of_paragraph) || (index + 1 == text.len() && nbsp_before_end)
        {
            0xA0
        } else if previous == 0x20 {
            0xA0
        } else if previous == 0xA0 {
            0x20
        } else if text.get(index + 1).is_some_and(|unit| IsWhitespace(*unit)) {
            0xA0
        } else {
            0x20
        };
        if next != unit {
            output.to_mut()[index] = next;
        }
        previous = next;
    }
    output
}

/// A DOMSelection endpoint as its DOM boundary point (Position::
/// ToOffsetInAnchor over the live Document).
fn DOMSelectionBoundaryPoint(
    document: &dom::Document,
    position: layout::values::EditingPosition,
) -> Option<dom::DOMBoundaryPoint> {
    use layout::values::EditingPositionAnchorType;
    let node_id = position.node_id?;
    let index = document.FindNodeById(node_id)?;
    match position.anchor {
        EditingPositionAnchorType::OffsetInAnchor => Some(dom::DOMBoundaryPoint {
            node_id,
            offset: position.offset,
        }),
        EditingPositionAnchorType::BeforeAnchor | EditingPositionAnchorType::AfterAnchor => {
            let parent = document.Node(index).Parent()?;
            let child = document
                .Node(parent)
                .Children()
                .iter()
                .position(|&child| child == index)?;
            Some(dom::DOMBoundaryPoint {
                node_id: document.Node(parent).Id(),
                offset: child + usize::from(position.anchor == EditingPositionAnchorType::AfterAnchor),
            })
        }
        EditingPositionAnchorType::AfterChildren => Some(dom::DOMBoundaryPoint {
            node_id,
            offset: document.Node(index).Children().len(),
        }),
    }
}

// Source: selection_controller.cc:172-185 (IsEditableBoxEmpty's
// TextAreaEmptyPlaceholderBreak branch): EnclosingTextControl(node)->
// InnerEditorValue().empty(), walking `node`'s ancestors across shadow hosts
// to its text control; None when it has none.
pub fn EnclosingTextControlInnerEditorValueIsEmpty(
    document: &dom::Document,
    node: usize,
) -> Option<bool> {
    let mut i = node;
    loop {
        if document.TextControlInnerEditorElement(i).is_some() {
            return Some(document.TextControlInnerEditorValue(i).is_empty());
        }
        i = document.Node(i).Parent().or_else(|| document.OwnerShadowHost(i))?;
    }
}

// Source: selection_controller.cc:936-937: the visible position's anchor
// node IsDescendantOf the URL element, walked on the flat tree its
// PositionInFlatTree anchors are in.
pub fn IsFlatTreeDescendantOf(document: &dom::Document, node: usize, ancestor: usize) -> bool {
    let mut child = node;
    while let Some(next) = document.FlatTreeParent(child) {
        if next == ancestor {
            return true;
        }
        child = next;
    }
    false
}

// Source: editing_utilities.cc IsNodeFullyContained: the range's start is at
// or before Position::BeforeNode(node) and Position::AfterNode(node) is at or
// before its end. The range is the frame selection's normalized DOM range
// (mouse_event_manager.cc:541-639, HandleMouseFocus).
pub fn IsNodeFullyContainedInDOMSelection(
    document: &dom::Document,
    selection: &layout::values::DOMSelection,
    node: usize,
) -> bool {
    use std::cmp::Ordering;
    let Some(parent) = document.Node(node).Parent() else {
        return false;
    };
    let Some(child) = document.Node(parent).Children().iter().position(|&child| child == node)
    else {
        return false;
    };
    let (Some(anchor), Some(focus)) = (
        DOMSelectionBoundaryPoint(document, selection.anchor),
        DOMSelectionBoundaryPoint(document, selection.focus),
    ) else {
        return false;
    };
    let (start, end) =
        if document.CompareBoundaryPoints(anchor, focus).ok() == Some(Ordering::Greater) {
            (focus, anchor)
        } else {
            (anchor, focus)
        };
    let parent_id = document.Node(parent).Id();
    let before = dom::DOMBoundaryPoint { node_id: parent_id, offset: child };
    let after = dom::DOMBoundaryPoint { node_id: parent_id, offset: child + 1 };
    document
        .CompareBoundaryPoints(start, before)
        .is_ok_and(|order| order != Ordering::Greater)
        && document
            .CompareBoundaryPoints(after, end)
            .is_ok_and(|order| order != Ordering::Greater)
}

#[cfg(test)]
mod whitespace_tests {
    use super::StringWithRebalancedWhitespace;
    use std::borrow::Cow;

    #[test]
    fn unchanged_runs_retain_the_source_buffer() {
        for text in ["中 🙂", " ", "\u{a0} ", "a\u{a0} b"] {
            let units: Vec<_> = text.encode_utf16().collect();
            let result = StringWithRebalancedWhitespace(&units, false, false);
            assert!(matches!(result, Cow::Borrowed(_)));
            assert_eq!(result.as_ptr(), units.as_ptr());
        }
    }

    #[test]
    fn rebalancing_preserves_utf16_offsets_and_the_source() {
        let units: Vec<_> = " 中  🙂 ".encode_utf16().collect();
        let result = StringWithRebalancedWhitespace(&units, true, true);
        assert!(matches!(result, Cow::Owned(_)));
        assert_eq!(result.len(), units.len());
        assert_eq!(String::from_utf16(&result).unwrap(), "\u{a0}中\u{a0} 🙂\u{a0}");
        assert_eq!(String::from_utf16(&units).unwrap(), " 中  🙂 ");
    }
}
