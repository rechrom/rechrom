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
    position::PositionWithAffinity,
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
