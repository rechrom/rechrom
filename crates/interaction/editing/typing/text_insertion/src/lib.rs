// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/insert_text_command.cc:283-458.
#![allow(non_snake_case)]

pub use interaction_editing_core::core::editing::commands::text_insertion::{
    ITextInsertionEngine, InsertedText, TextInsertionContext, TextInsertionResult,
};
use interaction_editing_core::core::editing::{
    commands::{
        apply_style_command::StyleApplication,
        composite_edit_command::{InsertNodeAt, RemovePlaceholderAt},
        paragraph_editing_context::{EditResult, EditingAborted},
        structural_editing_context::StructuralCommand,
        whitespace_rebalance::WhitespaceEdit,
    },
    editing_utilities::ComputePlaceholderToCollapseAt,
    position::{Position, PositionTree},
};

pub struct TextInsertionEngine;

impl ITextInsertionEngine for TextInsertionEngine {
    fn Insert(&self, context: TextInsertionContext<'_>) -> TextInsertionResult {
        let TextInsertionContext {
            command,
            start,
            end,
            text,
            whitespace,
            ..
        } = context;
        let caret = if start == end {
            start
        } else {
            command.DeleteSelection((start, end), Default::default())?
        };
        let mut inserted = InsertAt(command, caret, text)?;
        if text.is_empty() {
            return Ok(inserted);
        }

        // insert_text_command.cc:410-425. Rebalancing preserves UTF-16
        // length. Composition checks the entire run, ordinary typing its edges.
        command.RebalanceWhitespace(WhitespaceEdit::Inserted {
            start: &inserted.start,
            end: &inserted.end,
            text,
            mode: whitespace,
        })?;

        // insert_text_command.cc:428-458. Applying the typing style can
        // split text nodes and replace the original selection endpoints.
        if style::editing_style::ENABLED {
            if let Some(style) = command.TypingStyle() {
                command.SetApplyStyleSelection(&inserted.start, &inserted.end);
                command.UpdateStyleAndLayout();
                let prepared = command.PrepareOwnedStyle(style, &inserted.end)?;
                command.SetTypingStyle(prepared.clone());
                if let Some(style) = prepared {
                    command.ApplyStyle(
                        StyleApplication::Range(style),
                        &inserted.start,
                        &inserted.end,
                    )?;
                    (inserted.start, inserted.end) = command.EndingPositions();
                }
            }
        }
        Ok(inserted)
    }
}

// insert_text_command.cc:283-302,391-403. An existing text node survives
// placeholder removal. For a new node insert first to keep the caret valid.
fn InsertAt(
    command: &StructuralCommand,
    caret: Position<u64>,
    text: &[u16],
) -> TextInsertionResult {
    command.UpdateStyleAndLayout();
    let placeholder = ComputePlaceholderToCollapseAt(command, &caret);
    let remove_placeholder = || -> EditResult {
        if !placeholder.IsNull()
            && (!command.EditingUseDomPositionApiEnabled()
                || command.RawLineBreakExists(&placeholder))
        {
            RemovePlaceholderAt(command, &placeholder)?;
        }
        Ok(())
    };

    let position = caret.ToOffsetInAnchor(command);
    let node = position
        .ComputeContainerNode(command)
        .ok_or(EditingAborted)?;
    let (node, offset) = if command.IsText(&node) {
        let offset = position.ComputeOffsetInContainerNode(command);
        remove_placeholder()?;
        command.InsertText(node, offset, text)?;
        (node, offset)
    } else if !text.is_empty() {
        let node = command.CreateCommandText(text)?;
        InsertNodeAt(command, node, &position)?;
        remove_placeholder()?;
        (node, 0)
    } else {
        return Ok(InsertedText {
            start: position.clone(),
            end: position,
        });
    };
    Ok(InsertedText {
        start: Position::new(node, offset),
        end: Position::new(node, offset + text.len()),
    })
}
