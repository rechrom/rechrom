// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/visible_units_line.cc:434-481.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    position::{Position, PositionWithAffinity},
};

/// Source: visible_units_line.cc:109-152,353-371. Native line queries apply the
/// source trailing-space soft-wrap adjustment on the same OffsetMapping.
pub fn EndOfLine(
    ctx: &EditingPositionContext<'_>,
    current: &PositionWithAffinity<u64>,
) -> PositionWithAffinity<u64> {
    if current.position.IsNull() {
        return PositionWithAffinity::default();
    }
    let adjusted = super::inline_box_position::ComputeInlineAdjustedPosition(
        ctx,
        current.clone(),
        super::visible_units::EditingBoundaryCrossingRule::CanCross,
    );
    let end = if ctx
        .InlineFormattingContextForPosition(&adjusted.position)
        .is_some()
    {
        ctx.NativeEndOfLine(&adjusted)
    } else if current
        .position
        .AnchorNode()
        .is_some_and(|node| ctx.IsLayoutBlock(node))
        && current.position.ComputeEditingOffset(ctx) == 0
    {
        current.clone()
    } else {
        PositionWithAffinity::default()
    };
    super::editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
        ctx,
        end,
        &current.position,
    )
}
/// Source visible_units_line.cc:155-189,240-250. Normalization and editing
/// boundary adjustment remain in Editing; only the resident line query is native.
pub fn StartOfLine(
    ctx: &EditingPositionContext<'_>,
    current: &PositionWithAffinity<u64>,
) -> PositionWithAffinity<u64> {
    if current.position.IsNull() {
        return PositionWithAffinity::default();
    }
    let adjusted = super::inline_box_position::ComputeInlineAdjustedPosition(
        ctx,
        current.clone(),
        super::visible_units::EditingBoundaryCrossingRule::CanCross,
    );
    let line_start = if ctx
        .InlineFormattingContextForPosition(&adjusted.position)
        .is_some()
    {
        ctx.NativeStartOfLine(&adjusted)
    } else if current
        .position
        .AnchorNode()
        .is_some_and(|node| ctx.IsLayoutBlock(node))
        && current.position.ComputeEditingOffset(ctx) == 0
    {
        current.clone()
    } else {
        PositionWithAffinity::default()
    };
    super::editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
        ctx,
        line_start,
        &current.position,
    )
}
pub fn InSameLine(
    ctx: &EditingPositionContext<'_>,
    first: &PositionWithAffinity<u64>,
    second: &PositionWithAffinity<u64>,
) -> bool {
    if first.position.IsNull() || second.position.IsNull() {
        return false;
    }
    let block1 = ctx.InlineFormattingContextForPosition(&first.position);
    let block2 = ctx.InlineFormattingContextForPosition(&second.position);
    if block1.is_some() || block2.is_some() {
        if block1.is_some_and(|(_, inline)| inline) || block2.is_some_and(|(_, inline)| inline) {
            let first = ctx.ForwardInlineContentsInFlatTree(&ctx.ToFlatPosition(&first.position));
            let second = ctx.ForwardInlineContentsInFlatTree(&ctx.ToFlatPosition(&second.position));
            if first != second {
                return false;
            }
        } else {
            if block1.map(|(id, _)| id) != block2.map(|(id, _)| id)
                || !ctx.InSameNGLineBox(first, second)
            {
                return false;
            }
        }
        return ctx.RootEditableElementOf(&first.position)
            == ctx.RootEditableElementOf(&second.position);
    }
    let start1 = ctx.StartOfLine(first);
    let start2 = ctx.StartOfLine(second);
    if start1 == start2 {
        return true;
    }
    let canonical1 = ctx.CanonicalPositionOf(&start1.position);
    canonical1 == start2.position || canonical1 == ctx.CanonicalPositionOf(&start2.position)
}

// visible_units_line.cc:88-106,287-326,383-406. Preserve DOM containment even
// when the position strategy is flat; native cursor ordering is queried only
// after the source caret/inline normalization.
pub fn LogicalLineBoundary(
    ctx: &EditingPositionContext<'_>,
    current: &PositionWithAffinity<u64>,
    end: bool,
) -> PositionWithAffinity<u64> {
    use super::{
        position::PositionAnchorType,
        visible_units::EditingBoundaryCrossingRule,
    };
    let position = &current.position;
    let needs_normalization = !position.IsNull()
        && !matches!(
            position.AnchorType(),
            PositionAnchorType::BeforeAnchor | PositionAnchorType::AfterAnchor
        )
        && position
            .AnchorNode()
            .is_some_and(|node| !ctx.IsText(node) && ctx.IsLayoutBlockFlowNode(node));
    let normalized = if needs_normalization {
        PositionWithAffinity {
            position: if end {
                EditingPositionContext::MostForwardCaretPosition(ctx, position)
            } else {
                EditingPositionContext::MostBackwardCaretPosition(ctx, position)
            },
            affinity: current.affinity,
        }
    } else {
        current.clone()
    };
    let adjusted = super::inline_box_position::ComputeInlineAdjustedPosition(
        ctx,
        normalized.clone(),
        EditingBoundaryCrossingRule::CanCross,
    );
    let candidate = if !adjusted.position.IsNull()
        && ctx
            .InlineFormattingContextForPosition(&adjusted.position)
            .is_some()
    {
        if end {
            ctx.NativeLogicalEndOfLine(&adjusted)
        } else {
            ctx.NativeLogicalStartOfLine(&adjusted)
        }
    } else if normalized
        .position
        .AnchorNode()
        .is_some_and(|node| ctx.IsLayoutBlock(node))
        && normalized.position.ComputeEditingOffset(ctx) == 0
    {
        normalized
    } else {
        PositionWithAffinity::default()
    };
    if let Some(root) = EditingPositionContext::HighestEditableRoot(ctx, position) {
        if !end && candidate.position.IsNull() {
            let mut node = position.ComputeContainerNode(ctx);
            while let Some(current) = node {
                if current == root {
                    break;
                }
                if ctx.IsLayoutBlock(&current) {
                    return PositionWithAffinity {
                        position: Position::FirstPositionInNode(current),
                        affinity: super::position::TextAffinity::Downstream,
                    };
                }
                node = ctx.Parent(&current);
            }
            return PositionWithAffinity {
                position: Position::FirstPositionInNode(root),
                affinity: super::position::TextAffinity::Downstream,
            };
        }
        if !candidate
            .position
            .ComputeContainerNode(ctx)
            .is_some_and(|container| ctx.DOMContains(&root, &container))
        {
            return PositionWithAffinity {
                position: if end {
                    Position::LastPositionInNode(ctx, &root)
                } else {
                    Position::FirstPositionInNode(root)
                },
                affinity: super::position::TextAffinity::Downstream,
            };
        }
    }
    if end {
        super::editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
            ctx, candidate, position,
        )
    } else {
        super::editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
            ctx, candidate, position,
        )
    }
}
