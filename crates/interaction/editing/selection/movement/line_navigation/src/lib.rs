// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source selection_modifier_line.cc:240-682. Flat traversal and editable-root
// ownership stay in Editing; native leaves query the resident InlineCursor.
//! Find one adjacent caret over the current layout and flat tree.
#![allow(non_snake_case)]

use foundation::LayoutUnit;
pub use interaction_editing_core::core::editing::position::PositionWithAffinity;
use interaction_editing_core::core::editing::{
    editing_boundaries,
    editing_position_context::{EditingPositionContext, LinePositionResult},
    position::{Position, PositionTree as _, TextAffinity},
    position_conversion::PositionTreeScope as _,
    selection_modifier::SelectionModifyVerticalDirection,
    visible_position::VisiblePosition,
    visible_units,
};

// Kept: line, paragraph and page movement share the same installed line
// navigation. The caller chooses how far to walk and when to stop.
pub trait ILineNavigationEngine {
    fn LogicalLineBoundary(
        &self,
        geometry: &EditingPositionContext<'_>,
        position: &PositionWithAffinity<u64>,
        end: bool,
    ) -> PositionWithAffinity<u64>;

    fn AdjacentLine(
        &self,
        geometry: &EditingPositionContext<'_>,
        position: &PositionWithAffinity<u64>,
        coordinate: LayoutUnit,
        direction: SelectionModifyVerticalDirection,
    ) -> PositionWithAffinity<u64>;
}

pub struct LineNavigationEngine;

fn pwa<N>(position: Position<N>) -> PositionWithAffinity<N> {
    PositionWithAffinity {
        position,
        affinity: TextAffinity::Downstream,
    }
}
fn PreviousNode(ctx: &EditingPositionContext<'_>, start: &u64) -> Option<u64> {
    if let Some(mut node) = ctx.PreviousSibling(start) {
        while !editing_boundaries::IsAtomicNode(ctx, &node) {
            node = ctx.ChildAt(&node, ctx.ChildCount(&node).checked_sub(1)?)?;
        }
        Some(node)
    } else {
        ctx.Parent(start)
    }
}
fn NextNode(ctx: &EditingPositionContext<'_>, start: &u64) -> Option<u64> {
    if !editing_boundaries::IsAtomicNode(ctx, start) {
        if let Some(child) = ctx.ChildAt(start, 0) {
            return Some(child);
        }
    }
    let mut node = *start;
    loop {
        if let Some(sibling) = ctx.NextSibling(&node) {
            return Some(sibling);
        }
        node = ctx.Parent(&node)?;
    }
}
fn LeafWithEditability(
    ctx: &EditingPositionContext<'_>,
    start: &u64,
    next: bool,
    editable: bool,
) -> Option<u64> {
    let mut node = if next {
        NextNode(ctx, start)
    } else {
        PreviousNode(ctx, start)
    };
    while let Some(current) = node {
        if editing_boundaries::IsAtomicNode(ctx, &current)
            && EditingPositionContext::IsEditable(ctx, &current) == editable
        {
            return Some(current);
        }
        node = if next {
            NextNode(ctx, &current)
        } else {
            PreviousNode(ctx, &current)
        };
    }
    None
}
fn NodeInSameLine(
    ctx: &EditingPositionContext<'_>,
    node: &u64,
    position: &PositionWithAffinity<u64>,
) -> bool {
    if !EditingPositionContext::HasLayoutObject(ctx, node) {
        return true;
    }
    let first = VisiblePosition::Create(ctx, pwa(Position::FirstPositionInOrBeforeNode(ctx, node)));
    EditingPositionContext::InSameLine(ctx, first.ToPositionWithAffinity(), position)
}
fn RootInlineCandidate(
    ctx: &EditingPositionContext<'_>,
    start: &u64,
    position: &PositionWithAffinity<u64>,
    next: bool,
) -> Position<u64> {
    let root = ctx.HighestEditableRoot(&position.position);
    let editable = if next {
        position
            .position
            .ComputeContainerNode(ctx)
            .is_some_and(|n| EditingPositionContext::IsEditable(ctx, &n))
    } else {
        EditingPositionContext::IsEditable(ctx, start)
    };
    let mut node = LeafWithEditability(ctx, start, next, editable);
    while node
        .as_ref()
        .is_some_and(|n| NodeInSameLine(ctx, n, position))
    {
        // PreviousLeafWithSameEditability re-reads each leaf's editability.
        let current = node.as_ref().unwrap();
        node = LeafWithEditability(
            ctx,
            current,
            next,
            if next {
                editable
            } else {
                EditingPositionContext::IsEditable(ctx, current)
            },
        );
    }
    while let Some(current) = node {
        if ctx.IsShadowRoot(&current)
            || ctx.HighestEditableRoot(&Position::FirstPositionInOrBeforeNode(ctx, &current))
                != root
        {
            break;
        }
        let candidate = if !next && ctx.IsBR(&current) {
            Position::BeforeNode(current)
        } else {
            Position::EditingPositionOf(
                ctx,
                current,
                if next {
                    ctx.CaretMinOffset(&current)
                } else {
                    ctx.CaretMaxOffset(&current)
                },
            )
        };
        if visible_units::IsVisuallyEquivalentCandidate(ctx, &candidate) {
            return candidate;
        }
        node = LeafWithEditability(
            ctx,
            &current,
            next,
            if next {
                editable
            } else {
                EditingPositionContext::IsEditable(ctx, &current)
            },
        );
    }
    Position::default()
}

