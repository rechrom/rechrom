// Copyright (C) 2006, 2007 Apple, Inc. All rights reserved.
// Copyright (C) 2012 Google Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: core/editing/editing_behavior.cc:48-337. Native key bindings and
//! writing-mode arrow transposition use the source platform branches.
#![allow(non_snake_case)]

use foundation::{LogicalToPhysical, TextDirection, WritingDirectionMode, WritingMode};
use interaction_event_dispatch::core::events::keyboard_event::KeyboardEvent;
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};

use interaction_editing_core::core::editing::commands::command::EditingCommandType as Command;
use interaction_input::host::input_preferences::KeyBindings;

// Kept: bind a key and choose character eligibility using one host policy.
// Neither operation executes commands or dispatches DOM events.
pub trait IKeyBindingEngine {
    fn InterpretKeyEvent(
        &self,
        event: &KeyboardEvent,
        writing_mode: WritingMode,
    ) -> Option<Command>;
    fn ShouldInsertCharacter(&self, event: &KeyboardEvent) -> bool;
}

pub struct KeyBindingEngine;

type KeyBinding = (i32, i32, Command);
const SHIFT: i32 = WebInputEvent::kShiftKey;
const CTRL: i32 = WebInputEvent::kControlKey;
const ALT: i32 = WebInputEvent::kAltKey;
const META: i32 = WebInputEvent::kMetaKey;

// Source: editing_behavior.cc:48-232. Each key/modifier pair occurs once
// in a given binding set. Share the common rows across host conventions.
const COMMON: &[KeyBinding] = &[
    (0x25, 0, Command::MoveLeft),
    (0x25, SHIFT, Command::MoveLeftAndModifySelection),
    (0x27, 0, Command::MoveRight),
    (0x27, SHIFT, Command::MoveRightAndModifySelection),
    (0x26, 0, Command::MoveUp),
    (0x26, SHIFT, Command::MoveUpAndModifySelection),
    (0x21, SHIFT, Command::MovePageUpAndModifySelection),
    (0x28, 0, Command::MoveDown),
    (0x28, SHIFT, Command::MoveDownAndModifySelection),
    (0x22, SHIFT, Command::MovePageDownAndModifySelection),
    (0x24, 0, Command::MoveToBeginningOfLine),
    (
        0x24,
        SHIFT,
        Command::MoveToBeginningOfLineAndModifySelection,
    ),
    (0x23, 0, Command::MoveToEndOfLine),
    (0x23, SHIFT, Command::MoveToEndOfLineAndModifySelection),
    (0x8, 0, Command::DeleteBackward),
    (0x8, SHIFT, Command::DeleteBackward),
    (0x2e, 0, Command::DeleteForward),
    // Cancel has no editing command ID. Keep a binding distinct from no match.
    (0x1b, 0, Command::Invalid),
    (0xbe, CTRL, Command::Invalid),
    (0x9, 0, Command::InsertTab),
    (0x9, SHIFT, Command::InsertBacktab),
    (0xd, 0, Command::InsertNewline),
    (0xd, CTRL, Command::InsertNewline),
    (0xd, ALT, Command::InsertNewline),
    (0xd, ALT | SHIFT, Command::InsertNewline),
    (0xd, SHIFT, Command::InsertLineBreak),
    (0x2d, CTRL, Command::Copy),
    (0x2d, SHIFT, Command::Paste),
    (0x2e, SHIFT, Command::Cut),
    (0x2d, 0, Command::OverWrite),
];

const COMMAND: &[KeyBinding] = &[
    (0x25, ALT, Command::MoveWordLeft),
    (0x25, ALT | SHIFT, Command::MoveWordLeftAndModifySelection),
    (0x27, ALT, Command::MoveWordRight),
    (0x27, ALT | SHIFT, Command::MoveWordRightAndModifySelection),
    (0x26, ALT, Command::MoveParagraphBackward),
    (0x28, ALT, Command::MoveParagraphForward),
    (0x21, ALT, Command::MovePageUp),
    (0x22, ALT, Command::MovePageDown),
    (0x8, ALT, Command::DeleteWordBackward),
    (0x2e, ALT, Command::DeleteWordForward),
    (0x42, META, Command::ToggleBold),
    (0x49, META, Command::ToggleItalic),
    (0x55, META, Command::ToggleUnderline),
];

