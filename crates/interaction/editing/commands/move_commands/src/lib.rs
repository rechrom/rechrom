//! move_commands.cc:65-164,189-661. The selected child interprets movement
//! commands against the caller's frame. The frame owns layout and selection.
#![allow(non_snake_case)]

mod movement;

use interaction_editing_core::core::editing::{
    commands::editor_command_table::{
        EditingCommandType as Command, EditorCommandSource as Source,
    },
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    editing_position_context::{
        EditorSelectionGeometryQuery as EQ, EditorSelectionGeometryResult as ER,
    },
    local_frame_selection::{
        CompositionTextQuery as Q, CompositionTextResult as R, PageFrameSelection,
    },
};

pub struct MoveCommandContext<'a> {
    pub command: Command,
    pub source: Source,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> MoveCommandContext<'a> {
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

// Kept: an embedding may replace movement and page-key behavior while
// retaining the frame's native selection, focus and selectstart dispatch.
pub trait IMoveCommandEngine {
    fn Execute(&self, ctx: &MoveCommandContext<'_>) -> Result<bool, EditorCommandError>;
}

pub struct MoveCommandEngine;

impl IMoveCommandEngine for MoveCommandEngine {
    fn Execute(&self, ctx: &MoveCommandContext<'_>) -> Result<bool, EditorCommandError> {
        let frame = ctx.FrameSelection();
        if let Some((alteration, direction)) = movement::PageMovement(ctx.command) {
            frame.PrepareEditing();
            let Some(selection) = frame.Current() else {
                return Ok(false);
            };
            let settings =
                frame
                    .InteractionTextSettings()
                    .ok_or(EditorCommandError::RequiredPort(
                        "page movement environment",
                    ))?;
            let focused = ctx
                .dispatch
                .KeyboardState()
                .borrow()
                .focused_element
                .map(|element| element.Id());
            let result = frame.CompositionText(Q::EditorSelectionGeometry {
                query: EQ::Page {
                    page_overlap_limit: frame.PageOverlapLimit(),
                    selection,
                    directional: frame.SelectionIsDirectional(),
                    focused,
                    alteration,
                    direction,
                },
                behavior: settings.editing_behavior,
                ui_locale: settings.ui_locale,
            });
            let Some(R::EditorSelectionGeometry(ER::Selection(selection))) = result else {
                return Err(EditorCommandError::RequiredPort("page selection movement"));
            };
            let Some(selection) = selection else {
                return Ok(false);
            };
            frame.SetSelection(
                Some(selection),
                movement::PageMovementSelectionOptions(alteration, settings.editing_behavior),
            );
            return Ok(true);
        }
        let Some((alteration, direction, granularity, returns_modified)) =
            movement::Movement(ctx.command)
        else {
            return Ok(false);
        };
        frame.PrepareEditing();
        if !frame.IsAvailable() {
            return Ok(false);
        }
        let modified = ctx
            .dispatch
            .ModifySelection(alteration, direction, granularity)?;
        Ok(!returns_modified || modified)
    }
}
