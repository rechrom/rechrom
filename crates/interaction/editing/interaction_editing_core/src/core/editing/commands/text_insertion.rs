// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/insert_text_command.cc:283-458.
use super::{
    edit_command::PasswordEchoBehavior, paragraph_editing_context::EditResult,
    structural_editing_context::StructuralCommand, whitespace_rebalance::WhitespaceRebalanceMode,
};
use crate::core::editing::position::Position;

/// One normalized run, with the live target resolved after the preceding edit.
pub struct TextInsertionContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub start: Position<u64>,
    pub end: Position<u64>,
    pub text: &'a [u16],
    pub whitespace: WhitespaceRebalanceMode,
    pub echo: PasswordEchoBehavior,
    pub incremental: bool,
}

/// Style application can relocate both endpoints into new nodes.
pub struct InsertedText {
    pub start: Position<u64>,
    pub end: Position<u64>,
}

pub type TextInsertionResult = EditResult<InsertedText>;

// Kept: embedders can change insertion into a live DOM range independently
// of composition, newline handling and the enclosing typing transaction.
pub trait ITextInsertionEngine {
    fn Insert(&self, context: TextInsertionContext<'_>) -> TextInsertionResult;
}
