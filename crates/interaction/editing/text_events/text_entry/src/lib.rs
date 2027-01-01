// Copyright (C) 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/editor.cc:114-134,183-196,491-527.
//! Ordinary and composition text use the triggering control's selection.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    commands::typing_command::TextCompositionType,
    editing_owners::{ImeTypingSelection, IsTextControl},
    editing_position_context::EnclosingTextControlForSelectionForFocus,
    editor::{IsEditableSelection, PasswordEchoBehavior},
    frame_editing::{FrameEditingCommands, InsertAtSelection},
};
use interaction_event_dispatch::core::{
    dom::events::{event::EventRef, node_event_targets::HostTargetId},
    events::input_event::InputType,
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};

pub struct TextEntryContext<'a> {
    pub commands: &'a FrameEditingCommands<'a>,
    pub event: &'a EventRef,
    pub text: &'a [u16],
    pub composing: bool,
}

// Kept: the embedding can change ordinary text entry without replacing
// paste, newline handling, or the frame's TypingCommand.
pub trait ITextEntryEngine {
    fn Insert(&self, ctx: &TextEntryContext<'_>) -> bool;
}

pub struct TextEntryEngine;

impl ITextEntryEngine for TextEntryEngine {
    fn Insert(&self, ctx: &TextEntryContext<'_>) -> bool {
        let commands = ctx.commands;
        let selection = commands.Selection();
        let dispatch = commands.Dispatch();
        let document = selection.Document();
        let echo = PasswordEcho(ctx);
        let frame = dispatch.FrameSelection();
        let target = SelectionForCommand(ctx, frame.Current());
        let Some(visible) = frame.CreateVisibleSelection(target) else {
            return false;
        };
        if !IsEditableSelection(dispatch, document, visible, false) {
            return false;
        }
        let composition = if ctx.composing {
            TextCompositionType::kTextCompositionConfirm
        } else {
            TextCompositionType::kTextCompositionNone
        };
        // Release the document before either insertion can dispatch input.
        let control = EnclosingTextControlForSelectionForFocus(
            document.borrow().GetDocument(),
            Some(visible),
        );
        if let Some(control) = control {
            return commands
                .InsertControlText(
                    control,
                    ctx.text,
                    false,
                    composition,
                    InputType::kInsertText,
                )
                .is_some();
        }
        let root = {
            let owner = document.borrow();
            visible.anchor.node_id.and_then(|id| {
                dom_values::editable::RootEditableElement(
                    &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                    id,
                    Default::default(),
                )
            })
        };
        let Some(root) = root else { return false };
        InsertAtSelection(
            commands,
            ctx.text,
            &ImeTypingSelection(visible),
            root,
            false,
            composition,
            InputType::kInsertText,
            echo,
        )
    }
}

// Editor::SelectionForCommand (editor.cc:114-134). An event can target a
// control whose selection is different from the current frame selection.
fn SelectionForCommand(
    ctx: &TextEntryContext<'_>,
    current: Option<DOMSelection>,
) -> Option<DOMSelection> {
    let target = ctx.event.borrow().BaseEvent().RawTarget();
    let Some(control) = target.as_ref().and_then(HostTargetId) else {
        return current;
    };
    let selection = ctx.commands.Selection();
    if !IsTextControl(selection.Document(), control) {
        return current;
    }
    let owner = selection.Document().borrow();
    let document = owner.GetDocument();
    if current.is_some_and(|s| !s.anchor.IsNull() && !s.focus.IsNull())
        && EnclosingTextControlForSelectionForFocus(document, current) == Some(control)
    {
        return current;
    }
    let saved = || {
        let range = selection.Selections().Get(document, control)?;
        let index = document.FindNodeById(control)?;
        let anchor = document.TextControlInnerEditorPosition(index, range.anchor)?;
        let focus = document.TextControlInnerEditorPosition(index, range.focus)?;
        Some(DOMSelection {
            anchor: EditingPosition::new(anchor.node_id, anchor.offset),
            focus: EditingPosition::new(focus.node_id, focus.offset),
            affinity: EditingTextAffinity::Downstream,
        })
    };
    saved()
        .filter(|s| !s.anchor.IsNull() && !s.focus.IsNull())
        .or(current)
}

// editor.cc:183-196. Only touch-aware hosts distinguish confirmed physical keys.
fn PasswordEcho(ctx: &TextEntryContext<'_>) -> PasswordEchoBehavior {
    let keyboard = ctx.commands.Selection().Editor().keyboard_preferences.get();
    let physical = !keyboard.touch_password_echo
        || ctx
            .event
            .borrow()
            .BaseEvent()
            .UnderlyingEvent()
            .is_some_and(|underlying| {
                underlying
                    .borrow()
                    .AsKeyboardEvent()
                    .and_then(|key| key.KeyEvent())
                    .is_some_and(|key| key.is_confirmed_physical_keyboard_input)
            });
    if physical {
        PasswordEchoBehavior::kEchoIfPasswordEchoPhysicalEnabled
    } else {
        PasswordEchoBehavior::kEchoIfPasswordEchoTouchEnabled
    }
}
