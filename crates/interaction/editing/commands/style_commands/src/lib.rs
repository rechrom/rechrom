//! StyleCommands on the frame's current selection (style_commands.cc:56-697).
//! The editor owns command admission, input events and the undo stack.
#![allow(non_snake_case)]

mod execute;
mod query;

use interaction_editing_core::core::editing::{
    commands::editor_command_table::{
        EditingCommandType, EditingTriState, EditorCommandSource, EditorInternalCommand,
    },
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
};

/// One resolved command. The view borrows the frame only for this call.
pub struct StyleCommandContext<'a> {
    pub source: EditorCommandSource,
    descriptor: &'static EditorInternalCommand,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> StyleCommandContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        descriptor: &'static EditorInternalCommand,
        source: EditorCommandSource,
    ) -> Self {
        Self {
            source,
            descriptor,
            dispatch,
        }
    }
    pub fn Command(&self) -> EditingCommandType {
        self.descriptor.command_type
    }
    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }
}

// Kept: embedders can replace CSS command semantics and their queries
// together while retaining native clipboard, block commands and undo.
pub trait IStyleCommandEngine: 'static {
    fn State(&self, ctx: &StyleCommandContext<'_>) -> Result<EditingTriState, EditorCommandError>;
    fn Value(&self, ctx: &StyleCommandContext<'_>) -> Result<String, EditorCommandError>;
    fn Execute(
        &self,
        ctx: &StyleCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError>;
}

pub struct StyleCommandEngine;

impl IStyleCommandEngine for StyleCommandEngine {
    fn State(&self, ctx: &StyleCommandContext<'_>) -> Result<EditingTriState, EditorCommandError> {
        query::State(ctx, ctx.descriptor.state).map_err(EditorCommandError::Aborted)
    }
    fn Value(&self, ctx: &StyleCommandContext<'_>) -> Result<String, EditorCommandError> {
        query::Value(ctx, ctx.descriptor.value).map_err(EditorCommandError::Aborted)
    }
    fn Execute(
        &self,
        ctx: &StyleCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        execute::Execute(ctx, value)
    }
}
