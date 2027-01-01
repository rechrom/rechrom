// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:1434-1490,1498-1577,1840-1990.
//! Both cloning and fragment transfer track the neighboring visible positions
//! across source deletion. They differ in which neighbors are eligible.
use dom::DOMRangeHandle;
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::{EditResult, EditingAborted},
        replace_selection_command,
        structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionTree},
    text_offset_mapping::IsDescendantOf,
};
pub(super) fn Track(c: &StructuralCommand, p: Position<u64>) -> EditResult<Option<DOMRangeHandle>> {
    if p.IsNull() {
        Ok(None)
    } else {
        c.Track(&p).map(Some)
    }
}
pub(super) fn VisibleTracked(
    c: &StructuralCommand,
    tracked: &Option<DOMRangeHandle>,
) -> Position<u64> {
    tracked.as_ref().map_or_else(Position::default, |p| {
        c.VisibleDeepEquivalent(&c.Tracked(p))
    })
}
/// composite_edit_command.cc:1434-1490, DOM-position overload.
pub(super) fn CleanupAfterDeletion(
    c: &StructuralCommand,
    caret: &Position<u64>,
    destination: Option<&Position<u64>>,
) -> EditResult {
    c.UpdateStyleAndLayout();
    if destination.is_some_and(|p| p == caret)
        || !c.IsStartOfParagraph(caret)
        || !c.IsEndOfParagraph(caret)
    {
        return Ok(());
    }
    let position = c.MostForwardCaretPosition(caret);
    let Some(node) = position.AnchorNode().copied() else {
        return Ok(());
    };
    if let Some(destination) = destination.and_then(|p| p.AnchorNode()) {
        if *destination == node {
            return Err(EditingAborted);
        }
        if IsDescendantOf(c, destination, &node) {
            return Ok(());
        }
    }
    if c.Tag(node, "br") {
        replace_selection_command::RemoveNodeAndPruneAncestors(c, node)
    } else if c.NodeFacts(node).block {
        // A null destination renders in the same position. Preserve that
        // source prune branch, including protection for an editable root.
        if !destination.is_some_and(|dest| c.RendersInDifferentPosition(&position, dest)) {
            replace_selection_command::PruneAncestors(c, Some(node))
        } else {
            replace_selection_command::RemoveNodeAndPruneAncestors(c, node)
        }
    } else if c.LineBreakExistsAtVisiblePosition(&position) {
        if c.CharacterDataLength(&node) == Some(1) {
            replace_selection_command::RemoveNodeAndPruneAncestors(c, node)
        } else {
            c.DeleteText(node, position.ComputeOffsetInContainerNode(c), 1)
        }
    } else {
        Ok(())
    }
}
