// Copyright (C) 2006, 2007 Apple, Inc. All rights reserved.
// Copyright (C) 2012 Google, Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/editor.h:82,277; editor_key_bindings.cc:46-135.
//! Widget commands take precedence over interpreted keys. Both use
//! the same installed command engine as Document and middle-click paste.
use crate::core::editing::{
    commands::command::{EditingCommandType, EditorCommandSource},
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
};
use crate::{EditingEngine, EditorCommandContext, EditorKeyboardContext};
use interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef;
use interaction_input::public::mojom::input::input_handler::EditCommand;

fn CommandFailure(error: EditorCommandError) -> &'static str {
    match error {
        EditorCommandError::RequiredPort(error) => error,
        _ => "Editor keyboard command execution",
    }
}

impl EditingEngine {
    /// Widget commands, interpreted bindings and middle-click paste share
    /// the frame's Editor::ExecuteCommand (selection_controller.cc:1317).
    pub fn ExecuteBinding(
        &self,
        ctx: &EditorCommandContext<'_>,
        value: &str,
    ) -> Result<bool, &'static str> {
        self.commands.Execute(ctx, value).map_err(CommandFailure)
    }

    // editor_key_bindings.cc:128-135 and web_frame_widget_impl.cc:4164-4185.
    // The widget moved its commands out before entry. Nested dispatch cannot
    // replay them. Stop at the first unhandled command, keeping prior success.
    pub fn HandleEditorKeyboardEvent(
        &self,
        dispatch: &dyn EditingEventDispatch,
        event: &KeyboardEventRef,
        commands: Vec<EditCommand>,
    ) -> Result<(), &'static str> {
        let mut executed = false;
        for command in commands {
            let ctx = EditorCommandContext::new(
                dispatch,
                EditingCommandType::FromCommandName(&command.name),
                EditorCommandSource::kMenuOrKeyBinding,
                None,
            );
            if !self.ExecuteBinding(&ctx, &command.value)? {
                break;
            }
            executed = true;
        }
        if !executed {
            let execute = |command| {
                let ctx = EditorCommandContext::new(
                    dispatch,
                    command,
                    EditorCommandSource::kMenuOrKeyBinding,
                    Some(event),
                );
                self.ExecuteBinding(&ctx, "")
            };
            executed = self
                .keyboard
                .HandleKey(&EditorKeyboardContext::new(dispatch, event, &execute))?;
        }
        if executed {
            event.borrow_mut().SetDefaultHandled();
        }
        Ok(())
    }
}
