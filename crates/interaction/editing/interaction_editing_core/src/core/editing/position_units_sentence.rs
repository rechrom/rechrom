// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: position_units_sentence.cc:85-175,205-221,292-309;
// visible_units_sentence.cc:46-60. ICU ownership is supplied by the embedding.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    editing_boundaries,
    position::{Position, PositionWithAffinity, TextAffinity},
    text_segments::{FindBoundary, TextSegmentFinder, TextSegmentPosition},
    visible_position::VisiblePosition,
};

#[derive(Clone, Copy)]
pub enum SentenceTrailingSpaceBehavior {
    IncludeSpace,
    OmitSpace,
}
struct SentenceFinder<'a> {
    context: &'a EditingPositionContext<'a>,
    backward: bool,
    space: SentenceTrailingSpaceBehavior,
}
impl TextSegmentFinder for SentenceFinder<'_> {
    fn Find(&mut self, text: &[u16], mut offset: usize) -> TextSegmentPosition {
        assert!(offset <= text.len());
        if self.backward {
            while offset > 0 && text[offset - 1] == b' ' as u16 {
                offset -= 1;
            }
            self.context
                .PrecedingSentenceBoundary(text, offset)
                .map_or_else(
                    || {
                        if text.is_empty() {
                            TextSegmentPosition::None
                        } else {
                            TextSegmentPosition::Before(0)
                        }
                    },
                    TextSegmentPosition::Before,
                )
        } else {
            while offset < text.len() && text[offset] == b' ' as u16 {
                offset += 1;
            }
            let Some(end) = self.context.FollowingSentenceBoundary(text, offset) else {
                return if text.is_empty() {
                    TextSegmentPosition::None
                } else {
                    TextSegmentPosition::After(text.len())
                };
            };
            if matches!(self.space, SentenceTrailingSpaceBehavior::OmitSpace)
                && end != 0
                && text[end - 1] == b' ' as u16
            {
                return TextSegmentPosition::After(end.saturating_sub(2));
            }
            if end == 0 {
                TextSegmentPosition::Before(0)
            } else {
                TextSegmentPosition::After(end - 1)
            }
        }
    }
}
pub fn StartOfSentencePosition(context: &EditingPositionContext<'_>, position: &Position<u64>) -> Position<u64> {
    if position.IsNull() {
        return position.clone();
    }
    let result = FindBoundary(
        context,
        position,
        &mut SentenceFinder {
            context,
            backward: true,
            space: SentenceTrailingSpaceBehavior::IncludeSpace,
        },
        true,
    );
    editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
        context,
        PositionWithAffinity {
            position: result,
            affinity: TextAffinity::Downstream,
        },
        position,
    )
    .position
}
pub fn EndOfSentence(
    context: &EditingPositionContext<'_>,
    position: &Position<u64>,
    space: SentenceTrailingSpaceBehavior,
) -> PositionWithAffinity<u64> {
    if position.IsNull() {
        return PositionWithAffinity::default();
    }
    let result = FindBoundary(
        context,
        position,
        &mut SentenceFinder {
            context,
            backward: false,
            space,
        },
        false,
    );
    editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
        context,
        PositionWithAffinity {
            position: result,
            affinity: TextAffinity::Downstream,
        },
        position,
    )
}
pub fn EndOfVisibleSentence(
    context: &EditingPositionContext<'_>,
    position: &VisiblePosition<u64>,
    space: SentenceTrailingSpaceBehavior,
) -> VisiblePosition<u64> {
    VisiblePosition::Create(
        context,
        EndOfSentence(context, position.DeepEquivalent(), space),
    )
}
