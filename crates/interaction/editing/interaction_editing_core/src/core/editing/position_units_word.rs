/*
 * Copyright (C) 2004, 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights
 * reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/position_units_word.cc:54-99,284-329.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    position::Position,
    selection_adjuster::WordSide,
    text_segments::{FindBoundary, TextSegmentFinder, TextSegmentPosition},
};

// The platform text owner uses its native UI-locale ICU WordBreakIterator.
// No boundary table, regex or alternate segmentation algorithm is supplied.
// The leaves are EditingPositionContext inherent methods.
struct WordFinder<'a> {
    context: &'a EditingPositionContext<'a>,
    side: WordSide,
    first: bool,
    backward: bool,
}
impl TextSegmentFinder for WordFinder<'_> {
    fn Find(&mut self, text: &[u16], mut offset: usize) -> TextSegmentPosition {
        assert!(offset <= text.len());
        if self.first {
            self.first = false;
            if self.backward {
                if self.side == WordSide::NextWordIfOnBoundary {
                    if offset == text.len() {
                        return TextSegmentPosition::After(text.len());
                    }
                    offset += 1;
                } else if offset == 0 {
                    return TextSegmentPosition::Before(0);
                }
            } else if self.side == WordSide::PreviousWordIfOnBoundary {
                if offset == 0 {
                    return TextSegmentPosition::Before(0);
                }
                offset -= 1;
            } else if offset == text.len() {
                return TextSegmentPosition::After(offset);
            }
        }
        if self.backward {
            self.context
                .PrecedingWordBoundary(text, offset)
                .map_or(TextSegmentPosition::None, TextSegmentPosition::Before)
        } else {
            self.context
                .FollowingWordBoundary(text, offset)
                .filter(|&result| result != 0)
                .map_or(TextSegmentPosition::None, |result| {
                    TextSegmentPosition::After(result - 1)
                })
        }
    }
}
pub fn StartOfWordPositionInternal(
    context: &EditingPositionContext<'_>,
    position: &Position<u64>,
    side: WordSide,
) -> Position<u64> {
    FindBoundary(
        context,
        position,
        &mut WordFinder {
            context,
            side,
            first: true,
            backward: true,
        },
        true,
    )
}
pub fn EndOfWordPositionInternal(
    context: &EditingPositionContext<'_>,
    position: &Position<u64>,
    side: WordSide,
) -> Position<u64> {
    FindBoundary(
        context,
        position,
        &mut WordFinder {
            context,
            side,
            first: true,
            backward: false,
        },
        false,
    )
}
// Source: position_units_word.cc:332-345,392-431. Public flat-tree wrappers
// preserve editability adjustment; DOM callers convert at their source facade.
pub fn StartOfWordPosition(
    context: &EditingPositionContext<'_>,
    position: &Position<u64>,
    side: WordSide,
) -> Position<u64> {
    super::editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
        context,
        super::position::PositionWithAffinity {
            position: StartOfWordPositionInternal(context, position, side),
            affinity: super::position::TextAffinity::Downstream,
        },
        position,
    )
    .position
}
pub fn EndOfWordPosition(
    context: &EditingPositionContext<'_>,
    position: &Position<u64>,
    side: WordSide,
) -> Position<u64> {
    super::editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
        context,
        super::position::PositionWithAffinity {
            position: EndOfWordPositionInternal(context, position, side),
            affinity: super::position::TextAffinity::Downstream,
        },
        position,
    )
    .position
}
pub fn MiddleOfWordPosition(
    context: &EditingPositionContext<'_>,
    start: &Position<u64>,
    end: &Position<u64>,
) -> Position<u64> {
    use super::{
        iterators::{text_iterator::RangeLength, text_iterator_behavior::TextIteratorBehavior},
        text_offset_mapping::{InlineContentsIterator, TextOffsetMapping},
    };
    if !context
        .VisibleContext()
        .CompareFlatPositions(start, end)
        .is_some_and(|order| order == std::cmp::Ordering::Less)
    {
        return Position::default();
    }
    let mut middle = RangeLength(
        context,
        start,
        end,
        TextIteratorBehavior::DefaultRangeLengthBehavior(),
    ) / 2;
    let first = InlineContentsIterator::ForwardRangeOf(context, start)
        .next()
        .expect("word starts in inline contents");
    middle += TextOffsetMapping::new(context, &first)
        .expect("word inline range")
        .ComputeTextOffset(start);
    for contents in InlineContentsIterator::ForwardRangeOf(context, start) {
        let mapping = TextOffsetMapping::new(context, &contents).expect("word inline range");
        let length = mapping.GetText().len();
        if middle < length {
            return mapping.GetPositionBefore(middle);
        }
        middle -= length;
    }
    unreachable!("middle of nonempty source word range")
}
