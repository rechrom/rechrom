//! editor_command.cc:803-809,1041-1047,1294-1300,2096-2135.
//! Resolve history again after script. An undo step never spans beforeinput.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    commands::{
        command::{EditingCommandType as Command, EditorCommandSource as Source},
        local_editor_commands::editor_command_queries::CommandQuery,
    },
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    frame_editing::history::WithHistory,
};

pub struct HistoryCommandContext<'a> {
    pub command: Command,
    pub source: Source,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> HistoryCommandContext<'a> {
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
}

// Kept: a replacement history owner supplies availability, event targeting
// and replay together, without replacing the rest of EditorCommand.
pub trait IHistoryCommandEngine {
    fn IsEnabled(&self, ctx: &HistoryCommandContext<'_>) -> bool;
    /// Root editable node for the pending step. None uses the focused target.
    fn BeforeInputTarget(&self, _ctx: &HistoryCommandContext<'_>) -> Option<u64> {
        None
    }
    fn Execute(&self, ctx: &HistoryCommandContext<'_>) -> Result<bool, EditorCommandError>;
}

pub use history_replay::{
    HistoryDirection, HistoryReplayContext, HistoryReplayEngine, IHistoryReplayEngine,
};

pub struct HistoryCommandEngine {
    replay: Box<dyn IHistoryReplayEngine>,
}

impl HistoryCommandEngine {
    pub fn new(replay: Box<dyn IHistoryReplayEngine>) -> Self {
        Self { replay }
    }
}

impl Default for HistoryCommandEngine {
    fn default() -> Self {
        Self::new(Box::new(HistoryReplayEngine))
    }
}

impl IHistoryCommandEngine for HistoryCommandEngine {
    fn IsEnabled(&self, ctx: &HistoryCommandContext<'_>) -> bool {
        let owners = ctx.dispatch.EditingOwners();
        let stack = owners.ime_typing.editor.GetUndoStack();
        match ctx.command {
            Command::Undo => stack.CanUndo(),
            Command::Redo => stack.CanRedo(),
            _ => false,
        }
    }

    fn BeforeInputTarget(&self, ctx: &HistoryCommandContext<'_>) -> Option<u64> {
        if !foundation::RuntimeEnabledFeatures::UseUndoStepElementDispatchBeforeInputEnabled() {
            return None;
        }
        let owners = ctx.dispatch.EditingOwners();
        let stack = owners.ime_typing.editor.GetUndoStack();
        let step = match ctx.command {
            Command::Undo => stack.LastUndoStep(),
            Command::Redo => stack.LastRedoStep(),
            _ => None,
        }?;
        CommandQuery(ctx.dispatch).RootEditableElement(step.StartingSelection().0.anchor.node_id?)
    }

    fn Execute(&self, ctx: &HistoryCommandContext<'_>) -> Result<bool, EditorCommandError> {
        let direction = match ctx.command {
            Command::Undo => HistoryDirection::Undo,
            Command::Redo => HistoryDirection::Redo,
            _ => return Ok(false),
        };
        Ok(WithHistory(ctx.dispatch, direction, |context| {
            self.replay.Replay(context)
        }))
    }
}
