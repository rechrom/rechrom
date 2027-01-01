//! Selection replacement runs inside the caller's composite edit. The two
//! borrowed contexts name the detached fragment and its live destination.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! replace_selection_command.cc:193-454,1372-2068 and composite_edit_command.cc:1840-1990.

use super::replace_selection_command::ReplaceSelectionOptions;
pub use super::{
    paragraph_editing_context::{
        EditResult as ReplacementResult, EditingAborted as ReplacementAborted,
    },
    replace_selection_command::{ReplacementFragment, ReplacementRange},
    structural_editing_context::StructuralCommand,
};
pub use crate::core::editing::frame_editing::FragmentPreparationContext;
use crate::core::editing::position::Position;
use interaction_event_dispatch::core::events::input_event::InputType;

pub type ReplacementText = Option<dom::persistent_document::CharacterData>;

pub struct FragmentInsertionContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub start: &'a Position<u64>,
    pub end: &'a Position<u64>,
    pub options: ReplaceSelectionOptions,
    pub input_type: InputType,
}

// Kept: callers can change how existing fragment nodes are prepared without
// taking responsibility for selection mutations or undo.
pub trait IFragmentPreparationEngine {
    fn Prepare(
        &self,
        source: &FragmentPreparationContext<'_, '_, '_>,
    ) -> ReplacementResult<ReplacementFragment>;
}

// Kept: the insertion policy shares the active command with paragraph moves.
pub trait IFragmentInsertionEngine {
    fn Insert(
        &self,
        target: &FragmentInsertionContext<'_>,
        fragment: &ReplacementFragment,
    ) -> ReplacementResult;
}

// Kept: the editor supplies one replacement workflow for DOM commands,
// clipboard insertion, editable drops and nested paragraph movement.
pub trait ISelectionReplacementEngine {
    fn Replace(
        &self,
        source: &FragmentPreparationContext<'_, '_, '_>,
        target: &FragmentInsertionContext<'_>,
    ) -> ReplacementResult<ReplacementText>;
}
