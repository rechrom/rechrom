// Copyright (C) 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/editor.cc:174-182,529-559.
//! TextEvent line breaks and paragraph separators use the open typing command.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    editor::IsEditableSelection,
    frame_editing::{FrameEditingCommands, InsertNewline},
};

pub struct TextNewlineContext<'a> {
    pub commands: &'a FrameEditingCommands<'a>,
    pub line_break: bool,
}

// Kept: this child chooses the newline command for a DOM TextEvent.
// Widget commands and IME retain their own entry points.
pub trait ITextNewlineEngine {
    fn Insert(&self, ctx: &TextNewlineContext<'_>) -> bool;
}

pub struct TextNewlineEngine;

impl ITextNewlineEngine for TextNewlineEngine {
    fn Insert(&self, ctx: &TextNewlineContext<'_>) -> bool {
        let dispatch = ctx.commands.Dispatch();
        let document = ctx.commands.Selection().Document();
        let Some(selection) = dispatch.FrameSelection().Current() else {
            return false;
        };
        if !IsEditableSelection(dispatch, document, selection, false) {
            return false;
        }
        // Editor::InsertParagraphSeparator falls back to InsertLineBreak
        // in a plain-text editor.
        let line_break =
            ctx.line_break || !IsEditableSelection(dispatch, document, selection, true);
        InsertNewline(ctx.commands, line_break)
    }
}
