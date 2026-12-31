//! EditorCommand support, enablement and live selection queries.
use super::{
    execute, EditingTriState, EditorCommandContext, EditorCommandEngine, EditorCommandError,
    IEditorCommandEngine,
};
use interaction_editing_core::core::editing::{
    commands::{
        editor_command_table::{StateFunction, ValueFunction},
        local_editor_commands::editor_command_queries::CommandQuery,
    },
    editor::EditorParagraphSeparator,
};

impl IEditorCommandEngine for EditorCommandEngine {
    fn Execute(
        &self,
        ctx: &EditorCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        execute::Execute(self, ctx, value)
    }
    fn IsSupported(&self, ctx: &EditorCommandContext<'_>) -> bool {
        let command = ctx.command;
        let source = ctx.source;
        command
            .Descriptor()
            .is_some_and(|d| d.IsSupported(&CommandQuery(ctx.dispatch), source))
    }
    fn IsEnabled(&self, ctx: &EditorCommandContext<'_>) -> Result<bool, EditorCommandError> {
        ctx.dispatch.FrameSelection().PrepareEditing();
        ctx.command.Descriptor().map_or(Ok(false), |d| {
            self.Enabled(ctx, d)
                .map_err(EditorCommandError::RequiredPort)
        })
    }
    fn State(&self, ctx: &EditorCommandContext<'_>) -> Result<EditingTriState, EditorCommandError> {
        let command = ctx.command;
        if !self.IsSupported(ctx) {
            return Ok(EditingTriState::kFalse);
        }
        ctx.dispatch.FrameSelection().PrepareEditing();
        let descriptor = command.Descriptor().unwrap();
        match descriptor.state {
            StateFunction::StateNone => Ok(EditingTriState::kFalse),
            StateFunction::StateOrderedList | StateFunction::StateUnorderedList => self.list.State(
                &super::ListCommandContext::new(ctx.dispatch, command, ctx.source),
            ),
            _ => self.style.State(&super::StyleCommandContext::new(
                ctx.dispatch,
                descriptor,
                ctx.source,
            )),
        }
    }
    fn Value(&self, ctx: &EditorCommandContext<'_>) -> Result<String, EditorCommandError> {
        let command = ctx.command;
        if !self.IsSupported(ctx) {
            return Ok(String::new());
        }
        ctx.dispatch.FrameSelection().PrepareEditing();
        let descriptor = command.Descriptor().unwrap();
        Ok(match descriptor.value {
            ValueFunction::ValueEmpty => String::new(),
            ValueFunction::ValueFormatBlock => {
                return self.format.Value(&super::FormatCommandContext::new(
                    ctx.dispatch,
                    command,
                    ctx.source,
                ));
            }
            ValueFunction::ValueStateOrNull if descriptor.state == StateFunction::StateNone => {
                String::new()
            }
            ValueFunction::ValueStateOrNull => {
                (self.State(ctx)? == EditingTriState::kTrue).to_string()
            }
            ValueFunction::ValueDefaultParagraphSeparator => match ctx
                .dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .DefaultParagraphSeparator()
            {
                EditorParagraphSeparator::kIsDiv => "div".into(),
                _ => "p".into(),
            },
            ValueFunction::StyleCommands_ValueBackColor
            | ValueFunction::StyleCommands_ValueForeColor
            | ValueFunction::StyleCommands_ValueFontName
            | ValueFunction::StyleCommands_ValueFontSize
            | ValueFunction::StyleCommands_ValueFontSizeDelta
            | ValueFunction::ValueJustifyOrStateOrNull => self.style.Value(
                &super::StyleCommandContext::new(ctx.dispatch, descriptor, ctx.source),
            )?,
        })
    }
}
