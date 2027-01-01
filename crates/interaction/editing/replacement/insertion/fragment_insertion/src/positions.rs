//! Positions at the boundary of an inserted fragment.
//! Chromium replace_selection_command.cc:154-191,1314-1336,2071-2094.
pub(super) use interaction_editing_core::core::editing::{
    commands::composite_edit_command::{
        PositionAvoidingSpecialElementBoundary, PositionOutsideTabSpan, RemovePlaceholderAt,
    },
    editing_utilities::ComputePlaceholderToCollapseAt,
};
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionDOM, PositionTree},
};

/// editing_utilities.cc:1227-1244, used by replace_selection_command.cc:1314-1336.
pub fn ElementToSplitToAvoidPastingIntoInlineElementsWithStyle(
    ctx: &StructuralCommand,
    p: &Position<u64>,
) -> EditResult<Option<u64>> {
    if !style::editing_style::ENABLED {
        return Ok(None);
    }
    let stop = ctx.EnclosingBlock(p);
    let root = p
        .ComputeContainerNode(ctx)
        .and_then(|n| ctx.RootEditable(n));
    let mut node = p.ComputeContainerNode(ctx);
    let mut highest = None;
    while let Some(n) = node.filter(|n| Some(*n) != stop) {
        if (root.is_none() || ctx.Editable(n)) && ctx.IsStyledInlineHTMLElement(n)? {
            highest = Some(n);
        }
        if Some(n) == root {
            break;
        }
        node = ctx.Parent(&n);
    }
    Ok(highest)
}
/// replace_selection_command.cc:2071-2094.
pub fn ShouldRemoveEndBR(ctx: &StructuralCommand, node: u64, original: &Position<u64>) -> bool {
    if !ctx.IsConnected(&node) {
        return false;
    }
    let visible = ctx.VisibleDeepEquivalent(&Position::BeforeNode(node));
    if ctx.PreviousPosition(&visible) == *original {
        return false;
    }
    if !ctx.InNoQuirksMode() && ctx.IsEndOfBlock(&visible) && !ctx.IsStartOfParagraph(&visible) {
        return true;
    }
    ctx.IsStartOfParagraph(&visible) && ctx.IsEndOfParagraph(&visible)
}
pub fn PositionAvoidingPrecedingNodes(c: &StructuralCommand, p: &Position<u64>) -> Position<u64> {
    let mut p = p.clone();
    if p.AnchorNode().is_none_or(|n| c.EditingIgnoresContent(n)) {
        return p;
    }
    let block = c.EnclosingBlock(&p);
    while p.ComputeContainerNode(c) != block {
        if c.RawLineBreakExists(&p) {
            break;
        }
        let Some(container) = p.ComputeContainerNode(c).filter(|n| c.Parent(n).is_some()) else {
            break;
        };
        let next = Position::AfterNode(container).ToOffsetInAnchor(c);
        if next == p
            || c.EnclosingBlock(&next) != block
            || c.VisibleDeepEquivalent(&p) != c.VisibleDeepEquivalent(&next)
        {
            break;
        }
        p = next;
    }
    p
}
