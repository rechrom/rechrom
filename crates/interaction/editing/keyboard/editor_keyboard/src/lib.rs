// Copyright (C) 2006, 2007 Apple, Inc. All rights reserved.
// Copyright (C) 2012 Google, Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/editor.h:82,277; editor_key_bindings.cc:46-135.
//! Resolve an editing key, try its command, then fall back to character input.
#![allow(non_snake_case)]

pub use character_input::{CharacterInputContext, CharacterInputEngine, ICharacterInputEngine};
pub use key_bindings::{IKeyBindingEngine, KeyBindingEngine};

use foundation::WritingMode;
use interaction_editing_core::core::editing::{
    commands::command::EditingCommandType, editing_event_dispatch::EditingEventDispatch,
};
use interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef;
use interaction_input::public::common::input::web_input_event::Type;

/// The editor binds command execution to this frame, source and triggering
/// event. Never hold a borrow of the key when calling Execute.
pub struct EditorKeyboardContext<'a> {
    pub dispatch: &'a dyn EditingEventDispatch,
    pub event: &'a KeyboardEventRef,
    execute: &'a dyn Fn(EditingCommandType) -> Result<bool, &'static str>,
}

impl<'a> EditorKeyboardContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        event: &'a KeyboardEventRef,
        execute: &'a dyn Fn(EditingCommandType) -> Result<bool, &'static str>,
    ) -> Self {
        Self {
            dispatch,
            event,
            execute,
        }
    }

    pub fn Execute(&self, command: EditingCommandType) -> Result<bool, &'static str> {
        (self.execute)(command)
    }
}

// Kept: the editor offers a key to this child only if the widget did not
// handle it. Replacing the child leaves the installed command engine live.
pub trait IEditorKeyboardEngine {
    fn HandleKey(&self, ctx: &EditorKeyboardContext<'_>) -> Result<bool, &'static str>;
}

pub struct EditorKeyboardEngine {
    bindings: Box<dyn IKeyBindingEngine>,
    characters: Box<dyn ICharacterInputEngine>,
}

impl EditorKeyboardEngine {
    pub fn new(
        bindings: Box<dyn IKeyBindingEngine>,
        characters: Box<dyn ICharacterInputEngine>,
    ) -> Self {
        Self {
            bindings,
            characters,
        }
    }
}

impl Default for EditorKeyboardEngine {
    fn default() -> Self {
        Self::new(Box::new(KeyBindingEngine), Box::new(CharacterInputEngine))
    }
}

impl IEditorKeyboardEngine for EditorKeyboardEngine {
    // editor_key_bindings.cc:46-126. Keep only the fixed-size key text
    // across command execution, which can synchronously reenter script.
    fn HandleKey(&self, ctx: &EditorKeyboardContext<'_>) -> Result<bool, &'static str> {
        let event = ctx.event;
        let (raw, text) = {
            let event = event.borrow();
            let Some(key) = event.KeyEvent() else {
                return Ok(false);
            };
            (key.GetType() == Type::kRawKeyDown, key.text)
        };

        let mode = EditingKeyboardWritingMode(ctx.dispatch)?;
        let command = self.bindings.InterpretKeyEvent(&event.borrow(), mode);
        if let Some(command) = command {
            if raw && command.IsTextInsertion() {
                return Ok(false);
            }
            let handled = ctx.Execute(command)?;
            if raw || handled {
                return Ok(handled);
            }
        }
        if raw || !self.bindings.ShouldInsertCharacter(&event.borrow()) {
            return Ok(false);
        }
        let text = &text[..text
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(text.len())];

        self.characters.Insert(&CharacterInputContext {
            dispatch: ctx.dispatch,
            event,
            text,
        })
    }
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
    selection
        .SelectionView()
        .WithEditingPositions(dispatch.Document(), |ctx| {
            ctx.LayoutCaretFacts(&node)
                .map_or(WritingMode::kHorizontalTb, |facts| facts.writing_mode)
        })
        .ok_or("Editor keyboard resident writing-mode geometry")
}
