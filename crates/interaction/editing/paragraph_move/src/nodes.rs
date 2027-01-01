// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:1580-1604,1840-1875.
use crate::{MovedParagraph, ParagraphMoveContext, ParagraphMoveResult};
use interaction_editing_core::core::editing::{
    commands::{
        composite_edit_command::{InsertNodeAt, SplitTreeToNode},
        paragraph_editing_context::EditingAborted,
        structural_editing_context::{Contains, ParentAfter},
    },
    position::{Position, PositionTree},
    text_offset_mapping,
};

pub(super) fn Move(context: ParagraphMoveContext<'_>) -> ParagraphMoveResult<MovedParagraph> {
    let ParagraphMoveContext {
        command: ctx,
        start,
        end,
        destination,
        source_block,
    } = context;
    // composite_edit_command.cc:1580-1604,1840-1875 preserves the
    // paragraph's inherited editing properties while moving its native
    // nodes out of their old block. Keep this separate from Editor's
    // pending typing style, which is recomputed after deletion.
    let moving_style = style::editing_style::ENABLED
        .then(|| ctx.CaptureStyle(start, false))
        .transpose()?;
    let destination = ctx.Track(destination)?;
    let mut start = ctx.MostForwardCaretPosition(start).ToOffsetInAnchor(ctx);
    let end = end.ToOffsetInAnchor(ctx);
    let end_node = end.ComputeContainerNode(ctx).ok_or(EditingAborted)?;
    let end_offset = end.ComputeOffsetInContainerNode(ctx);
    // Split the trailing boundary before splitting the leading hierarchy.
    // SplitTextNode/Element keep the original owner on the right, so the
    // resulting sibling interval is stable while native children move.
    let mut past = if ctx.IsText(&end_node) {
        let length = ctx.CharacterDataLength(&end_node).ok_or(EditingAborted)?;
        if end_offset == 0 {
            Some(end_node)
        } else if end_offset < length {
            ctx.SplitText(end_node, end_offset)?;
            if start.ComputeContainerNode(ctx) == Some(end_node) {
                start = Position::new(
                    ctx.PreviousSibling(&end_node).ok_or(EditingAborted)?,
                    start.ComputeOffsetInContainerNode(ctx),
                );
            }
            Some(end_node)
        } else {
            text_offset_mapping::NextSkippingChildren(ctx, &end_node, Some(&source_block))
        }
    } else {
        end.ComputeNodeAfterPosition(ctx)
    };
    if let Some(after) = past {
        if Contains(ctx, source_block, after) && ctx.Parent(&after) != Some(source_block) {
            past = Some(SplitTreeToNode(ctx, after, source_block)?);
        }
    }
    let node = start.ComputeContainerNode(ctx).ok_or(EditingAborted)?;
    let first = if node == source_block {
        start.ComputeNodeAfterPosition(ctx)
    } else {
        let node = if ctx.IsText(&node) {
            let offset = start.ComputeOffsetInContainerNode(ctx);
            let length = ctx.CharacterDataLength(&node).ok_or(EditingAborted)?;
            if offset > 0 && offset < length {
                ctx.SplitText(node, offset)?;
                node
            } else if offset >= length {
                match text_offset_mapping::NextSkippingChildren(ctx, &node, Some(&source_block)) {
                    Some(next) => next,
                    None => {
                        let p = ctx.Tracked(&destination);
                        return Ok(MovedParagraph {
                            start: p.clone(),
                            end: p,
                        });
                    }
                }
            } else {
                node
            }
        } else {
            start.ComputeNodeAfterPosition(ctx).unwrap_or(node)
        };
        Some(SplitTreeToNode(ctx, node, source_block)?)
    };
    let mut moving = Vec::new();
    let mut node = first;
    while let Some(current) = node.filter(|current| Some(*current) != past) {
        moving.push(current);
        node = ctx.NextSibling(&current);
    }
    let mut insertion = ctx.Tracked(&destination);
    ctx.ApplyPreservedStyle(moving_style.as_ref(), &mut insertion)?;
    let mut inserted_start = None;
    for node in moving {
        ctx.Remove(node)?;
        InsertNodeAt(ctx, node, &insertion)?;
        if inserted_start.is_none() {
            inserted_start = Some(Position::FirstPositionInOrBeforeNode(ctx, &node));
        }
        insertion = ParentAfter(ctx, node);
    }
    if ctx.ChildCount(&source_block) == 0 && ctx.Parent(&source_block).is_some() {
        ctx.Remove(source_block)?;
    }
    Ok(MovedParagraph {
        start: inserted_start.unwrap_or_else(|| insertion.clone()),
        end: insertion,
    })
}
