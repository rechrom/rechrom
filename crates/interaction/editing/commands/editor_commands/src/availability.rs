//! EditorCommand::IsEnabled and CanExecute (editor_command.cc:2096-2198).
//! A disabled clipboard command can still dispatch a cancelable event.
//! The frame decides permission before calling either child operation.
use super::{ClipboardCommand, ClipboardCommandContext, EditorCommandContext, EditorCommandEngine};
use interaction_editing_core::core::editing::commands::{
    editor_command_table::{
        CanExecuteFunction, EditorInternalCommand, EnabledFunction, ExecuteFunction,
    },
    local_editor_commands::editor_command_queries::CommandQuery,
};

impl EditorCommandContext<'_> {
    pub(super) fn Clipboard(
        &self,
        function: ExecuteFunction,
    ) -> Option<ClipboardCommandContext<'_>> {
        use ExecuteFunction::*;
        let command = match function {
            ClipboardCommands_ExecuteCopy => ClipboardCommand::Copy,
            ClipboardCommands_ExecuteCut => ClipboardCommand::Cut,
            ClipboardCommands_ExecutePaste => ClipboardCommand::Paste,
            ClipboardCommands_ExecutePasteAndMatchStyle => ClipboardCommand::PasteAndMatchStyle,
            ClipboardCommands_ExecutePasteGlobalSelection => ClipboardCommand::PasteGlobalSelection,
            _ => return None,
        };
        Some(ClipboardCommandContext::new(
            self.dispatch,
            command,
            self.source,
        ))
    }
}

impl EditorCommandEngine {
    pub(super) fn Enabled(
        &self,
        ctx: &EditorCommandContext<'_>,
        d: &EditorInternalCommand,
    ) -> Result<bool, &'static str> {
        let c = CommandQuery(ctx.dispatch);
        if !d.IsSupported(&c, ctx.source) {
            return Ok(false);
        }
        use EnabledFunction::*;
        let allowed = match d.is_enabled {
            ClipboardCommands_EnabledCopy | ClipboardCommands_EnabledCut => {
                c.CanWriteClipboard(ctx.source)
            }
            ClipboardCommands_EnabledPaste => c.CanReadClipboard(ctx.source),
            _ => return d.EnabledForEditing(&c, ctx.source),
        };
        if !allowed {
            return Ok(false);
        }
        let command = ctx
            .Clipboard(d.execute)
            .ok_or("Invalid clipboard command descriptor")?;
        self.clipboard.IsEnabled(&command)
    }

    pub(super) fn CanExecute(
        &self,
        ctx: &EditorCommandContext<'_>,
        d: &EditorInternalCommand,
    ) -> Result<bool, &'static str> {
        if self.Enabled(ctx, d)? {
            return Ok(true);
        }
        let c = CommandQuery(ctx.dispatch);
        Ok(d.IsSupported(&c, ctx.source)
            && match d.can_execute {
                CanExecuteFunction::CanNotExecuteWhenDisabled => false,
                CanExecuteFunction::ClipboardCommands_CanWriteClipboard => {
                    c.CanWriteClipboard(ctx.source)
                }
                CanExecuteFunction::ClipboardCommands_CanReadClipboard => {
                    c.CanReadClipboard(ctx.source)
                }
            })
    }
}
