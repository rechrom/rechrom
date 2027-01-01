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
//! Word movement for a flat-tree caret. The caller resolves logical
//! direction and the host's convention for spaces after the word.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    editing_utilities::IsWhitespace,
    position::{Position, PositionWithAffinity, TextAffinity},
    selection_modifier::IWordNavigationQuery,
    text_segments::{TextSegmentFinder, TextSegmentPosition},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordNavigation {
    Previous,
    Next { skip_spaces: bool },
}

// Kept: word movement can be replaced independently of word selection
// and marker expansion. Both still use the same text break service.
pub trait IWordNavigationEngine {
    fn WordPosition(
        &self,
        geometry: &dyn IWordNavigationQuery,
        start: &PositionWithAffinity<u64>,
        movement: WordNavigation,
    ) -> PositionWithAffinity<u64>;
}

pub struct WordNavigationEngine;

impl IWordNavigationEngine for WordNavigationEngine {
    fn WordPosition(
        &self,
        geometry: &dyn IWordNavigationQuery,
        start: &PositionWithAffinity<u64>,
        movement: WordNavigation,
    ) -> PositionWithAffinity<u64> {
        match movement {
            WordNavigation::Previous => PreviousWordPosition(geometry, &start.position),
            WordNavigation::Next { skip_spaces } => {
                NextWordPosition(geometry, &start.position, skip_spaces)
            }
        }
    }
}

// Source position_units_word.cc:227-281,373-382,431-438.
fn IsWordBreak(ch: u16) -> bool {
    (foundation::unicode::IsPrintableChar(ch as i32) && !IsWhitespace(ch))
        || (0xd800..=0xdfff).contains(&ch)
        || matches!(ch, 0x0a | 0x0d | 0x5f)
}
fn IsWordBoundary(ch: u16) -> bool {
    foundation::unicode::IsPunct(ch as i32)
        || foundation::unicode::IsSymbol(ch as i32)
        || (0xd800..=0xdfff).contains(&ch)
}
struct PreviousWordFinder<'a> {
    context: &'a dyn IWordNavigationQuery,
    first: bool,
}
impl TextSegmentFinder for PreviousWordFinder<'_> {
    fn Find(&mut self, text: &[u16], offset: usize) -> TextSegmentPosition {
        assert!(offset <= text.len());
        if !self.first && !text.is_empty() && offset > 0 && IsWordBreak(text[offset - 1]) {
            return TextSegmentPosition::Before(offset);
        }
        self.first = false;
        if offset == 0 || text.is_empty() {
            return TextSegmentPosition::None;
        }
        let mut punctuation = None;
        let mut boundary = self.context.PrecedingWordBoundary(text, offset);
        while let Some(runner) = boundary {
            if runner < text.len() && IsWordBoundary(text[runner]) {
                if runner > 0 && foundation::unicode::IsAlphanumeric(text[runner - 1] as i32) {
                    return TextSegmentPosition::Before(runner);
                }
                punctuation = Some(runner);
            } else {
                if let Some(punctuation) = punctuation {
                    return TextSegmentPosition::Before(punctuation);
                }
                if runner < text.len() && IsWordBreak(text[runner]) {
                    return TextSegmentPosition::Before(runner);
                }
            }
            boundary = self.context.PrecedingWordBoundary(text, runner);
        }
        TextSegmentPosition::Before(0)
    }
}
fn PreviousWordPosition(
    context: &dyn IWordNavigationQuery,
    start: &Position<u64>,
) -> PositionWithAffinity<u64> {
    if start.IsNull() {
        return Default::default();
    }
    let previous = context.FindBoundary(
        start,
        &mut PreviousWordFinder {
            context,
            first: true,
        },
        true,
    );
    context.AdjustForEditingBoundary(
        PositionWithAffinity {
            position: previous,
            affinity: TextAffinity::Downstream,
        },
        start,
        false,
    )
}

