// Copyright (C) 2005, 2006 Apple Computer, Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/commands/insert_paragraph_separator_command.cc:92-697.
//! The editing commands' abort result: a command stops when its live DOM or
//! layout owner changed under it (CompositeEditCommand's EditingState abort).

pub use crate::core::editing::frame_editing::MovingParagraphHost;
use crate::core::editing::position::Position;

use super::{
    block_formatting::IBlockFormattingEngine,
    editor_command_input_type::InputTypeFromCommandType,
    command::{EditingCommandType as Command, EditorCommandSource},
    local_editor_commands::editor_command_queries::CommandQuery,
};
use crate::core::editing::{
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    frame_editing::ApplyParagraphEdit,
};
use interaction_event_dispatch::core::events::input_event::InputType;

pub struct ParagraphCommandContext<'a> {
    pub command: Command,
    pub source: EditorCommandSource,
    pub blocks: &'a dyn IBlockFormattingEngine,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> ParagraphCommandContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        command: Command,
        source: EditorCommandSource,
        blocks: &'a dyn IBlockFormattingEngine,
    ) -> Self {
        Self {
            source,
            blocks,
            dispatch,
            command,
        }
    }
    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }
    pub fn Query(&self) -> CommandQuery<'_> {
        CommandQuery(self.dispatch)
    }
    /// Run a replacement operation on this frame's undo stack. Nested list
    /// operations borrow its host instead of starting a second transaction.
    pub fn Apply(&self, edit: &dyn ParagraphEdit) -> Result<bool, EditorCommandError> {
        // remove_format_command.cc:90-93. The applied input type can differ
        // from the cancelable input type of the editor command.
        let input = match self.command {
            Command::RemoveFormat => InputType::kFormatRemove,
            command => InputTypeFromCommandType(command, self.dispatch.FrameSelection()),
        };
        ApplyParagraphEdit(self.dispatch, edit, input).map_err(EditorCommandError::Aborted)
    }
}

/// Which starting range must be restored by undo. The ending selection
/// always starts at the live DOM range.
#[derive(Clone, Copy)]
pub enum UndoSelection {
    Dom,
    Visible,
}

/// A single operation borrowed for the duration of a CompositeEditCommand.
/// The frame owns the selection, paragraph host, event queue and undo step.
pub trait ParagraphEdit {
    fn UndoSelection(&self) -> UndoSelection {
        UndoSelection::Visible
    }
    fn PreservesTypingStyle(&self) -> bool;
    fn TextDataForInputEvent(&self) -> Option<&[u16]> {
        None
    }
    fn DidApply(&self) -> bool {
        true
    }
    fn Apply(
        &self,
        host: &MovingParagraphHost<'_, '_, '_>,
        start: Position<u64>,
        end: Position<u64>,
    ) -> EditResult;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditingAborted;
pub type EditResult<T = ()> = Result<T, EditingAborted>;
