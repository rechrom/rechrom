//! editor_command.cc:382-396,617-641,911-964. The frame retains the
//! mark across commands. Never hold the editor across script dispatch.
use super::{
    visible_selection, Command, EditingPositionContext, EditorCommandError, NativeDOMSelection,
    SelectionCommandContext, SetSelectionOptions, TextAffinity,
};
use interaction_editing_core::core::editing::position::Position;
use interaction_editing_core::core::editing::{
    editing_owners::ImeTypingSelection, frame_editing::DeleteEditorSelection,
};
use std::cmp::Ordering;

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
        let union = self.Geometry(|ctx| {
            let normalized = |s| {
                let visible = ctx.VisibleDOMSelection(s);
                visible_selection::NormalizeSelectionRange(ctx, &visible.anchor, &visible.focus)
            };
            let (a, f) = UnionEphemeralRanges(ctx, normalized(selection)?, normalized(mark)?)?;
            NativeDOMSelection(&a, &f, TextAffinity::Downstream)
        })?;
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

fn UnionEphemeralRanges(
    ctx: &EditingPositionContext<'_>,
    a: (Position<u64>, Position<u64>),
    b: (Position<u64>, Position<u64>),
) -> Option<(Position<u64>, Position<u64>)> {
    // Retain the source endpoint comparisons, including its <= end choice.
    let start = if ctx.ComparePositions(&a.0, &b.0)? != Ordering::Greater {
        a.0
    } else {
        b.0
    };
    let end = if ctx.ComparePositions(&a.1, &b.1)? != Ordering::Greater {
        a.1
    } else {
        b.1
    };
    Some((start, end))
}
