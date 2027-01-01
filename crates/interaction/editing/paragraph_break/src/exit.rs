// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Source composite_edit_command.cc:1994-2120,2128-2214.
use super::quote::EnclosingQuote;
use interaction_editing_core::core::editing::{
    commands::{
        composite_edit_command::{AppendPlaceholder, InsertAfter, RemovePreservingChildren},
        editing_commands_utilities::EnclosingListChild,
        paragraph_editing_context::{EditResult, EditingAborted},
        replace_selection_command,
        structural_editing_context::{ParentAfter, StructuralCommand},
    },
    editing_utilities::IsList,
    position::{Position, PositionTree},
    visible_units_paragraph::IsParagraphEdge,
};
pub fn BreakOutOfEmptyMailBlockquotedParagraph(
    ctx: &StructuralCommand,
    ending: &Position<u64>,
) -> EditResult<bool> {
    ctx.UpdateStyleAndLayout();
    let caret = ctx.VisibleDeepEquivalent(ending);
    let Some(highest) = EnclosingQuote(ctx, &caret, true) else {
        return Ok(false);
    };
    if !IsParagraphEdge(ctx, &caret, true) || !IsParagraphEdge(ctx, &caret, false) {
        return Ok(false);
    }
    let previous = ctx.PreviousPositionWithinEditable(&caret);
    if EnclosingQuote(ctx, &previous, false).is_some() {
        return Ok(false);
    }
    let br = ctx.CreateElement("br")?;
    ctx.InsertBefore(br, highest)?;
    ctx.UpdateStyleAndLayout();
    let at_br = ctx.VisibleDeepEquivalent(&Position::BeforeNode(br));
    if !IsParagraphEdge(ctx, &at_br, true) {
        let second = ctx.CreateElement("br")?;
        ctx.InsertBefore(second, br)?;
        ctx.UpdateStyleAndLayout();
    }
    ctx.SetEndingPosition(&at_br);
    if !ctx.LineBreakExistsAtVisiblePosition(&caret) {
        return Ok(false);
    }
    let position = ctx.MostForwardCaretPosition(&caret);
    let node = *position.AnchorNode().ok_or(EditingAborted)?;
    if ctx.Tag(node, "br") {
        replace_selection_command::RemoveNodeAndPruneAncestors(ctx, node)?;
    } else if PositionTree::IsText(ctx, &node) {
        debug_assert_eq!(position.ComputeOffsetInContainerNode(ctx), 0);
        let parent = PositionTree::Parent(ctx, &node);
        ctx.DeleteText(node, 0, 1)?;
        replace_selection_command::PruneAncestors(ctx, parent)?;
    }
    Ok(true)
}

pub fn BreakOutOfEmptyListItem(
    ctx: &StructuralCommand,
    position: &Position<u64>,
) -> EditResult<Option<Position<u64>>> {
    // composite_edit_command.cc:1994-2120. Only an empty list paragraph may
    // leave its list; preserve list halves and the native original node ids.
    if !IsParagraphEdge(ctx, position, true) || !IsParagraphEdge(ctx, position, false) {
        return Ok(None);
    }
    let Some(item) = EnclosingListChild(ctx, position) else {
        return Ok(None);
    };
    let Some(list) = ctx.Parent(&item).filter(|list| {
        IsList(ctx, *list) && ctx.Editable(*list) && ctx.RootEditable(item) != Some(*list)
    }) else {
        return Ok(None);
    };
    let style = style::editing_style::ENABLED
        .then(|| ctx.MergeTypingStyle(ctx.CaptureStyle(position, false)?))
        .transpose()?;
    let mut new_block = None;
    if let Some(outer) = ctx.Parent(&list) {
        if ctx.Tag(outer, "li") {
            if ctx.VisibleDeepEquivalent(&ParentAfter(ctx, outer))
                == ctx.VisibleDeepEquivalent(&ParentAfter(ctx, list))
            {
                ctx.SplitElement(outer, list)?;
                RemovePreservingChildren(ctx, ctx.Parent(&list).ok_or(EditingAborted)?)?;
                new_block = Some(ctx.CreateElement("li")?);
            }
        } else if IsList(ctx, outer) {
            new_block = Some(ctx.CreateElement("li")?);
        }
    }
    let new_block = match new_block {
        Some(block) => block,
        None => ctx.CreateDefaultParagraphElement()?,
    };
    let mut previous = ctx.PreviousSibling(&item);
    while previous.is_some_and(|node| !ctx.IsElement(node)) {
        previous = ctx.PreviousSibling(&previous.unwrap());
    }
    let mut next = ctx.NextSibling(&item);
    while next.is_some_and(|node| !ctx.IsElement(node)) {
        next = ctx.NextSibling(&next.unwrap());
    }
    if next.is_some() {
        if previous.is_some_and(|node| ctx.Tag(node, "li") || IsList(ctx, node)) {
            ctx.SplitElement(list, item)?;
        }
        ctx.InsertBefore(new_block, list)?;
        ctx.Remove(item)?;
    } else {
        InsertAfter(ctx, new_block, list)?;
        ctx.Remove(if previous.is_some() { item } else { list })?;
    }
    AppendPlaceholder(ctx, new_block)?;
    let mut ending = Position::FirstPositionInNode(new_block);
    ctx.ApplyPreservedStyle(style.as_ref(), &mut ending)?;
    ctx.SetEndingPosition(&ending);
    Ok(Some(ending))
}
