//! insert_commands.cc:88-95,116-133,160-198,218-234. The triggering
//! key is borrowed until a TextEvent needs to retain it as its underlying event.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    commands::command::{EditingCommandType as Command, EditorCommandSource as Source},
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    frame_editing as editor,
    local_frame_selection::PageFrameSelection,
};
use interaction_event_dispatch::core::{
    dom::events::event::EventRef,
    events::{keyboard_event::KeyboardEventRef, text_event::TextEventInputType},
};

pub struct TypingCommandContext<'a> {
    pub command: Command,
    pub source: Source,
    pub triggering_event: Option<&'a KeyboardEventRef>,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> TypingCommandContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        command: Command,
        source: Source,
        triggering_event: Option<&'a KeyboardEventRef>,
    ) -> Self {
        Self {
            command,
            source,
            triggering_event,
            dispatch,
        }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }

    pub fn FrameSelection(&self) -> &PageFrameSelection {
        self.dispatch.FrameSelection()
    }

    fn TextEvent(
        &self,
        data: &[u16],
        kind: TextEventInputType,
    ) -> Result<bool, EditorCommandError> {
        self.dispatch
            .HandleTextInputEvent(
                data,
                self.triggering_event
                    .map(|key| EventRef::FromShared(key.clone())),
                kind,
            )
            .map_err(|error| EditorCommandError::RequiredPort(error.Message()))
    }
}

// Kept: replace typing commands independently of TextEvent default handling
// and the frame's native composition and selection owners.
pub trait ITypingCommandEngine {
    fn Execute(
        &self,
        ctx: &TypingCommandContext<'_>,
        text: &[u16],
    ) -> Result<bool, EditorCommandError>;
}

pub struct TypingCommandEngine;

impl ITypingCommandEngine for TypingCommandEngine {
    fn Execute(
        &self,
        ctx: &TypingCommandContext<'_>,
        text: &[u16],
    ) -> Result<bool, EditorCommandError> {
        use TextEventInputType::{Keyboard, LineBreak};
        match ctx.command {
            // EventHandler::HandleTextInputEvent owns cancellation and the
            // default action. DOM InsertLineBreak goes straight to TypingCommand.
            Command::InsertTab | Command::InsertBacktab => ctx.TextEvent(&[9], Keyboard),
            Command::InsertLineBreak if ctx.source == Source::kMenuOrKeyBinding => {
                ctx.TextEvent(&[10], LineBreak)
            }
            Command::InsertNewline => {
                let kind = if ctx.FrameSelection().CanEditRichly() {
                    Keyboard
                } else {
                    LineBreak
                };
                ctx.TextEvent(&[10], kind)
            }
            Command::InsertText => {
                editor::InsertEditorText(ctx.dispatch, text);
                Ok(true)
            }
            Command::InsertLineBreak => Ok(editor::InsertEditorNewline(ctx.dispatch, true)),
            Command::InsertParagraph => Ok(editor::InsertEditorNewline(ctx.dispatch, false)),
            Command::InsertNewlineInQuotedContent => Ok(editor::InsertQuotedNewline(ctx.dispatch)),
            _ => Ok(false),
        }
    }
}
