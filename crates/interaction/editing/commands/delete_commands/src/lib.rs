//! Deletion and kill-ring commands, editor_command.cc:430-659,693-716,1065-1120.
//! The parent lends the current frame after command and EditContext checks.
#![allow(non_snake_case)]

mod delete;
mod yank;

use interaction_editing_core::core::editing::{
    commands::editor_command_table::{
        EditingCommandType as Command, EditorCommandSource as Source,
    },
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    local_frame_selection::PageFrameSelection,
};

pub struct DeleteCommandContext<'a> {
    pub command: Command,
    pub source: Source,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> DeleteCommandContext<'a> {
    pub fn new(dispatch: &'a dyn EditingEventDispatch, command: Command, source: Source) -> Self {
        Self {
            command,
            source,
            dispatch,
        }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }

    pub fn FrameSelection(&self) -> &PageFrameSelection {
        self.dispatch.FrameSelection()
    }
}

// Kept: embedders can replace deletion and native kill-ring behavior while
// retaining EditorCommand routing and the live frame selection.
pub trait IDeleteCommandEngine {
    fn Execute(&self, ctx: &DeleteCommandContext<'_>) -> Result<bool, EditorCommandError>;
}

pub struct DeleteCommandEngine;

impl IDeleteCommandEngine for DeleteCommandEngine {
    fn Execute(&self, ctx: &DeleteCommandContext<'_>) -> Result<bool, EditorCommandError> {
        match ctx.command {
            Command::Yank | Command::YankAndSelect => {
                ctx.Yank().map_err(EditorCommandError::KillRing)
            }
            _ => ctx.Delete().map_err(EditorCommandError::Aborted),
        }
    }
}
