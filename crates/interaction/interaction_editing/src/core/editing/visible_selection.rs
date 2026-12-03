// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: visible_selection.cc:58-107,240-275;
// selection_adjuster.cc:115-119,790-851. Character granularity does not expand.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    position::{Position, PositionWithAffinity, TextAffinity},
    selection_boundary_adjuster::{
        AdjustDOMFocusForEditingBoundary, AdjustDOMFocusForShadowBoundary,
    },
    visible_position::{CanonicalPositionOf, VisiblePosition},
};

use std::cmp::Ordering;

#[derive(Clone, Debug)]
pub struct VisibleSelection<N> {
    pub anchor: Position<N>,
    pub focus: Position<N>,
    pub affinity: TextAffinity,
}
impl<N> Default for VisibleSelection<N> {
    fn default() -> Self {
        Self {
            anchor: Position::default(),
            focus: Position::default(),
            affinity: TextAffinity::Downstream,
        }
    }
}
/// The DOM overload used by Editor. Flat selection granularity/boundary
/// specialization is owned separately and is never replaced by this routine.
pub fn CreateVisibleSelection(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
    affinity: TextAffinity,
) -> VisibleSelection<u64> {
    let mut result = CanonicalSelection(ctx, anchor, focus, affinity);
    if result.anchor.IsNull() {
        return result;
    }
    result.focus = AdjustDOMFocusForShadowBoundary(ctx, &result.anchor, &result.focus);
    result.focus = AdjustDOMFocusForEditingBoundary(ctx, &result.anchor, &result.focus);
    AdjustSelectionType(ctx, result)
}
fn CanonicalSelection(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
    affinity: TextAffinity,
) -> VisibleSelection<u64> {
    if anchor.IsNull() {
        return VisibleSelection::default();
    }
    let visible = |position: &Position<u64>| {
        VisiblePosition::Create(
            ctx,
            PositionWithAffinity {
                position: position.clone(),
                affinity,
            },
        )
        .DeepEquivalent()
        .clone()
    };
    let mut result = VisibleSelection {
        anchor: visible(anchor),
        focus: Position::default(),
        affinity,
    };
    result.focus = if anchor == focus {
        result.anchor.clone()
    } else {
        visible(focus)
    };
    if result.anchor.IsNull() {
        result.anchor = result.focus.clone();
    }
    if result.focus.IsNull() {
        result.focus = result.anchor.clone();
    }
    if result.anchor.IsNull() {
        return VisibleSelection::default();
    }
    result
}