// position_units_word.cc:102-225,349-363.
struct NextWordFinder<'a> {
    context: &'a dyn IWordNavigationQuery,
    first: bool,
    skip_spaces: bool,
}
fn line_break(unit: u16) -> bool {
    matches!(unit, 10 | 13)
}
impl NextWordFinder<'_> {
    fn SkipWhitespaceIfNeeded(&self, text: &[u16], offset: usize) -> TextSegmentPosition {
        if self.skip_spaces {
            for runner in offset..text.len() {
                let unit = text[runner];
                if !(IsWhitespace(unit) || foundation::unicode::Direction(unit) == 9)
                    || line_break(unit)
                {
                    return TextSegmentPosition::Before(runner);
                }
            }
        }
        TextSegmentPosition::Before(offset)
    }
}
impl TextSegmentFinder for NextWordFinder<'_> {
    fn Find(&mut self, text: &[u16], offset: usize) -> TextSegmentPosition {
        assert!(offset <= text.len());
        if !self.first && offset < text.len() && IsWordBreak(text[offset]) {
            return self.SkipWhitespaceIfNeeded(text, offset);
        }
        self.first = false;
        if offset == text.len() || text.is_empty() {
            return TextSegmentPosition::None;
        }
        let mut punctuation = None;
        let mut space_before_punctuation = false;
        let mut boundary = self.context.FollowingWordBoundary(text, offset);
        while let Some(runner) = boundary {
            assert!(runner <= text.len());
            let pending = self.skip_spaces && punctuation.is_some() && space_before_punctuation;
            // WTF String's code-unit accessor at length is its zero terminator.
            if line_break(text.get(runner).copied().unwrap_or(0)) {
                if foundation::RuntimeEnabledFeatures::WordSkipSpacesPunctuationFixEnabled()
                    && pending
                {
                    return self.SkipWhitespaceIfNeeded(text, punctuation.unwrap());
                }
                return self.SkipWhitespaceIfNeeded(text, runner);
            }
            if runner < text.len() && IsWordBoundary(text[runner]) {
                if foundation::unicode::IsAlphanumeric(text[runner - 1] as i32) {
                    return self.SkipWhitespaceIfNeeded(text, runner);
                }
                if self.skip_spaces
                    && punctuation.is_none()
                    && runner > 0
                    && IsWhitespace(text[runner - 1])
                {
                    punctuation = Some(runner);
                    space_before_punctuation = true;
                }
                boundary = self.context.FollowingWordBoundary(text, runner);
                continue;
            }
            if pending {
                return self.SkipWhitespaceIfNeeded(text, punctuation.unwrap());
            }
            if runner < text.len()
                && (IsWordBreak(text[runner - 1])
                    || (self.skip_spaces
                        && IsWhitespace(text[runner - 1])
                        && IsWordBreak(text[runner])))
            {
                return self.SkipWhitespaceIfNeeded(text, runner);
            }
            boundary = self.context.FollowingWordBoundary(text, runner);
        }
        if text.last() != Some(&10) {
            TextSegmentPosition::After(text.len() - 1)
        } else {
            TextSegmentPosition::None
        }
    }
}
fn NextWordPosition(
    context: &dyn IWordNavigationQuery,
    start: &Position<u64>,
    skip_spaces: bool,
) -> PositionWithAffinity<u64> {
    if start.IsNull() {
        return Default::default();
    }
    let next = context.FindBoundary(
        start,
        &mut NextWordFinder {
            context,
            first: true,
            skip_spaces,
        },
        false,
    );
    let adjusted = context.AdjustForEditingBoundary(
        PositionWithAffinity {
            position: next,
            affinity: TextAffinity::Downstream,
        },
        start,
        true,
    );
    debug_assert!(adjusted.affinity == TextAffinity::Downstream);
    adjusted
}

#[cfg(test)]
mod tests {
    use super::*;
    use interaction_editing_core::core::editing::selection_modifier::{
        IEditingBoundaryQuery, ITextNavigationQuery,
    };

    struct Run<'a>(&'a [u16]);

    impl IEditingBoundaryQuery for Run<'_> {
        fn AdjustForEditingBoundary(
            &self,
            candidate: PositionWithAffinity<u64>,
            start: &Position<u64>,
            forward: bool,
        ) -> PositionWithAffinity<u64> {
            assert_eq!(candidate.position.AnchorNode(), start.AnchorNode());
            assert_eq!(
                candidate.position.OffsetInAnchor() > start.OffsetInAnchor(),
                forward
            );
            candidate
        }
    }

    impl ITextNavigationQuery for Run<'_> {
        fn FindBoundary(
            &self,
            start: &Position<u64>,
            finder: &mut dyn TextSegmentFinder,
            _: bool,
        ) -> Position<u64> {
            let TextSegmentPosition::Before(offset) = finder.Find(self.0, start.OffsetInAnchor())
            else {
                panic!("expected a word boundary")
            };
            Position::new(*start.AnchorNode().unwrap(), offset)
        }
    }

    impl IWordNavigationQuery for Run<'_> {
        fn PrecedingWordBoundary(&self, _: &[u16], offset: usize) -> Option<usize> {
            [4, 3, 0].into_iter().find(|&edge| edge < offset)
        }
        fn FollowingWordBoundary(&self, _: &[u16], offset: usize) -> Option<usize> {
            [3, 4, 7].into_iter().find(|&edge| edge > offset)
        }
    }

    #[test]
    fn word_navigation_uses_borrowed_run_without_a_document_or_layout() {
        let text = "one two".encode_utf16().collect::<Vec<_>>();
        let run = Run(&text);
        let step = |offset, movement| {
            WordNavigationEngine
                .WordPosition(
                    &run,
                    &PositionWithAffinity {
                        position: Position::new(42, offset),
                        affinity: TextAffinity::Downstream,
                    },
                    movement,
                )
                .position
                .OffsetInAnchor()
        };
        assert_eq!(step(0, WordNavigation::Next { skip_spaces: true }), 4);
        assert_eq!(step(7, WordNavigation::Previous), 4);
    }
}
