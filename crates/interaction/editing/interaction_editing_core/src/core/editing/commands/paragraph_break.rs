// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:837-852,952-985
//! and composite_edit_command.cc:1994-2214.
use super::{paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand};
use crate::core::editing::position::Position;

pub type ParagraphBreakPosition = Position<u64>;
pub type ParagraphBreakResult<T = ParagraphBreakPosition> = EditResult<T>;

/// A typing selection may need deletion. Paste has already done that work
/// and supplies the resulting caret, including when splitting a mail quote.
pub enum ParagraphBreak<'a> {
    Line(ParagraphBreakPosition, ParagraphBreakPosition),
    Paragraph(ParagraphBreakPosition, ParagraphBreakPosition),
    BeforePaste(ParagraphBreakPosition),
    AfterPaste {
        caret: ParagraphBreakPosition,
        pasted_quote: bool,
    },
    SplitQuote(&'a ParagraphBreakPosition),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphExit {
    MailQuote,
    ListItem,
}

#[derive(Clone, Copy, Default)]
pub struct BlockPlaceholderFacts {
    pub block_flow: bool,
    pub height_zero: bool,
    pub empty_list_item: bool,
}

// Kept: one installed editor child owns structural breaks for typing,
// deletion and paste. All mutations belong to the caller's composite edit.
pub trait IParagraphBreakEngine {
    fn Insert(
        &self,
        command: &StructuralCommand,
        request: ParagraphBreak<'_>,
    ) -> ParagraphBreakResult;

    /// Outside a mail quote the original selection must survive unchanged.
    fn InsertInQuote(
        &self,
        command: &StructuralCommand,
        anchor: ParagraphBreakPosition,
        focus: ParagraphBreakPosition,
    ) -> ParagraphBreakResult<Option<ParagraphBreakPosition>>;

    fn ExitEmpty(
        &self,
        command: &StructuralCommand,
        caret: &ParagraphBreakPosition,
        kind: ParagraphExit,
    ) -> ParagraphBreakResult<bool>;
}