/// DOM specialization of visible_selection.cc:67-117. Reuses the same
/// GranularityAdjuster and DOM shadow/editing boundary owners as character
/// canonicalization, rather than expanding a flattened string selection.
pub fn ExpandWithGranularity(
    ctx: &EditingPositionContext<'_>,
    selection: &VisibleSelection<u64>,
    granularity: super::text_granularity::TextGranularity,
) -> VisibleSelection<u64> {
    let mut result =
        CanonicalSelection(ctx, &selection.anchor, &selection.focus, selection.affinity);
    if result.anchor.IsNull() {
        return result;
    }
    let forward = EditingPositionContext::ComparePositions(ctx, &result.anchor, &result.focus)
        != Some(Ordering::Greater);
    let (start, end) = if forward {
        (&result.anchor, &result.focus)
    } else {
        (&result.focus, &result.anchor)
    };
    let (start, end) = super::selection_adjuster::AdjustSelectionRespectingGranularity(
        ctx,
        start,
        end,
        selection.affinity,
        granularity,
        super::selection_adjuster::WordInclusion::Default,
        true,
    );
    let (anchor, focus) = if forward { (start, end) } else { (end, start) };
    result.anchor = anchor;
    result.focus = AdjustDOMFocusForShadowBoundary(ctx, &result.anchor, &focus);
    result.focus = AdjustDOMFocusForEditingBoundary(ctx, &result.anchor, &result.focus);
    result.affinity = selection.affinity;
    AdjustSelectionType(ctx, result)
}
fn AdjustSelectionType(
    ctx: &EditingPositionContext<'_>,
    result: VisibleSelection<u64>,
) -> VisibleSelection<u64> {
    let affinity = result.affinity;
    let forward = ctx.ComparePositions(&result.anchor, &result.focus) != Some(Ordering::Greater);
    let (start, end) = if forward {
        (&result.anchor, &result.focus)
    } else {
        (&result.focus, &result.anchor)
    };
    if start == end
        || EditingPositionContext::MostBackwardCaretPosition(ctx, start)
            == EditingPositionContext::MostBackwardCaretPosition(ctx, end)
    {
        return VisibleSelection {
            anchor: start.clone(),
            focus: start.clone(),
            affinity,
        };
    }
    let mut minimum_start = EditingPositionContext::MostForwardCaretPosition(ctx, start);
    let mut minimum_end = EditingPositionContext::MostBackwardCaretPosition(ctx, end);
    if ctx.IsEditablePosition(&minimum_end) && CanonicalPositionOf(ctx, &minimum_start).IsNull() {
        minimum_start = start.clone();
    }
    if ctx.IsEditablePosition(&minimum_start) && CanonicalPositionOf(ctx, &minimum_end).IsNull() {
        minimum_end = end.clone();
    }
    if ctx.ComparePositions(&minimum_start, &minimum_end) == Some(Ordering::Greater) {
        minimum_start = start.clone();
        minimum_end = end.clone();
    }
    let collapse = minimum_start == minimum_end;
    let (anchor, focus) = if collapse || forward {
        (minimum_start, minimum_end)
    } else {
        (minimum_end, minimum_start)
    };
    VisibleSelection {
        anchor,
        focus,
        affinity: TextAffinity::Downstream,
    }
}

/// Source visible_selection.cc:58-107 and SelectionAdjuster's flat-tree
/// specializations. Order remains canonicalization, granularity, shadow,
/// editing and finally selection type adjustment.
pub fn ComputeVisibleSelectionInFlatTree(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
    affinity: TextAffinity,
    granularity: super::text_granularity::TextGranularity,
    inclusion: super::selection_adjuster::WordInclusion,
) -> VisibleSelection<u64> {
    if granularity == super::text_granularity::TextGranularity::kWord {
        return CreateVisibleWordSelectionInFlatTree(ctx, anchor, focus, affinity, inclusion);
    }
    if granularity == super::text_granularity::TextGranularity::kCharacter {
        return CreateVisibleCharacterSelectionInFlatTree(ctx, anchor, focus, affinity);
    }
    let mut result = CanonicalSelection(ctx, anchor, focus, affinity);
    if result.anchor.IsNull() {
        return result;
    }
    let forward = EditingPositionContext::ComparePositions(ctx, &result.anchor, &result.focus)
        != Some(Ordering::Greater);
    let (start, end) = if forward {
        (&result.anchor, &result.focus)
    } else {
        (&result.focus, &result.anchor)
    };
    let (start, end) = super::selection_adjuster::AdjustSelectionRespectingGranularity(
        ctx,
        start,
        end,
        affinity,
        granularity,
        inclusion,
        false,
    );
    if EditingPositionContext::ComparePositions(ctx, &start, &end) == Some(Ordering::Equal) {
        let collapse = if forward { start } else { end };
        result.anchor = collapse.clone();
        result.focus = collapse;
    } else if forward {
        result.anchor = start;
        result.focus = end;
    } else {
        result.anchor = end;
        result.focus = start;
    }
    result.focus = super::selection_boundary_adjuster::AdjustFlatFocusForShadowBoundary(
        ctx,
        &result.anchor,
        &result.focus,
    );
    result.focus = super::selection_boundary_adjuster::AdjustFlatFocusForEditingBoundary(
        ctx,
        &result.anchor,
        &result.focus,
    );
    AdjustSelectionType(ctx, result)
}

