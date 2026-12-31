//! Blink ClipboardCommands (clipboard_commands.cc:226-663,819-900).
//! The caller checks permissions. Event targets, selection and clipboard data
//! are resolved anew for each invocation, including calls reentered from JS.
#![allow(non_snake_case)]

mod actions;
mod frame;
mod paste;

use frame::ClipboardCommandsOwner;
use interaction_editing_core::core::editing::{
    commands::editor_command_table::EditorCommandSource as Source,
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardCommand {
    Copy,
    Cut,
    Paste,
    PasteAndMatchStyle,
    PasteGlobalSelection,
}

pub struct ClipboardCommandContext<'a> {
    pub command: ClipboardCommand,
    pub source: Source,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> ClipboardCommandContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        command: ClipboardCommand,
        source: Source,
    ) -> Self {
        Self {
            dispatch,
            command,
            source,
        }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }
}

// Kept: a frame may replace clipboard events and editing together while
// retaining EditorCommand's permissions, key bindings and other commands.
pub trait IClipboardCommandEngine: 'static {
    fn IsEnabled(&self, ctx: &ClipboardCommandContext<'_>) -> Result<bool, &'static str>;
    fn Execute(&self, ctx: &ClipboardCommandContext<'_>) -> Result<bool, &'static str>;
}

pub struct ClipboardCommandEngine;

impl IClipboardCommandEngine for ClipboardCommandEngine {
    fn IsEnabled(&self, ctx: &ClipboardCommandContext<'_>) -> Result<bool, &'static str> {
        use ClipboardCommand::*;
        let owner = ClipboardCommandsOwner::New(ctx.dispatch, ctx.source);
        match ctx.command {
            Copy | Cut => {
                let cut = ctx.command == Cut;
                if cut && ctx.source == Source::kMenuOrKeyBinding && !owner.SelectionHasFocus() {
                    return Ok(false);
                }
                Ok(
                    !owner.DispatchWritableEvent(if cut { "beforecut" } else { "beforecopy" })?
                        || if cut { owner.CanCut() } else { owner.CanCopy() },
                )
            }
            Paste | PasteAndMatchStyle | PasteGlobalSelection => {
                Ok((ctx.source == Source::kDom || owner.SelectionHasFocus()) && owner.CanPaste())
            }
        }
    }

    fn Execute(&self, ctx: &ClipboardCommandContext<'_>) -> Result<bool, &'static str> {
        use ClipboardCommand::*;
        let owner = ClipboardCommandsOwner::New(ctx.dispatch, ctx.source);
        match ctx.command {
            Copy => actions::ExecuteCopy(&owner),
            Cut => actions::ExecuteCut(&owner),
            Paste => actions::ExecutePaste(&owner),
            PasteAndMatchStyle => actions::ExecutePasteAndMatchStyle(&owner),
            PasteGlobalSelection => actions::ExecutePasteGlobalSelection(&owner),
        }
    }
}
