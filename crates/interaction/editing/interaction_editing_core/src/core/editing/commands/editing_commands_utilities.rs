// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source editing_commands_utilities.cc:705-737.
use super::structural_editing_context::{Ancestor, StructuralCommand};
use crate::core::editing::text_granularity::TextGranularity as G;
use crate::core::editing::{
    editing_utilities::IsList,
    position::{Position, PositionTree},
};
use interaction_event_dispatch::core::events::input_event::InputType as I;

pub fn DeletionInputTypeFromTextGranularity(forward: bool, granularity: G) -> I {
    match (forward, granularity) {
        (true, G::kWord) => I::kDeleteWordForward,
        (true, G::kLineBoundary) => I::kDeleteSoftLineForward,
        (true, G::kParagraphBoundary) => I::kDeleteHardLineForward,
        (true, _) => I::kDeleteContentForward,
        (false, G::kWord) => I::kDeleteWordBackward,
        (false, G::kLineBoundary) => I::kDeleteSoftLineBackward,
        (false, G::kParagraphBoundary) => I::kDeleteHardLineBackward,
        (false, _) => I::kDeleteContentBackward,
    }
}

// Source editing_commands_utilities.cc:176-271,379-387,418-439.
pub fn EnclosingListChild(ctx: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    Ancestor(ctx, p, |node| {
        ctx.Tag(node, "li") || ctx.Parent(&node).is_some_and(|parent| IsList(ctx, parent))
    })
}

// Source editing_commands_utilities.cc:866-879.
// Two null visible positions compare equal in this source predicate.
pub fn IsBlockEdge(ctx: &StructuralCommand, p: &Position<u64>, start: bool) -> bool {
    ctx.MatchesBlockEdge(p, start)
}
