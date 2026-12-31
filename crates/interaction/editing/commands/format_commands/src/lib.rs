//! editor_command.cc:402-411,667-692,811-819,1049-1055,1436-1457.
//! Explicit markup edits share the live selection and the frame's undo step.
#![allow(non_snake_case)]

mod block;
mod inline;

use block::FormatBlockCommand;
use inline::InlineEdit;
pub use interaction_editing_core::core::editing::commands::paragraph_editing_context::ParagraphCommandContext as FormatCommandContext;
use interaction_editing_core::core::editing::{
    commands::editor_command_table::EditingCommandType as Command,
    editing_event_dispatch::EditorCommandError,
};

// Kept: an embedding can replace block value queries together with the
// corresponding markup edits while retaining the parent's event guards.
pub trait IFormatCommandEngine {
    fn Value(&self, ctx: &FormatCommandContext<'_>) -> Result<String, EditorCommandError>;
    fn Execute(
        &self,
        ctx: &FormatCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError>;
}

pub struct FormatCommandEngine;

impl IFormatCommandEngine for FormatCommandEngine {
    fn Value(&self, ctx: &FormatCommandContext<'_>) -> Result<String, EditorCommandError> {
        Ok(match ctx.command {
            Command::FormatBlock => block::FormatBlockValue(&ctx.Query()),
            _ => String::new(),
        })
    }

    fn Execute(
        &self,
        ctx: &FormatCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        match ctx.command {
            Command::FormatBlock => {
                let Some(block) = FormatBlockCommand::FromCommandValue(value) else {
                    return Ok(false);
                };
                ctx.Apply(&block)
            }
            Command::CreateLink if !value.is_empty() => {
                let url = value.encode_utf16().collect::<Vec<_>>().into();
                ctx.Apply(&InlineEdit::CreateLink(url))
            }
            Command::Unlink => ctx.Apply(&InlineEdit::Unlink),
            Command::RemoveFormat => ctx.Apply(&InlineEdit::RemoveFormat),
            _ => Ok(false),
        }
    }
}
