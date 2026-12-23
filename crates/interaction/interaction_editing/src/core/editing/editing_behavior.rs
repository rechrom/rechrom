// Copyright (C) 2006, 2007 Apple, Inc. All rights reserved.
// Copyright (C) 2012 Google Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: core/editing/editing_behavior.cc:48-337. Native key bindings and
//! writing-mode arrow transposition use the source platform branches.
use foundation::{LogicalToPhysical, TextDirection, WritingDirectionMode, WritingMode};
use interaction_event_dispatch::core::events::keyboard_event::KeyboardEvent;
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};

/// Canonical EditorCommand identity; Browser does not reinterpret command names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorKeyboardCommand {
    Cancel,
    Copy,
    Cut,
    DeleteBackward,
    DeleteForward,
    DeleteToBeginningOfLine,
    DeleteWordBackward,
    DeleteWordForward,
    InsertBacktab,
    InsertLineBreak,
    InsertNewline,
    InsertTab,
    MoveDown,
    MoveDownAndModifySelection,
    MoveLeft,
    MoveLeftAndModifySelection,
    MovePageDown,
    MovePageDownAndModifySelection,
    MovePageUp,
    MovePageUpAndModifySelection,
    MoveParagraphBackward,
    MoveParagraphBackwardAndModifySelection,
    MoveParagraphForward,
    MoveParagraphForwardAndModifySelection,
    MoveRight,
    MoveRightAndModifySelection,
    MoveToBeginningOfDocument,
    MoveToBeginningOfDocumentAndModifySelection,
    MoveToBeginningOfLine,
    MoveToBeginningOfLineAndModifySelection,
    MoveToEndOfDocument,
    MoveToEndOfDocumentAndModifySelection,
    MoveToEndOfLine,
    MoveToEndOfLineAndModifySelection,
    MoveUp,
    MoveUpAndModifySelection,
    MoveWordLeft,
    MoveWordLeftAndModifySelection,
    MoveWordRight,
    MoveWordRightAndModifySelection,
    OverWrite,
    Paste,
    PasteAndMatchStyle,
    Redo,
    SelectAll,
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    Undo,
}
impl EditorKeyboardCommand {
    pub fn CanonicalCommandType(self) -> super::commands::editor_command_table::EditingCommandType {
        use super::commands::editor_command_table::EditingCommandType as C;
        match self {
            Self::Cancel => C::Invalid,
            Self::Copy => C::Copy,
            Self::Cut => C::Cut,
            Self::DeleteBackward => C::DeleteBackward,
            Self::DeleteForward => C::DeleteForward,
            Self::DeleteToBeginningOfLine => C::DeleteToBeginningOfLine,
            Self::DeleteWordBackward => C::DeleteWordBackward,
            Self::DeleteWordForward => C::DeleteWordForward,
            Self::InsertBacktab => C::InsertBacktab,
            Self::InsertLineBreak => C::InsertLineBreak,
            Self::InsertNewline => C::InsertNewline,
            Self::InsertTab => C::InsertTab,
            Self::MoveDown => C::MoveDown,
            Self::MoveDownAndModifySelection => C::MoveDownAndModifySelection,
            Self::MoveLeft => C::MoveLeft,
            Self::MoveLeftAndModifySelection => C::MoveLeftAndModifySelection,
            Self::MovePageDown => C::MovePageDown,
            Self::MovePageDownAndModifySelection => C::MovePageDownAndModifySelection,
            Self::MovePageUp => C::MovePageUp,
            Self::MovePageUpAndModifySelection => C::MovePageUpAndModifySelection,
            Self::MoveParagraphBackward => C::MoveParagraphBackward,
            Self::MoveParagraphBackwardAndModifySelection => {
                C::MoveParagraphBackwardAndModifySelection
            }
            Self::MoveParagraphForward => C::MoveParagraphForward,
            Self::MoveParagraphForwardAndModifySelection => {
                C::MoveParagraphForwardAndModifySelection
            }
            Self::MoveRight => C::MoveRight,
            Self::MoveRightAndModifySelection => C::MoveRightAndModifySelection,
            Self::MoveToBeginningOfDocument => C::MoveToBeginningOfDocument,
            Self::MoveToBeginningOfDocumentAndModifySelection => {
                C::MoveToBeginningOfDocumentAndModifySelection
            }
            Self::MoveToBeginningOfLine => C::MoveToBeginningOfLine,
            Self::MoveToBeginningOfLineAndModifySelection => {
                C::MoveToBeginningOfLineAndModifySelection
            }
            Self::MoveToEndOfDocument => C::MoveToEndOfDocument,
            Self::MoveToEndOfDocumentAndModifySelection => C::MoveToEndOfDocumentAndModifySelection,
            Self::MoveToEndOfLine => C::MoveToEndOfLine,
            Self::MoveToEndOfLineAndModifySelection => C::MoveToEndOfLineAndModifySelection,
            Self::MoveUp => C::MoveUp,
            Self::MoveUpAndModifySelection => C::MoveUpAndModifySelection,
            Self::MoveWordLeft => C::MoveWordLeft,
            Self::MoveWordLeftAndModifySelection => C::MoveWordLeftAndModifySelection,
            Self::MoveWordRight => C::MoveWordRight,
            Self::MoveWordRightAndModifySelection => C::MoveWordRightAndModifySelection,
            Self::OverWrite => C::OverWrite,
            Self::Paste => C::Paste,
            Self::PasteAndMatchStyle => C::PasteAndMatchStyle,
            Self::Redo => C::Redo,
            Self::SelectAll => C::SelectAll,
            Self::ToggleBold => C::ToggleBold,
            Self::ToggleItalic => C::ToggleItalic,
            Self::ToggleUnderline => C::ToggleUnderline,
            Self::Undo => C::Undo,
        }
    }
    pub fn IsTextInsertion(self) -> bool {
        self.CanonicalCommandType()
            .Descriptor()
            .is_some_and(|command| command.is_text_insertion)
    }
}

