// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/insert_paragraph_separator_command.cc:246-697,
//! insert_line_break_command.cc:76-267 and break_blockquote_command.cc:105-333.
#![allow(non_snake_case)]

mod exit;
mod line;
mod paragraph;
mod quote;

pub use interaction_editing_core::core::editing::commands::paragraph_break::{
    IParagraphBreakEngine, ParagraphBreak, ParagraphBreakPosition, ParagraphBreakResult,
    ParagraphExit,
};
use interaction_editing_core::core::editing::commands::structural_editing_context::StructuralCommand;

pub struct ParagraphBreakEngine;

impl IParagraphBreakEngine for ParagraphBreakEngine {
    fn Insert(
        &self,
        command: &StructuralCommand,
        request: ParagraphBreak<'_>,
    ) -> ParagraphBreakResult {
        let delete_range = |anchor, focus| {
            if anchor == focus {
                Ok(anchor)
            } else {
                command.DeleteSelection((anchor, focus), Default::default())
            }
        };
        match request {
            ParagraphBreak::Line(anchor, focus) => {
                line::AtCaret(command, delete_range(anchor, focus)?)
            }
            ParagraphBreak::Paragraph(anchor, focus) => {
                paragraph::Insert(command, delete_range(anchor, focus)?, false, false)
            }
            ParagraphBreak::BeforePaste(caret) => paragraph::Insert(command, caret, false, false),
            ParagraphBreak::AfterPaste {
                caret,
                pasted_quote,
            } => paragraph::Insert(command, caret, true, pasted_quote),
            ParagraphBreak::SplitQuote(caret) => {
                quote::BreakBlockquoteCommand::ApplyAtCaret(command, caret)
            }
        }
    }

    fn InsertInQuote(
        &self,
        command: &StructuralCommand,
        anchor: ParagraphBreakPosition,
        focus: ParagraphBreakPosition,
    ) -> ParagraphBreakResult<Option<ParagraphBreakPosition>> {
        quote::BreakBlockquoteCommand::InsertParagraphSeparatorInQuotedContent(
            command,
            (anchor, focus),
        )
    }

    fn ExitEmpty(
        &self,
        command: &StructuralCommand,
        caret: &ParagraphBreakPosition,
        kind: ParagraphExit,
    ) -> ParagraphBreakResult<bool> {
        match kind {
            ParagraphExit::MailQuote => {
                exit::BreakOutOfEmptyMailBlockquotedParagraph(command, caret)
            }
            ParagraphExit::ListItem => Ok(exit::BreakOutOfEmptyListItem(command, caret)?.is_some()),
        }
    }
}