/// The same word specialization as ComputeVisibleSelectionInFlatTree. This
/// admits a scoped word-boundary service without unrelated sentence ports.
pub fn CreateVisibleWordSelectionInFlatTree(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
    affinity: TextAffinity,
    inclusion: super::selection_adjuster::WordInclusion,
) -> VisibleSelection<u64> {
    let mut result = CanonicalSelection(ctx, anchor, focus, affinity);
    if result.anchor.IsNull() {
        return result;
    }
    let forward = EditingPositionContext::ComparePositions(ctx, &result.anchor, &result.focus)
        != Some(Ordering::Greater);
    let (start, end) = if forward {
        (&result.anchor, &result.focus)
    } else {
        (&result.focus, &result.anchor)
    };
    let new_start = super::selection_adjuster::ComputeWordStart(
        ctx,
        &PositionWithAffinity {
            position: start.clone(),
            affinity,
        },
        inclusion,
    );
    let start = if new_start.IsNull() {
        start.clone()
    } else {
        new_start
    };
    let new_end = super::selection_adjuster::ComputeWordEnd(
        ctx,
        &start,
        &PositionWithAffinity {
            position: end.clone(),
            affinity,
        },
        inclusion,
    );
    let end = if new_end.IsNull() {
        end.clone()
    } else {
        new_end
    };
    if EditingPositionContext::ComparePositions(ctx, &start, &end) == Some(Ordering::Equal) {
        let collapse = if forward { start } else { end };
        result.anchor = collapse.clone();
        result.focus = collapse;
    } else if forward {
        result.anchor = start;
        result.focus = end;
    } else {
        result.anchor = end;
        result.focus = start;
    }
    result.focus = super::selection_boundary_adjuster::AdjustFlatFocusForShadowBoundary(
        ctx,
        &result.anchor,
        &result.focus,
    );
    result.focus = super::selection_boundary_adjuster::AdjustFlatFocusForEditingBoundary(
        ctx,
        &result.anchor,
        &result.focus,
    );
    AdjustSelectionType(ctx, result)
}

pub fn CreateVisibleCharacterSelectionInFlatTree(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
    affinity: TextAffinity,
) -> VisibleSelection<u64> {
    let mut result = CanonicalSelection(ctx, anchor, focus, affinity);
    if result.anchor.IsNull() {
        return result;
    }
    result.focus = super::selection_boundary_adjuster::AdjustFlatFocusForShadowBoundary(
        ctx,
        &result.anchor,
        &result.focus,
    );
    result.focus = super::selection_boundary_adjuster::AdjustFlatFocusForEditingBoundary(
        ctx,
        &result.anchor,
        &result.focus,
    );
    AdjustSelectionType(ctx, result)
}
pub fn CreateVisibleSelectionInFlatTree(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
    affinity: TextAffinity,
) -> VisibleSelection<u64> {
    ComputeVisibleSelectionInFlatTree(
        ctx,
        anchor,
        focus,
        affinity,
        super::text_granularity::TextGranularity::kCharacter,
        super::selection_adjuster::WordInclusion::Default,
    )
}

/// Source visible_selection.cc:195-234 and editing_utilities.cc:1603-1621.
/// DOM selection normalization preserves source upstream caret styling and the
/// minimum rendered range. Only the existing position/caret owners are read.
pub fn NormalizeSelectionRange(
    ctx: &EditingPositionContext<'_>,
    anchor: &Position<u64>,
    focus: &Position<u64>,
) -> Option<(Position<u64>, Position<u64>)> {
    if anchor.IsNull() || focus.IsNull() {
        return None;
    }
    let (start, end) = if super::compare_positions::CompareDOMPositions(ctx, anchor, focus)?
        == Ordering::Greater
    {
        (focus, anchor)
    } else {
        (anchor, focus)
    };
    if anchor == focus {
        let caret = EditingPositionContext::MostBackwardCaretPosition(ctx, start)
            .ParentAnchoredEquivalent(ctx);
        return Some((caret.clone(), caret));
    }
    let start = EditingPositionContext::MostForwardCaretPosition(ctx, start)
        .ParentAnchoredEquivalent(ctx);
    let end = EditingPositionContext::MostBackwardCaretPosition(ctx, end)
        .ParentAnchoredEquivalent(ctx);
    if super::compare_positions::CompareDOMPositions(ctx, &start, &end)? == Ordering::Greater {
        Some((end, start))
    } else {
        Some((start, end))
    }
}