use interaction_input::host::input_preferences::KeyBindings;

type KeyBinding = (i32, i32, EditorKeyboardCommand);
use EditorKeyboardCommand as Command;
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
    (0x24, SHIFT, Command::MoveToBeginningOfLineAndModifySelection),
    (0x23, 0, Command::MoveToEndOfLine),
    (0x23, SHIFT, Command::MoveToEndOfLineAndModifySelection),
    (0x8, 0, Command::DeleteBackward),
    (0x8, SHIFT, Command::DeleteBackward),
    (0x2e, 0, Command::DeleteForward),
    (0x1b, 0, Command::Cancel),
    (0xbe, CTRL, Command::Cancel),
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
    (0x26, CTRL | SHIFT, Command::MoveParagraphBackwardAndModifySelection),
    (0x28, CTRL | SHIFT, Command::MoveParagraphForwardAndModifySelection),
    (0x21, 0, Command::MovePageUp),
    (0x22, 0, Command::MovePageDown),
    (0x24, CTRL, Command::MoveToBeginningOfDocument),
    (0x24, CTRL | SHIFT, Command::MoveToBeginningOfDocumentAndModifySelection),
    (0x23, CTRL, Command::MoveToEndOfDocument),
    (0x23, CTRL | SHIFT, Command::MoveToEndOfDocumentAndModifySelection),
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

const WINDOWS: &[KeyBinding] = &[
    (0x8, ALT, Command::Undo),
    (0x8, ALT | SHIFT, Command::Redo),
];

const LINUX: &[KeyBinding] = &[
    (0x8, CTRL | SHIFT, Command::DeleteToBeginningOfLine),
];

const ANDROID: &[KeyBinding] = &[
    (0x25, ALT, Command::MoveToBeginningOfLine),
    (0x27, ALT, Command::MoveToEndOfLine),
    (0x25, ALT | SHIFT, Command::MoveToBeginningOfLineAndModifySelection),
    (0x27, ALT | SHIFT, Command::MoveToEndOfLineAndModifySelection),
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
    COMMON.iter().chain(standard).chain(extra)
        .find(|(key, mods, _)| *key == code && *mods == modifiers)
        .map(|(_, _, command)| *command)
}

pub fn InterpretKeyEvent(
    event: &KeyboardEvent,
    writing_mode: WritingMode,
) -> Option<EditorKeyboardCommand> {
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
                "Copy" => Some(EditorKeyboardCommand::Copy),
                "Cut" => Some(EditorKeyboardCommand::Cut),
                "Paste" => Some(EditorKeyboardCommand::Paste),
                _ => None,
            };
        }
        return None;
    }
    match (event.charCode(), modifiers) {
        (9, 0) => Some(EditorKeyboardCommand::InsertTab),
        (9, WebInputEvent::kShiftKey) => Some(EditorKeyboardCommand::InsertBacktab),
        (13, 0) => Some(EditorKeyboardCommand::InsertNewline),
        (13, WebInputEvent::kShiftKey) => Some(EditorKeyboardCommand::InsertLineBreak),
        _ => None,
    }
}
pub fn ShouldInsertCharacter(event: &KeyboardEvent) -> bool {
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

/// Source mojom::EditingBehavior and its editing_behavior.h predicates, and
/// the Settings / Platform::DefaultLocale inputs: Page settings values every
/// frame's view lends (`PageViewState::text_settings`), defined in the
/// output leaf so the layer-1 FrameView can carry them.
pub use interaction_output::core::editing::editing_behavior::{
    EditingBehaviorType, InteractionTextSettings,
};
