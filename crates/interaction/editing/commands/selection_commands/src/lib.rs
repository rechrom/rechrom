//! editor_command.cc:325-342,884-943,1044-1082. SelectAll and Unselect
//! have their own eligibility rules. Range commands require a visible
//! selection and, for a binding, selection focus.
#![allow(non_snake_case)]

mod mark;
mod transpose;

use interaction_editing_core::core::editing::{
    commands::{
        command::{EditingCommandType as Command, EditorCommandSource as Source},
        local_editor_commands::editor_command_queries::CommandQuery,
    },
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    editing_position_context::{CommandQueryError, ISelectionCommandQuery},
    local_frame_selection::PageFrameSelection,
    set_selection_options::{SetSelectionBy, SetSelectionOptions},
    text_granularity::TextGranularity as G,
};
use layout::values::DOMSelection;

pub struct SelectionCommandContext<'a> {
    pub command: Command,
    pub source: Source,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> SelectionCommandContext<'a> {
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

    pub fn FrameSelection(&self) -> &PageFrameSelection {
        self.dispatch.FrameSelection()
    }
}

impl SelectionCommandContext<'_> {
    fn CurrentVisibleSelection(&self) -> Option<DOMSelection> {
        self.FrameSelection()
            .CreateVisibleSelection(self.FrameSelection().Current())
    }

    fn HasVisibleSelection(&self) -> bool {
        let frame = self.FrameSelection();
        let current = frame.Current();
        frame
            .SelectionView()
            .VisibleSelectionForCommand(frame.DocumentOwner(), current)
            .is_some_and(|(selection, editable_caret)| {
                selection.anchor != selection.focus || editable_caret
            })
    }

    fn Geometry<T>(
        &self,
        read: impl FnOnce(&dyn ISelectionCommandQuery) -> T,
    ) -> Result<T, EditorCommandError> {
        let frame = self.FrameSelection();
        frame
            .SelectionView()
            .WithCommandPositions(frame.DocumentOwner(), read)
            .map_err(|error| {
                EditorCommandError::RequiredPort(match error {
                    CommandQueryError::MissingTextSettings => "editor selection environment",
                    CommandQueryError::MissingLayout => "resident editor selection geometry",
                })
            })
    }

    fn Expand(&self, granularity: G) -> Result<bool, EditorCommandError> {
        let Some(selection) = self.FrameSelection().Current() else {
            return Ok(false);
        };
        let Some(selection) =
            self.Geometry(|ctx| ctx.NormalizedRange(selection, Some(granularity)))?
        else {
            return Ok(false);
        };
        if selection.anchor == selection.focus {
            return Ok(false);
        }
        self.FrameSelection().SetSelection(
            Some(selection),
            SetSelectionOptions {
                should_close_typing: true,
                ..Default::default()
            },
        );
        Ok(true)
    }
}

// Kept: selection commands can be replaced independently of caret movement
// and of the selection owner used by pointer input and DOM Selection.
pub trait ISelectionCommandEngine {
    fn Execute(&self, ctx: &SelectionCommandContext<'_>) -> Result<bool, EditorCommandError>;
}

pub struct SelectionCommandEngine;

impl ISelectionCommandEngine for SelectionCommandEngine {
    fn Execute(&self, ctx: &SelectionCommandContext<'_>) -> Result<bool, EditorCommandError> {
        let query = CommandQuery(ctx.dispatch);
        if ctx.source == Source::kDom && query.HasActiveEditContext() {
            return Ok(false);
        }
        let frame = ctx.FrameSelection();
        frame.PrepareEditing();
        match ctx.command {
            Command::SelectAll => {
                let by = match ctx.source {
                    Source::kDom => SetSelectionBy::kSystem,
                    Source::kMenuOrKeyBinding => SetSelectionBy::kUser,
                };
                return ctx.dispatch.SelectAll(by);
            }
            Command::Unselect => {
                if !ctx.HasVisibleSelection() {
                    return Ok(false);
                }
                frame.ClearSelection();
                return Ok(true);
            }
            _ => {}
        }
        if (ctx.source == Source::kMenuOrKeyBinding && !query.SelectionHasFocus())
            || !ctx.HasVisibleSelection()
        {
            return Ok(false);
        }
        match ctx.command {
            Command::SelectWord => ctx.Expand(G::kWord),
            Command::SelectLine => ctx.Expand(G::kLine),
            Command::SelectParagraph => ctx.Expand(G::kParagraph),
            Command::SelectSentence => ctx.Expand(G::kSentence),
            Command::SetMark
            | Command::SelectToMark
            | Command::SwapWithMark
            | Command::DeleteToMark => ctx.ExecuteMark(),
            Command::Transpose => ctx.Transpose(),
            _ => Ok(false),
        }
    }
}
