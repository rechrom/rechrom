//! ReplaceSelectionCommand prepares detached nodes before the first undoable
//! insertion. The caller owns the composite edit and publishes input.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! replace_selection_command.cc:193-312,1493-2068.
#![allow(non_snake_case)]

pub use fragment_insertion::{
    FragmentInsertionEngine, INbspNormalizationEngine, ISmartReplaceEngine, NbspNormalizationEngine,
    SmartReplaceEngine,
};
pub use fragment_preparation::FragmentPreparationEngine;
pub use interaction_editing_core::core::editing::commands::selection_replacement::*;

pub struct SelectionReplacementEngine {
    preparation: Box<dyn IFragmentPreparationEngine>,
    insertion: Box<dyn IFragmentInsertionEngine>,
}

impl SelectionReplacementEngine {
    pub fn new(
        preparation: Box<dyn IFragmentPreparationEngine>,
        insertion: Box<dyn IFragmentInsertionEngine>,
    ) -> Self {
        Self {
            preparation,
            insertion,
        }
    }
}

impl Default for SelectionReplacementEngine {
    fn default() -> Self {
        Self::new(
            Box::new(FragmentPreparationEngine),
            Box::new(FragmentInsertionEngine::default()),
        )
    }
}

impl ISelectionReplacementEngine for SelectionReplacementEngine {
    fn Replace(
        &self,
        source: &FragmentPreparationContext<'_, '_, '_>,
        target: &FragmentInsertionContext<'_>,
    ) -> ReplacementResult<ReplacementText> {
        let fragment = self.preparation.Prepare(source)?;
        // Test rendering can run layout. Recheck the editing root before
        // any insertion enters the caller's undo history.
        if !source.IsCurrent() || !source.GetDocument().Exists(fragment.root) {
            return Err(ReplacementAborted);
        }
        self.insertion.Insert(target, &fragment)?;
        Ok(fragment.trivial_text)
    }
}
