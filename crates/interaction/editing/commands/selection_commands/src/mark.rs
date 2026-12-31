//! editor_command.cc:382-396,617-641,911-964. The frame retains the
//! mark across commands. Never hold the editor across script dispatch.
use super::{Command, EditorCommandError, SelectionCommandContext, SetSelectionOptions, EQ, ER};
use interaction_editing_core::core::editing::{
    editing_owners::ImeTypingSelection, ime::local_input_method_controller::DeleteEditorSelection,
};

impl SelectionCommandContext<'_> {
    fn SetMark(&self) {
        let selection = self.CurrentVisibleSelection().map(ImeTypingSelection);
        self.dispatch
            .EditingOwners()
            .ime_typing
            .editor
            .SetMarkSelection(selection, self.FrameSelection().SelectionIsDirectional());
    }

    pub(super) fn ExecuteMark(&self) -> Result<bool, EditorCommandError> {
        if self.command == Command::SetMark {
            self.SetMark();
            return Ok(true);
        }
        let frame = self.FrameSelection();
        let mark = self.dispatch.EditingOwners().ime_typing.editor.Mark();
        let Some(mark) = frame.CreateVisibleSelection(mark.map(|s| s.0)) else {
            return Ok(false);
        };
        let Some(selection) = self.CurrentVisibleSelection() else {
            return Ok(false);
        };
        if self.command == Command::SwapWithMark {
            let directional = self
                .dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .MarkIsDirectional();
            self.SetMark();
            frame.SetSelection(
                Some(mark),
                SetSelectionOptions {
                    is_directional: directional,
                    ..Default::default()
                },
            );
            return Ok(true);
        }
        let ER::Selection(union) = self.Geometry(EQ::Union { selection, mark })? else {
            return Err(EditorCommandError::RequiredPort("mark selection union"));
        };
        if let Some(union) = union {
            frame.SetSelection(
                Some(union),
                SetSelectionOptions {
                    should_close_typing: true,
                    ..Default::default()
                },
            );
        } else if self.command == Command::SelectToMark {
            return Ok(false);
        }
        if self.command == Command::DeleteToMark {
            DeleteEditorSelection(self.dispatch).map_err(EditorCommandError::Aborted)?;
            frame.PrepareEditing();
            self.SetMark();
        }
        Ok(true)
    }
}
