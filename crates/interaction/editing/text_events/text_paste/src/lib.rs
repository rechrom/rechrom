// Copyright (C) 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/editor.cc:158-173,279-319.
//! TextEvent paste receives a retained DOM fragment or a borrowed UTF-16 run.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    commands::replace_selection_command::ReplaceSelectionOptions,
    editing_event_dispatch::TextInputError,
    editor::IsEditableSelection,
    frame_editing::{FrameEditingCommands, ReplaceFragmentWithOptions},
    serializers::selection_markup::RetainedFragment,
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer, dom::events::event::EventRef,
    events::input_event::InputType,
};
use std::rc::Rc;

pub enum TextPasteData<'a> {
    Plain(&'a [u16]),
    Fragment {
        fragment: &'a RetainedFragment,
        match_style: bool,
        transfer: Option<Rc<DataTransfer>>,
    },
}

pub struct TextPasteContext<'a> {
    pub commands: &'a FrameEditingCommands<'a>,
    pub event: &'a EventRef,
    pub smart_replace: bool,
    pub data: TextPasteData<'a>,
}

// Kept: a caller can choose the TextEvent paste behavior independently
// of clipboard permissions and structural fragment insertion.
pub trait ITextPasteEngine {
    fn Paste(&self, ctx: TextPasteContext<'_>) -> Result<bool, TextInputError>;
}

pub struct TextPasteEngine;

impl ITextPasteEngine for TextPasteEngine {
    fn Paste(&self, ctx: TextPasteContext<'_>) -> Result<bool, TextInputError> {
        let dispatch = ctx.commands.Dispatch();
        let plain;
        let (fragment, match_style, transfer) = match ctx.data {
            TextPasteData::Plain(text) => {
                plain = dispatch
                    .CreatePasteTextFragment(text)
                    .map_err(TextInputError::Editor)?;
                (&plain, true, None)
            }
            TextPasteData::Fragment {
                fragment,
                match_style,
                transfer,
            } => (fragment, match_style, transfer),
        };
        // Editor::HandleTextEvent consumes a paste even if the current
        // selection no longer accepts a replacement.
        let Some(selection) = dispatch.FrameSelection().Current() else {
            return Ok(true);
        };
        if selection.anchor.IsNull()
            || selection.focus.IsNull()
            || !IsEditableSelection(
                dispatch,
                ctx.commands.Selection().Document(),
                selection,
                false,
            )
        {
            return Ok(true);
        }
        let result = if fragment.IsCurrent(dispatch.Document()) {
            ReplaceFragmentWithOptions(
                ctx.commands,
                fragment.root.Id(),
                ReplaceSelectionOptions {
                    prevent_nesting: true,
                    sanitize_fragment: true,
                    smart_replace: ctx.smart_replace,
                    match_style,
                    ..Default::default()
                },
                InputType::kInsertFromPaste,
                transfer,
            )
            .map_err(|_| TextInputError::Editor("ReplaceSelectionCommand aborted"))
        } else {
            Err(TextInputError::Editor("paste fragment document changed"))
        };
        ctx.commands.RevealSelectionAfterEditingOperation();
        result.map(|_| true)
    }
}
