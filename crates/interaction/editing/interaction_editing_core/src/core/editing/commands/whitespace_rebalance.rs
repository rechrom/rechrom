// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:757-1029
//! and insert_text_command.cc:410-425. Each operation borrows the active
//! composite edit. A split can relocate its insertion point during cleanup.
use super::{paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand};
use crate::core::editing::position::Position;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhitespaceRebalanceMode {
    Edges,
    All,
}

pub enum WhitespaceEdit<'a> {
    Inserted {
        start: &'a Position<u64>,
        end: &'a Position<u64>,
        text: &'a [u16],
        mode: WhitespaceRebalanceMode,
    },
    Boundary(&'a Position<u64>),
    BeforeSplit(&'a mut Position<u64>),
    DeleteInsignificantDownstream(&'a Position<u64>),
}

pub type WhitespaceRebalanceResult = EditResult;

// Kept: hosts can replace live whitespace handling for typing, paste,
// paragraph breaks and deletion without replacing the commands or undo owner.
pub trait IWhitespaceRebalanceEngine {
    fn Rebalance(
        &self,
        command: &StructuralCommand,
        edit: WhitespaceEdit<'_>,
    ) -> WhitespaceRebalanceResult;
}
