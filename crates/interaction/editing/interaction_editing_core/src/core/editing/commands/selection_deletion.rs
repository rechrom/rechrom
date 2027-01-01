//! Deletion inside an open structural edit. The caller owns the undo group,
//! input event and final selection publication.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! delete_selection_command.h:39-110 and delete_selection_command.cc:113-188.
use super::{paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand};
use crate::core::editing::position::Position;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionDeletionOptions {
    pub smart_delete: bool,
    pub merge_blocks: bool,
    pub expand_for_special: bool,
}

impl Default for SelectionDeletionOptions {
    fn default() -> Self {
        Self {
            smart_delete: false,
            merge_blocks: true,
            expand_for_special: false,
        }
    }
}

pub struct SelectionDeletionContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub start: Position<u64>,
    pub end: Position<u64>,
    pub options: SelectionDeletionOptions,
}

pub type SelectionDeletionResult = EditResult<Position<u64>>;

// Kept: hosts can replace the DOM range mutation shared by typing, line
// breaks and nested paragraph edits independently of editor command policy.
pub trait ISelectionDeletionEngine {
    fn Delete(&self, context: SelectionDeletionContext<'_>) -> SelectionDeletionResult;
}
