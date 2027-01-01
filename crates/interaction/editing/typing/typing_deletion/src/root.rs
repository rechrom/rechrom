// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:855-898.
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionTree},
};

pub fn MakeEditableRootEmpty(ctx: &StructuralCommand, ending: &Position<u64>) -> EditResult<bool> {
    let Some(root) = ending.AnchorNode().and_then(|node| ctx.RootEditable(*node)) else {
        return Ok(false);
    };
    let Some(first) = ctx.ChildAt(&root, 0) else {
        return Ok(false);
    };
    if ctx.ChildCount(&root) == 1 && ctx.Tag(first, "br") && ctx.NodeFacts(root).block_flow {
        return Ok(false);
    }
    let start = Position::FirstPositionInNode(root);
    ctx.SetFrameSelectionBeforeRootRemoval(&start);
    ctx.SetEndingPosition(&start);
    // RemoveAllChildrenIfPossible preserves the next original sibling across
    // synchronous mutation and stops if reentry moved it out of the container.
    let mut child = Some(first);
    while let Some(node) = child {
        let next = ctx.NextSibling(&node);
        ctx.Remove(node)?;
        if next.is_some_and(|next| ctx.Parent(&next) != Some(root)) {
            break;
        }
        child = next;
    }
    if ctx.ChildCount(&root) != 0 {
        return Ok(false);
    }
    ctx.UpdateStyleAndLayout();
    let facts = ctx.BlockPlaceholderFacts(root);
    if facts.block_flow && (facts.height_zero || facts.empty_list_item) {
        let br = ctx.CreateElement("br")?;
        ctx.Append(br, root)?;
    }
    Ok(true)
}
