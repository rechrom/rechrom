// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:706-852,931-1264.
use super::{
    edit_command::PasswordEchoBehavior,
    text_insertion::ITextInsertionEngine,
    typing_command::{CommandType, TypingCommand, TypingCommandState},
    typing_deletion::{TypingDeletionContext, TypingDeletionResult},
};
pub use crate::core::editing::editing_owners::ImeTypingSelection;
use crate::core::editing::frame_editing::TypingHost;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub struct TypingText<'a> {
    pub text: &'a [u16],
    pub selection: &'a ImeTypingSelection,
    pub incremental: bool,
    pub echo: PasswordEchoBehavior,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingBreak {
    Line,
    Paragraph,
    QuotedParagraph,
}

impl TypingBreak {
    pub(super) fn Command(self) -> CommandType {
        match self {
            Self::Line => CommandType::InsertLineBreak,
            Self::Paragraph => CommandType::InsertParagraph,
            Self::QuotedParagraph => CommandType::InsertQuotedParagraph,
        }
    }
}

// Kept: one replaceable owner sequences runs, bare returns and directional
// deletes. The frame keeps the open command and handles input publication.
pub trait ITypingEngine {
    fn InsertText(
        &self,
        context: &TypingContext<'_>,
        input: TypingText<'_>,
    ) -> Option<ImeTypingSelection>;
    fn InsertBreak(&self, context: &TypingContext<'_>, kind: TypingBreak) -> bool;
    fn Delete(&self, context: &TypingDeletionContext<'_>) -> TypingDeletionResult;
}

pub struct TypingContext<'a> {
    pub(super) typing: &'a TypingCommand,
    pub(super) host: &'a TypingHost<'a, 'a>,
    pub(super) command: &'a Rc<TypingCommandState>,
}
impl TypingContext<'_> {
    pub fn EndingSelection(&self) -> ImeTypingSelection {
        self.command.composite.EndingSelection()
    }

    pub fn StartsInTable(&self, at: &ImeTypingSelection) -> bool {
        self.host
            .SelectionStartsInTableStructure(at, &self.command.composite)
    }

    pub fn CanInsertNewline(&self, at: &ImeTypingSelection) -> Option<bool> {
        let text = self.host.BeforeTextInserted(&[10], at)?;
        self.host.IsValid(at).then_some(!text.is_empty())
    }

    pub fn InsertRun(
        &self,
        engine: &dyn ITextInsertionEngine,
        run: TypingText<'_>,
    ) -> Option<ImeTypingSelection> {
        let ending = self.host.InsertTextRun(
            engine,
            run,
            &self.command.composite,
            self.command.Composing(),
        )?;
        self.typing.TypingAddedToOpenCommand(
            self.host,
            self.command,
            &ending,
            CommandType::InsertText,
            Some(run.text),
        );
        Some(ending)
    }

    pub fn InsertBreak(
        &self,
        at: &ImeTypingSelection,
        kind: TypingBreak,
    ) -> Option<ImeTypingSelection> {
        let command = &self.command.composite;
        let ending = match kind {
            TypingBreak::Line => self.host.InsertLineBreak(at, command),
            TypingBreak::Paragraph => self.host.InsertParagraphSeparator(at, command),
            TypingBreak::QuotedParagraph => self
                .host
                .InsertParagraphSeparatorInQuotedContent(at, command),
        }?;
        self.typing.TypingAddedToOpenCommand(
            self.host,
            self.command,
            &ending,
            kind.Command(),
            None,
        );
        Some(ending)
    }
}
