// Copyright (C) 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Blink Editor::HandleTextEvent (editor.cc:158-201).
use super::{ITextInputEngine, TextInputContext, TextInputError};
use interaction_editing_core::core::editing::{
    editor::PasswordEchoBehavior,
    ime::local_input_method_controller::editor_text_event::WithTextEditor,
    serializers::selection_markup::RetainedFragment,
};
use interaction_event_dispatch::core::events::input_event::InputType;

pub struct TextInputEngine;

impl ITextInputEngine for TextInputEngine {
    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        WithTextEditor(ctx.dispatch, |editor| {
            let native = ctx.event.borrow();
            let text = native.AsTextEvent().ok_or(TextInputError::NotTextEvent)?;
            if text.IsPaste() {
                let smart = text.ShouldSmartReplace();
                if let Some(fragment) = text.PastingFragment::<RetainedFragment>() {
                    let match_style = text.ShouldMatchStyle();
                    let transfer = text.DataTransfer();
                    drop(native);
                    editor.ReplaceSelectionWithFragment(
                        Some(&fragment),
                        false,
                        smart,
                        match_style,
                        InputType::kInsertFromPaste,
                        PasswordEchoBehavior::kDoNotEcho,
                        transfer.as_ref(),
                    );
                } else {
                    let data = text.dataUTF16();
                    drop(native);
                    editor.ReplaceSelectionWithText(
                        &data,
                        false,
                        smart,
                        InputType::kInsertFromPaste,
                        PasswordEchoBehavior::kDoNotEcho,
                    );
                }
                return Ok(true);
            }
            if text.data() == [10] {
                let line_break = text.IsLineBreak();
                drop(native);
                return Ok(if line_break {
                    editor.InsertLineBreak()
                } else {
                    editor.InsertParagraphSeparator()
                });
            }

            // editor.cc:183-196. Only touch-aware hosts distinguish a
            // confirmed physical key from other underlying events.
            let keyboard = ctx.dispatch.EditingOwners().keyboard_preferences.get();
            let physical = !keyboard.touch_password_echo
                || native
                    .BaseEvent()
                    .UnderlyingEvent()
                    .is_some_and(|underlying| {
                        underlying
                            .borrow()
                            .AsKeyboardEvent()
                            .and_then(|key| key.KeyEvent())
                            .is_some_and(|key| key.is_confirmed_physical_keyboard_input)
                    });
            let echo = if physical {
                PasswordEchoBehavior::kEchoIfPasswordEchoPhysicalEnabled
            } else {
                PasswordEchoBehavior::kEchoIfPasswordEchoTouchEnabled
            };
            let composition = text.IsComposition();
            let data = text.dataUTF16();
            drop(native);
            Ok(editor.InsertTextWithoutSendingTextEvent(
                &data,
                false,
                Some(ctx.event),
                composition,
                InputType::kInsertText,
                echo,
                None,
            ))
        })
    }
}
