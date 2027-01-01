// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Sentence motion can advance across an inline contents block.
//! Sentence edges use the shared boundaries also used by range selection.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    editing_boundaries,
    editing_position_context::EditingPositionContext,
    position::{Position, PositionWithAffinity, TextAffinity},
    position_units_sentence::{
        EndOfSentence, SentenceTrailingSpaceBehavior, StartOfSentencePosition,
    },
    text_segments::{FindBoundary, TextSegmentFinder, TextSegmentPosition},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SentenceNavigation {
    Previous,
    Next,
    Start,
    End,
}

// Kept: expose both sentence steps and sentence edges to the same child.
// The modifier chooses the source position and canonicalizes the result.
pub trait ISentenceNavigationEngine {
    fn SentencePosition(
        &self,
        geometry: &EditingPositionContext<'_>,
        start: &PositionWithAffinity<u64>,
        movement: SentenceNavigation,
    ) -> PositionWithAffinity<u64>;
}

pub struct SentenceNavigationEngine;

impl ISentenceNavigationEngine for SentenceNavigationEngine {
    fn SentencePosition(
        &self,
        geometry: &EditingPositionContext<'_>,
        start: &PositionWithAffinity<u64>,
        movement: SentenceNavigation,
    ) -> PositionWithAffinity<u64> {
        use SentenceNavigation::*;
        let position = &start.position;
        // selection_modifier.cc:54-1165 and position_units_sentence.cc:85-175.
        // Forward sentence steps arrive upstream of a soft wrap.
        match movement {
            Previous => PositionWithAffinity {
                position: SentencePosition(geometry, position, true),
                affinity: TextAffinity::Downstream,
            },
            Next => PositionWithAffinity {
                position: SentencePosition(geometry, position, false),
                affinity: TextAffinity::Upstream,
            },
            Start => PositionWithAffinity {
                position: StartOfSentencePosition(geometry, position),
                affinity: TextAffinity::Downstream,
            },
            End => EndOfSentence(
                geometry,
                position,
                SentenceTrailingSpaceBehavior::IncludeSpace,
            ),
        }
    }
}

// position_units_sentence.cc:44-77,162-205,262-285. Sentence movement differs
// from sentence boundaries: a failed ICU search continues into the next inline
// contents block rather than stopping at that block's edge.
struct SentenceMovementFinder<'a> {
    context: &'a EditingPositionContext<'a>,
    backward: bool,
    stop_at_next_block: bool,
}
impl TextSegmentFinder for SentenceMovementFinder<'_> {
    fn Find(&mut self, text: &[u16], mut offset: usize) -> TextSegmentPosition {
        assert!(offset <= text.len());
        if self.backward {
            while offset > 0 && text[offset - 1] == b' ' as u16 {
                offset -= 1;
            }
            return self
                .context
                .PrecedingSentenceBoundary(text, offset)
                .map_or(TextSegmentPosition::None, TextSegmentPosition::Before);
        }
        if self.stop_at_next_block {
            debug_assert_eq!(offset, 0);
            return TextSegmentPosition::Before(0);
        }
        if offset == text.len() || (offset + 1 == text.len() && text[offset] == b'\n' as u16) {
            self.stop_at_next_block = true;
            return TextSegmentPosition::None;
        }
        self.context.FollowingSentenceBoundary(text, offset).map_or(
            TextSegmentPosition::None,
            |result| {
                if result == 0 {
                    TextSegmentPosition::Before(0)
                } else {
                    TextSegmentPosition::After(result - 1)
                }
            },
        )
    }
}
fn SentencePosition(
    context: &EditingPositionContext<'_>,
    position: &Position<u64>,
    backward: bool,
) -> Position<u64> {
    if position.IsNull() {
        return position.clone();
    }
    let candidate = PositionWithAffinity {
        position: FindBoundary(
            context,
            position,
            &mut SentenceMovementFinder {
                context,
                backward,
                stop_at_next_block: false,
            },
            backward,
        ),
        affinity: TextAffinity::Downstream,
    };
    if backward {
        editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
            context, candidate, position,
        )
    } else {
        editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
            context, candidate, position,
        )
    }
    .position
}
