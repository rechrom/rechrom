// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15, third_party/blink/renderer/core/editing/commands/.
use interaction_editing_core::core::editing::{
    commands::structural_editing_context::{
        Ancestor, ParentAfter, ParentBefore, StructuralCommand,
    },
    editing_utilities::{IsCollapsibleWhitespace, IsMailQuote},
    position::{Position, PositionTree},
};
// Source editing_commands_utilities.cc:306-384.
pub(super) fn IsSpace(unit: u16, non_collapsible: bool) -> bool {
    if non_collapsible {
        foundation::unicode::IsSpaceOrNewline(unit) || unit == 0xa0
    } else {
        IsCollapsibleWhitespace(unit)
    }
}
fn PreviousCharacter(ctx: &StructuralCommand, position: &Position<u64>) -> Position<u64> {
    let Some(anchor) = position.AnchorNode() else {
        return Position::default();
    };
    let root = ctx.RootEditable(*anchor);
    let start_line = ctx.IsStartOfLine(position);
    let rendered = ctx.IsVisuallyEquivalentCandidate(position);
    let mut current = position.clone();
    while !current.AtStartOfTree(ctx) {
        let previous = current.PreviousCodeUnitPosition(ctx);
        if previous == current || previous.IsNull() {
            break;
        }
        current = previous;
        if current
            .AnchorNode()
            .and_then(|node| ctx.RootEditable(*node))
            != root
        {
            return position.clone();
        }
        if if start_line || !rendered {
            ctx.IsVisuallyEquivalentCandidate(&current)
        } else {
            ctx.RendersInDifferentPosition(position, &current)
        } {
            return current;
        }
    }
    position.clone()
}
pub(super) fn LeadingCollapsibleWhitespacePosition(
    ctx: &StructuralCommand,
    position: &Position<u64>,
    non_collapsible: bool,
) -> Position<u64> {
    if position.IsNull()
        || ctx
            .MostBackwardCaretPosition(position)
            .AnchorNode()
            .is_some_and(|node| ctx.Tag(*node, "br"))
    {
        return Position::default();
    }
    let previous = PreviousCharacter(ctx, position);
    let Some(node) = previous
        .AnchorNode()
        .copied()
        .filter(|node| ctx.IsText(node))
    else {
        return Position::default();
    };
    if previous == *position
        || Ancestor(ctx, &previous, |node| ctx.NodeFacts(node).block_flow)
            != Ancestor(ctx, position, |node| ctx.NodeFacts(node).block_flow)
    {
        return Position::default();
    }
    if !non_collapsible && ctx.NodeFacts(node).has_layout && ctx.NodeFacts(node).preserve_spaces {
        return Position::default();
    }
    if ctx
        .TextCodeUnit(node, previous.ComputeOffsetInContainerNode(ctx))
        .is_some_and(|unit| IsSpace(unit, non_collapsible))
        && ctx.Editable(node)
    {
        previous
    } else {
        Position::default()
    }
}

// Source editing_commands_utilities.cc:176-271,379-387,418-439.
pub(super) fn MailQuoteLevel(ctx: &StructuralCommand, p: &Position<u64>) -> usize {
    let mut count = 0;
    let mut node = p.AnchorNode().copied();
    while let Some(current) = node {
        if IsMailQuote(ctx, current) {
            count += 1;
        }
        node = ctx.Parent(&current);
    }
    count
}
/// editing_commands_utilities.cc:176-271.
/// Source expansion uses visible equivalence but preserves the original DOM
/// selection and editable-root containment when extending special containers.
fn ContainingSpecialElement(
    ctx: &StructuralCommand,
    position: &Position<u64>,
    before: bool,
) -> Option<u64> {
    let root = ctx.RootEditable(position.ComputeContainerNode(ctx)?);
    let mut runner = position.AnchorNode().copied();
    while let Some(node) = runner {
        if ctx.RootEditable(node) != root {
            break;
        }
        if ctx.NodeFacts(node).special_element {
            let visible = ctx.VisibleDeepEquivalent(position);
            let edge = if before {
                Position::FirstPositionInOrBeforeNode(ctx, &node)
            } else {
                Position::LastPositionInOrAfterNode(ctx, &node)
            };
            let edge = ctx.VisibleDeepEquivalent(&edge);
            let table = ctx.NodeFacts(node).has_layout && ctx.Tag(node, "table");
            if table
                && (!before
                    || visible
                        .ComputeContainerNode(ctx)
                        .is_none_or(|container| !ctx.NodeFacts(container).list_item))
            {
                let adjacent = if before {
                    ctx.NextPosition(&edge)
                } else {
                    ctx.PreviousPosition(&edge)
                };
                if visible == adjacent {
                    return Some(node);
                }
            }
            if visible == edge {
                return Some(node);
            }
        }
        runner = ctx.Parent(&node);
    }
    None
}
pub(super) fn OutsideSpecialElement(
    ctx: &StructuralCommand,
    position: &Position<u64>,
    before: bool,
) -> (Position<u64>, Option<u64>) {
    let Some(node) = ContainingSpecialElement(ctx, position, before) else {
        return (position.clone(), None);
    };
    let result = if before {
        ParentBefore(ctx, node)
    } else {
        ParentAfter(ctx, node)
    };
    if result.IsNull()
        || result.AnchorNode().and_then(|node| ctx.RootEditable(*node))
            != position
                .AnchorNode()
                .and_then(|node| ctx.RootEditable(*node))
    {
        return (position.clone(), None);
    }
    (result, Some(node))
}
