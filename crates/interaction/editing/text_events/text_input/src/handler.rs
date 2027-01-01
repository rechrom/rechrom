// Copyright (C) 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Blink Editor::HandleTextEvent (editor.cc:158-201).
use super::{
    ITextInputEngine, TextEntryContext, TextInputContext, TextInputEngine, TextInputError,
    TextNewlineContext, TextPasteContext, TextPasteData,
};
use interaction_editing_core::core::editing::{
    frame_editing::EditorSelectionCommands, serializers::selection_markup::RetainedFragment,
};
use std::rc::Rc;

impl ITextInputEngine for TextInputEngine {
    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        let dispatch = ctx.dispatch;
        let Some(frame) = dispatch.BoundFrameSelection() else {
            return Ok(false);
        };
        if !Rc::ptr_eq(frame.DocumentOwner(), dispatch.Document()) {
            return Ok(false);
        }
        frame.PrepareEditing();
        let commands = EditorSelectionCommands(dispatch);
        if !Rc::ptr_eq(commands.Selection().Document(), dispatch.Document()) {
            return Ok(false);
        }
        let _events = dispatch.EditorCommandEventQueueScope();
        // Release the event borrow before a child can run script. Retain only
        // the payload handles needed for the duration of that call.
        let native = ctx.event.borrow();
        let text = native.AsTextEvent().ok_or(TextInputError::NotTextEvent)?;
        if text.IsPaste() {
            let smart_replace = text.ShouldSmartReplace();
            let fragment;
            let plain;
            let data = if let Some(retained) = text.PastingFragment::<RetainedFragment>() {
                fragment = retained;
                TextPasteData::Fragment {
                    fragment: &fragment,
                    match_style: text.ShouldMatchStyle(),
                    transfer: text.DataTransfer(),
                }
            } else {
                plain = text.dataUTF16();
                TextPasteData::Plain(&plain)
            };
            drop(native);
            return self.paste.Paste(TextPasteContext {
                commands: &commands,
                event: ctx.event,
                smart_replace,
                data,
            });
        }
        let inserted = if text.data() == [10] {
            let line_break = text.IsLineBreak();
            drop(native);
            self.newline.Insert(&TextNewlineContext {
                commands: &commands,
                line_break,
            })
        } else {
            let composing = text.IsComposition();
            let data = text.dataUTF16();
            drop(native);
            self.entry.Insert(&TextEntryContext {
                commands: &commands,
                event: ctx.event,
                text: &data,
                composing,
            })
        };
        if inserted {
            commands.RevealSelectionAfterEditingOperation();
        }
        Ok(inserted)
    }
}
