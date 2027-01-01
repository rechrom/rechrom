//! editor_command.cc:347-380,727-734,773-780,1373-1379 and
//! insert_commands.cc:200-222. List toggles and indentation share one
//! paragraph transaction when outdent removes a list item.
#![allow(non_snake_case)]

mod indent;
mod insert;
mod state;

use indent::{IndentOutdentCommand, IndentType};
use insert::{InsertListCommand, ListType};
pub use interaction_editing_core::core::editing::commands::paragraph_editing_context::ParagraphCommandContext as ListCommandContext;
use interaction_editing_core::core::editing::{
    commands::command::{EditingCommandType as Command, EditingTriState},
    editing_event_dispatch::EditorCommandError,
};

// Kept: a frame may replace list state and list mutations together while
// preserving EditorCommand's source, cancellation and live-document guards.
pub trait IListCommandEngine {
    fn State(&self, ctx: &ListCommandContext<'_>) -> Result<EditingTriState, EditorCommandError>;
    fn Execute(&self, ctx: &ListCommandContext<'_>) -> Result<bool, EditorCommandError>;
}

pub struct ListCommandEngine;

impl IListCommandEngine for ListCommandEngine {
    fn State(&self, ctx: &ListCommandContext<'_>) -> Result<EditingTriState, EditorCommandError> {
        let ordered = match ctx.command {
            Command::InsertOrderedList => true,
            Command::InsertUnorderedList => false,
            _ => return Ok(EditingTriState::kFalse),
        };
        Ok(state::ListState(&ctx.Query(), ordered))
    }

    fn Execute(&self, ctx: &ListCommandContext<'_>) -> Result<bool, EditorCommandError> {
        match ctx.command {
            Command::InsertOrderedList => ctx.Apply(&InsertListCommand::new(ListType::Ordered)),
            Command::InsertUnorderedList => ctx.Apply(&InsertListCommand::new(ListType::Unordered)),
            Command::Indent => {
                ctx.Apply(&IndentOutdentCommand::new(IndentType::Indent, ctx.blocks))
            }
            Command::Outdent => {
                ctx.Apply(&IndentOutdentCommand::new(IndentType::Outdent, ctx.blocks))
            }
            _ => Ok(false),
        }
    }
}