const CONTROL: &[KeyBinding] = &[
    (0x25, CTRL, Command::MoveWordLeft),
    (0x25, CTRL | SHIFT, Command::MoveWordLeftAndModifySelection),
    (0x27, CTRL, Command::MoveWordRight),
    (0x27, CTRL | SHIFT, Command::MoveWordRightAndModifySelection),
    (0x26, CTRL, Command::MoveParagraphBackward),
    (0x28, CTRL, Command::MoveParagraphForward),
    (
        0x26,
        CTRL | SHIFT,
        Command::MoveParagraphBackwardAndModifySelection,
    ),
    (
        0x28,
        CTRL | SHIFT,
        Command::MoveParagraphForwardAndModifySelection,
    ),
    (0x21, 0, Command::MovePageUp),
    (0x22, 0, Command::MovePageDown),
    (0x24, CTRL, Command::MoveToBeginningOfDocument),
    (
        0x24,
        CTRL | SHIFT,
        Command::MoveToBeginningOfDocumentAndModifySelection,
    ),
    (0x23, CTRL, Command::MoveToEndOfDocument),
    (
        0x23,
        CTRL | SHIFT,
        Command::MoveToEndOfDocumentAndModifySelection,
    ),
    (0x8, CTRL, Command::DeleteWordBackward),
    (0x2e, CTRL, Command::DeleteWordForward),
    (0x42, CTRL, Command::ToggleBold),
    (0x49, CTRL, Command::ToggleItalic),
    (0x55, CTRL, Command::ToggleUnderline),
    (0x43, CTRL, Command::Copy),
    (0x56, CTRL, Command::Paste),
    (0x56, CTRL | SHIFT, Command::PasteAndMatchStyle),
    (0x58, CTRL, Command::Cut),
    (0x41, CTRL, Command::SelectAll),
    (0x5a, CTRL, Command::Undo),
    (0x5a, CTRL | SHIFT, Command::Redo),
    (0x59, CTRL, Command::Redo),
];

const WINDOWS: &[KeyBinding] = &[(0x8, ALT, Command::Undo), (0x8, ALT | SHIFT, Command::Redo)];

const LINUX: &[KeyBinding] = &[(0x8, CTRL | SHIFT, Command::DeleteToBeginningOfLine)];

const ANDROID: &[KeyBinding] = &[
    (0x25, ALT, Command::MoveToBeginningOfLine),
    (0x27, ALT, Command::MoveToEndOfLine),
    (
        0x25,
        ALT | SHIFT,
        Command::MoveToBeginningOfLineAndModifySelection,
    ),
    (
        0x27,
        ALT | SHIFT,
        Command::MoveToEndOfLineAndModifySelection,
    ),
    (0x8, ALT, Command::DeleteToBeginningOfLine),
];

fn KeyDownCommand(bindings: KeyBindings, code: i32, modifiers: i32) -> Option<Command> {
    let (standard, extra): (&[KeyBinding], &[KeyBinding]) = match bindings {
        KeyBindings::Mac => (COMMAND, &[]),
        KeyBindings::Windows => (CONTROL, WINDOWS),
        KeyBindings::Linux => (CONTROL, LINUX),
        KeyBindings::Android => (CONTROL, ANDROID),
        KeyBindings::Standard => (CONTROL, &[]),
    };
    COMMON
        .iter()
        .chain(standard)
        .chain(extra)
        .find(|(key, mods, _)| *key == code && *mods == modifiers)
        .map(|(_, _, command)| *command)
}

impl IKeyBindingEngine for KeyBindingEngine {
    fn InterpretKeyEvent(
        &self,
        event: &KeyboardEvent,
        writing_mode: WritingMode,
    ) -> Option<Command> {
        let key = event.KeyEvent()?;
        let modifiers = key.GetModifiers()
            & (WebInputEvent::kShiftKey
                | WebInputEvent::kAltKey
                | WebInputEvent::kControlKey
                | WebInputEvent::kMetaKey);
        if key.GetType() == Type::kRawKeyDown {
            let mapping = LogicalToPhysical::new(
                WritingDirectionMode::new(writing_mode, TextDirection::kLtr),
                0x25,
                0x27,
                0x26,
                0x28,
            );
            let code = match event.keyCode() {
                0x25 => mapping.Left(),
                0x27 => mapping.Right(),
                0x26 => mapping.Top(),
                0x28 => mapping.Bottom(),
                code => code,
            };
            if let Some(command) = KeyDownCommand(key.preferences.bindings, code, modifiers) {
                return Some(command);
            }
            if modifiers == 0 {
                return match event.key() {
                    "Copy" => Some(Command::Copy),
                    "Cut" => Some(Command::Cut),
                    "Paste" => Some(Command::Paste),
                    _ => None,
                };
            }
            return None;
        }
        match (event.charCode(), modifiers) {
            (9, 0) => Some(Command::InsertTab),
            (9, WebInputEvent::kShiftKey) => Some(Command::InsertBacktab),
            (13, 0) => Some(Command::InsertNewline),
            (13, WebInputEvent::kShiftKey) => Some(Command::InsertLineBreak),
            _ => None,
        }
    }
    fn ShouldInsertCharacter(&self, event: &KeyboardEvent) -> bool {
        let Some(key) = event.KeyEvent() else {
            return false;
        };
        if key.text[1] != 0 {
            return true;
        }
        let ch = key.text[0];
        if ch < 0x20 {
            return false;
        }
        match key.preferences.bindings {
            KeyBindings::Linux => !event.ctrlKey(),
            KeyBindings::Windows => true,
            _ if ch < 0x80 => {
                !(event.ctrlKey() && !event.altKey()
                    || key.preferences.meta_accelerator && event.metaKey())
            }
            _ => true,
        }
    }
}
