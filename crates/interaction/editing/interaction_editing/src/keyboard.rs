// Copyright (C) 2006, 2007 Apple, Inc. All rights reserved.
// Copyright (C) 2012 Google, Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/editor.h:82,277; editor_key_bindings.cc:46-135.
//! Editor owns the binding, the live focus checks and the decision to insert.
//! EventHandler receives the triggering event only for this insertion.
use crate::core::editing::{
    commands::editor_command_table::{EditingCommandType, EditorCommandSource},
    editing_behavior,
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::IsTextControl,
    ime::local_input_method_controller::editor_text_event::EditorCanEdit,
    local_frame_selection::{CompositionTextQuery, CompositionTextResult},
};
use crate::{EditingEngine, EditorCommandContext};
use foundation::WritingMode;
use interaction_event_dispatch::core::{
    dom::events::{
        event::{EventInterface, EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult,
    },
    events::{
        input_event::{EventIsComposing, InputEvent, InputType},
        keyboard_event::KeyboardEventRef,
        text_event::TextEventInputType,
    },
};
use interaction_input::public::{
    common::input::web_input_event::Type, mojom::input::input_handler::EditCommand,
};
use std::rc::Rc;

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
        if executed || self.HandleEditingKeyboardEvent(dispatch, event)? {
            event.borrow_mut().SetDefaultHandled();
        }
        Ok(())
    }

    // editor_key_bindings.cc:46-126. Drop every event borrow before script
    // can run. Only the fixed-size UTF-16 text is needed after a command.
    fn HandleEditingKeyboardEvent(
        &self,
        dispatch: &dyn EditingEventDispatch,
        event: &KeyboardEventRef,
    ) -> Result<bool, &'static str> {
        let (raw, text) = {
            let event = event.borrow();
            let Some(key) = event.KeyEvent() else {
                return Ok(false);
            };
            (key.GetType() == Type::kRawKeyDown, key.text)
        };
        let mode = EditingKeyboardWritingMode(dispatch)?;
        let command = editing_behavior::InterpretKeyEvent(&event.borrow(), mode)
            .map(|command| command.CanonicalCommandType());
        if let Some(command) = command {
            if raw && command.Descriptor().is_some_and(|d| d.is_text_insertion) {
                return Ok(false);
            }
            let ctx = EditorCommandContext::new(
                dispatch,
                command,
                EditorCommandSource::kMenuOrKeyBinding,
                Some(event),
            );
            let handled = self.ExecuteBinding(&ctx, "")?;
            if raw || handled {
                return Ok(handled);
            }
        }
        if raw || !editing_behavior::ShouldInsertCharacter(&event.borrow()) {
            return Ok(false);
        }
        let text = &text[..text
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(text.len())];
        if let Some(context) = dispatch
            .InputMethodState()
            .and_then(|state| state.GetActiveEditContext())
        {
            let target = event.borrow().RawTarget();
            if KeyboardBeforeInputInsertText(dispatch, target.as_ref(), text)?
                == DispatchEventResult::kNotCanceled
            {
                context.InsertText(text);
            }
            return Ok(true);
        }

        // Commands can change the focused element and the frame selection.
        let Some(focused) = dispatch.KeyboardState().borrow().focused_element else {
            return Ok(false);
        };
        let Some(element) = dispatch.KeyboardTargets().LiveTarget(focused.AsNode()) else {
            return Ok(false);
        };
        let frame = dispatch.FrameSelection();
        frame.PrepareEditing();
        let focused = dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        match frame.CompositionText(CompositionTextQuery::SelectionFocus {
            selection: frame.Current(),
            focused,
        }) {
            Some(CompositionTextResult::SelectionFocus(true)) => {}
            Some(CompositionTextResult::SelectionFocus(false)) => return Ok(false),
            _ => return Err("Editor keyboard selection focus geometry"),
        }
        if !EditorCanEdit(dispatch)
            && !(foundation::RuntimeEnabledFeatures::DelegatesFocusTextControlInputFixEnabled()
                && element
                    .ToNode()
                    .is_some_and(|node| IsTextControl(dispatch.Document(), node.Id())))
        {
            return Ok(false);
        }
        let target = event.borrow().RawTarget();
        if KeyboardBeforeInputInsertText(dispatch, target.as_ref(), text)?
            != DispatchEventResult::kNotCanceled
        {
            return Ok(true);
        }
        dispatch
            .HandleTextInputEvent(
                text,
                Some(EventRef::FromShared(event.clone())),
                TextEventInputType::Keyboard,
            )
            .map_err(|error| error.Message())
    }
}

// editing_utilities.cc:1750-1779.
fn KeyboardBeforeInputInsertText(
    dispatch: &dyn EditingEventDispatch,
    target: Option<&EventTargetRef>,
    data: &[u16],
) -> Result<DispatchEventResult, &'static str> {
    let Some(target) = target else {
        return Ok(DispatchEventResult::kNotCanceled);
    };
    let ranges = dispatch
        .TextInputTargetRanges(target)
        .map_err(|error| match error {
            EditorCommandError::RequiredPort(error) => error,
            _ => "Editor keyboard beforeinput dispatch",
        })?;
    let mut event = InputEvent::CreateBeforeInputUTF16(
        InputType::kInsertText,
        Rc::from(data),
        EventIsComposing::kNotComposing,
        ranges.as_deref(),
        dispatch.EventClock(),
    );
    event.BaseEventMut().SetTrusted(true);
    Ok(dispatch.DispatchEvent(target, EventRef::new(event)))
}

// editor_key_bindings.cc:51-62; editing_utilities.cc:1006-1016.
fn EditingKeyboardWritingMode(
    dispatch: &dyn EditingEventDispatch,
) -> Result<WritingMode, &'static str> {
    let selection = dispatch.FrameSelection();
    let node = selection
        .Current()
        .and_then(|selection| selection.focus.node_id)
        .or(dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id));
    let Some(node) = node else {
        return Ok(WritingMode::kHorizontalTb);
    };
    {
        let owner = dispatch.Document().borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(node) else {
            return Ok(WritingMode::kHorizontalTb);
        };
        if document.Node(index).Type() == dom::persistent_document::DOMNodeType::kElement {
            return Ok(document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
                .map_or(WritingMode::kHorizontalTb, |style| style.GetWritingMode()));
        }
    }
    // Text/Document nodes use their own native LayoutObject style. An
    // ancestor's CSSOM style is not a replacement for that source owner.
    match selection.CompositionText(CompositionTextQuery::NodeWritingMode(node)) {
        Some(CompositionTextResult::NodeWritingMode(mode)) => {
            Ok(mode.unwrap_or(WritingMode::kHorizontalTb))
        }
        _ => Err("Editor keyboard resident writing-mode geometry"),
    }
}
