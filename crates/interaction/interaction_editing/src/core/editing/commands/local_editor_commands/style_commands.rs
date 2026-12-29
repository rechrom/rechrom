//! Menu/key-binding style commands enter the retained Editor and ApplyStyle.
use crate::core::editing::editing_event_dispatch::{EditorCommandError, EditingEventDispatch};
use crate::core::editing::commands::{
    editor_command_input_type::{CommandInputTypeContext, InputTypeFromCommandType},
    editor_command_table::{EditingCommandType, EditorCommandSource},
    style_commands::{IsStyleCommand, StyleWithCssValue},
};
use interaction_event_dispatch::core::events::input_event::InputType as I;
impl<'d> dyn EditingEventDispatch + 'd {
    pub fn ExecuteStyleCommand(
        &self,
        command_type: EditingCommandType,
        value: &str,
        source: EditorCommandSource,
    ) -> Option<Result<bool, EditorCommandError>> {
        let command = command_type.Descriptor()?.execute;
        if !style::editing_style::ENABLED || !IsStyleCommand(command) {
            return None;
        }
        let result = (|| {
            if let Some(should_style_with_css) = StyleWithCssValue(command, value) {
                self.EditingOwners()
                    .ime_typing
                    .editor
                    .SetShouldStyleWithCss(should_style_with_css);
                return Ok(true);
            }
            if (source == EditorCommandSource::kMenuOrKeyBinding
                && !crate::core::editing::ime::local_input_method_controller::CanExecuteEditingCommand(self))
                || !crate::core::editing::ime::local_input_method_controller::PasteCanEditRichly(self)
            {
                return Ok(false);
            }
            struct InputContext<'a>(&'a dyn EditingEventDispatch);
            impl CommandInputTypeContext for InputContext<'_> {
                fn CanEditRichly(&self) -> bool {
                    crate::core::editing::ime::local_input_method_controller::PasteCanEditRichly(self.0)
                }
                fn VisibleSelectionIsRange(&self) -> bool {
                    self.0
                        .FrameSelection()
                        .CreateVisibleSelection(self.0.FrameSelection().Current())
                        .is_some_and(|selection| selection.anchor != selection.focus)
                }
            }
            let input_type = InputTypeFromCommandType(command_type, &InputContext(self));
            let document = self.KeyboardTargets().DocumentOwner();
            let identity = document.borrow().GetDocument().RootHandle().Identity();
            if input_type != I::kNone {
                if !self.EditingBeforeInputFromSource(command_type, input_type, source)? {
                    return Ok(true);
                }
            }
            if !self.FrameSelection().IsAvailable()
                || document.borrow().GetDocument().RootHandle().Identity() != identity
            {
                return Ok(false);
            }
            if source == EditorCommandSource::kMenuOrKeyBinding
                && self
                    .InputMethodState()
                    .as_ref()
                    .is_some_and(|state| state.GetActiveEditContext().is_some())
                && matches!(
                    command_type,
                    EditingCommandType::ToggleBold
                        | EditingCommandType::ToggleItalic
                        | EditingCommandType::ToggleUnderline
                )
            {
                return Ok(true);
            }
            self.FrameSelection().PrepareEditing();
            crate::core::editing::ime::local_input_method_controller::ExecuteStyleEditorCommand(
                self, command, value,
            )
            .map_err(EditorCommandError::RequiredPort)
        })();
        Some(result)
    }
}
