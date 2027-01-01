// Copyright (C) 2006, 2007 Apple, Inc. All rights reserved.
// Copyright (C) 2012 Google, Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/editor.h:82,277; editor_key_bindings.cc:46-135.
//! Deliver an eligible character to EditContext or the focused frame.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::IsTextControl,
    editor::IsEditableSelection,
};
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
use std::rc::Rc;

pub struct CharacterInputContext<'a> {
    pub dispatch: &'a dyn EditingEventDispatch,
    pub event: &'a KeyboardEventRef,
    pub text: &'a [u16],
}

// Kept: hosts can change character delivery independently of key mapping,
// widget commands and the later TextEvent default.
pub trait ICharacterInputEngine {
    fn Insert(&self, ctx: &CharacterInputContext<'_>) -> Result<bool, &'static str>;
}

pub struct CharacterInputEngine;

impl ICharacterInputEngine for CharacterInputEngine {
    fn Insert(&self, ctx: &CharacterInputContext<'_>) -> Result<bool, &'static str> {
        let CharacterInputContext {
            dispatch,
            event,
            text,
        } = *ctx;
        if let Some(context) = dispatch.GetActiveEditContext() {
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
        if !dispatch
            .SelectionHasFocus()
            .ok_or("Editor keyboard selection focus geometry")?
        {
            return Ok(false);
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

// Source: editor.cc:203-214. Keyboard dispatch can ask about the current
// selection before a TextEvent exists. No edit or event scope is needed.
fn EditorCanEdit(dispatch: &dyn EditingEventDispatch) -> bool {
    let Some(selection) = dispatch.FrameSelection().Current() else {
        return false;
    };
    let document = dispatch.KeyboardTargets().DocumentOwner();
    IsEditableSelection(dispatch, &document, selection, false)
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