impl ILineNavigationEngine for LineNavigationEngine {
    // visible_units_line.cc:88-106,287-326,383-406. Preserve DOM containment even
    // when the position strategy is flat; native cursor ordering is queried only
    // after the source caret/inline normalization.
    fn LogicalLineBoundary(
        &self,
        ctx: &EditingPositionContext<'_>,
        current: &PositionWithAffinity<u64>,
        end: bool,
    ) -> PositionWithAffinity<u64> {
        use interaction_editing_core::core::editing::{
            position::PositionAnchorType, visible_units::EditingBoundaryCrossingRule,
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
        let adjusted = interaction_editing_core::core::editing::inline_box_position::ComputeInlineAdjustedPosition(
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
                            affinity: TextAffinity::Downstream,
                        };
                    }
                    node = ctx.Parent(&current);
                }
                return PositionWithAffinity {
                    position: Position::FirstPositionInNode(root),
                    affinity: TextAffinity::Downstream,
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
                    affinity: TextAffinity::Downstream,
                };
            }
        }
        if end {
            editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
                ctx, candidate, position,
            )
        } else {
            editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
                ctx, candidate, position,
            )
        }
    }

    fn AdjacentLine(
        &self,
        ctx: &EditingPositionContext<'_>,
        position: &PositionWithAffinity<u64>,
        coordinate: LayoutUnit,
        direction: SelectionModifyVerticalDirection,
    ) -> PositionWithAffinity<u64> {
        let next = direction == SelectionModifyVerticalDirection::Down;
        let Some(node) = position.position.AnchorNode() else {
            return Default::default();
        };
        if !EditingPositionContext::HasLayoutObject(ctx, node) {
            return Default::default();
        }
        let editable = ctx.IsEditablePosition(&position.position);
        let mut line = ctx.NativePositionOnLine(position, coordinate, Some(next), editable);
        if matches!(line, LinePositionResult::NoLine)
            && foundation::RuntimeEnabledFeatures::InlineBlockLineNavigationEnabled()
        {
            if let Some(atomic) = ctx.AtomicInlineFormattingContextNode(&position.position) {
                let outer = pwa(if next {
                    Position::AfterNode(atomic)
                } else {
                    Position::BeforeNode(atomic)
                });
                line = ctx.NativePositionOnLine(&outer, coordinate, Some(next), editable);
            }
        }
        if matches!(line, LinePositionResult::NoLine) {
            let mut search_start = *node;
            if next {
                search_start = if let Some(child) =
                    ctx.ChildAt(node, position.position.ComputeEditingOffset(ctx))
                {
                    child
                } else {
                    let mut last = *node;
                    while let Some(child) = ctx
                        .ChildCount(&last)
                        .checked_sub(1)
                        .and_then(|i| ctx.ChildAt(&last, i))
                    {
                        last = child;
                    }
                    last
                };
            }
            let candidate = RootInlineCandidate(ctx, &search_start, position, next);
            if !candidate.IsNull() {
                let visible = VisiblePosition::Create(ctx, pwa(candidate.clone()));
                line = ctx.NativePositionOnLine(
                    visible.ToPositionWithAffinity(),
                    coordinate,
                    None,
                    editable,
                );
                if matches!(line, LinePositionResult::NoLine) {
                    return pwa(candidate);
                }
            }
        }
        if let LinePositionResult::Line(Some(candidate)) = line {
            if editable && !ctx.IsEditablePosition(&candidate.position) {
                return if next {
                    editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
                        ctx,
                        candidate,
                        &position.position,
                    )
                } else {
                    editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
                        ctx,
                        candidate,
                        &position.position,
                    )
                };
            }
            return candidate;
        }
        let root = if EditingPositionContext::IsEditable(ctx, node) {
            ctx.Dom().RootEditableElement(node)
        } else {
            ctx.DocumentElement(node)
        };
        root.map_or_else(Default::default, |root| {
            pwa(if next {
                Position::LastPositionInNode(ctx, &root)
            } else {
                Position::FirstPositionInNode(root)
            })
        })
    }
}
