//! EditorCommand support, enablement and live selection queries.
use super::table::{Lookup, State, Value};
use super::{
    execute, EditingTriState, EditorCommandContext, EditorCommandEngine, EditorCommandError,
    IEditorCommandEngine,
};
use interaction_editing_core::core::editing::{
    commands::local_editor_commands::editor_command_queries::CommandQuery,
    editor::EditorParagraphSeparator,
};

impl EditorCommandContext<'_> {
    fn Supported(&self) -> Option<&'static super::table::Descriptor> {
        Lookup(self.command).filter(|d| d.IsSupported(&CommandQuery(self.dispatch), self.source))
    }
}

impl IEditorCommandEngine for EditorCommandEngine {
    fn Execute(
        &self,
        ctx: &EditorCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        execute::Execute(self, ctx, value)
    }
    fn IsSupported(&self, ctx: &EditorCommandContext<'_>) -> bool {
        ctx.Supported().is_some()
    }
    fn IsEnabled(&self, ctx: &EditorCommandContext<'_>) -> Result<bool, EditorCommandError> {
        ctx.dispatch.FrameSelection().PrepareEditing();
        Lookup(ctx.command).map_or(Ok(false), |d| {
            self.Enabled(ctx, d)
                .map_err(EditorCommandError::RequiredPort)
        })
    }
    fn State(&self, ctx: &EditorCommandContext<'_>) -> Result<EditingTriState, EditorCommandError> {
        let command = ctx.command;
        let Some(descriptor) = ctx.Supported() else {
            return Ok(EditingTriState::kFalse);
        };
        ctx.dispatch.FrameSelection().PrepareEditing();
        match descriptor.state {
            State::None => Ok(EditingTriState::kFalse),
            State::List => self.list.State(&self.Paragraph(ctx)),
            State::Style => self.style.State(&super::StyleCommandContext::new(
                ctx.dispatch,
                command,
                ctx.source,
            )),
        }
    }
    fn Value(&self, ctx: &EditorCommandContext<'_>) -> Result<String, EditorCommandError> {
        let command = ctx.command;
        let Some(descriptor) = ctx.Supported() else {
            return Ok(String::new());
        };
        ctx.dispatch.FrameSelection().PrepareEditing();
        Ok(match descriptor.value {
            Value::Empty => String::new(),
            Value::FormatBlock => return self.format.Value(&self.Paragraph(ctx)),
            Value::StateOrNull if descriptor.state == State::None => String::new(),
            Value::StateOrNull => (self.State(ctx)? == EditingTriState::kTrue).to_string(),
            Value::DefaultParagraphSeparator => match ctx
                .dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .DefaultParagraphSeparator()
            {
                EditorParagraphSeparator::kIsDiv => "div".into(),
                _ => "p".into(),
            },
            Value::Style => self.style.Value(&super::StyleCommandContext::new(
                ctx.dispatch,
                command,
                ctx.source,
            ))?,
        })
    }
}
