// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_block_element_command.cc:61-302.
//! The frame owns the composite edit. The caller lends the range action
//! for one synchronous selection walk, including nested list edits.
use super::{paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand};
use crate::core::editing::position::Position;
use dom::DOMRangeHandle;

pub type BlockFormattingResult = EditResult;

pub struct BlockFormattingContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub formatter: &'a dyn BlockElementFormatter,
    pub start: Position<u64>,
    pub end: Position<u64>,
}

// Kept: a host can replace selection preparation and traversal for both
// FormatBlock and IndentOutdent while retaining their command policies.
pub trait IBlockFormattingEngine {
    fn Apply(&self, context: BlockFormattingContext<'_>) -> BlockFormattingResult;
}

// Kept: ApplyBlockElementCommand is a Blink virtual class (FormatBlockCommand
// and IndentOutdentCommand override FormatSelection / FormatRange).
pub trait BlockElementFormatter {
    fn CreateBlockElement(&self, c: &StructuralCommand) -> EditResult<u64>;
    fn FormatRange(
        &self,
        c: &StructuralCommand,
        start: &Position<u64>,
        end: &Position<u64>,
        end_of_selection: &Position<u64>,
        block: &mut Option<u64>,
        next: &mut Option<DOMRangeHandle>,
    ) -> EditResult;
    /// Outdent handles the entire prepared selection. Other operations
    /// invoke the supplied paragraph walk on that same selection.
    fn FormatSelection(
        &self,
        c: &StructuralCommand,
        start: &Position<u64>,
        end: &Position<u64>,
        walk: &dyn Fn() -> EditResult,
    ) -> EditResult;
}
