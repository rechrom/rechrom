//! ReplaceSelectionCommand's trivial and general insertion paths.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! replace_selection_command.cc:1372-2068.
#![allow(non_snake_case)]

mod insert;
mod markup;
mod positions;
pub use nbsp_normalization::{INbspNormalizationEngine, NbspNormalizationEngine};
pub use smart_replace::{ISmartReplaceEngine, SmartReplaceEngine};
mod styles;
use interaction_editing_core::core::editing::commands::selection_replacement::{
    FragmentInsertionContext, IFragmentInsertionEngine, ReplacementFragment, ReplacementResult,
};

pub struct FragmentInsertionEngine {
    spacing: Box<dyn ISmartReplaceEngine>,
    normalization: Box<dyn INbspNormalizationEngine>,
}

impl FragmentInsertionEngine {
    pub fn new(
        spacing: Box<dyn ISmartReplaceEngine>,
        normalization: Box<dyn INbspNormalizationEngine>,
    ) -> Self {
        Self {
            spacing,
            normalization,
        }
    }
}

impl Default for FragmentInsertionEngine {
    fn default() -> Self {
        Self::new(
            Box::new(SmartReplaceEngine),
            Box::new(NbspNormalizationEngine),
        )
    }
}

impl IFragmentInsertionEngine for FragmentInsertionEngine {
    fn Insert(
        &self,
        target: &FragmentInsertionContext<'_>,
        fragment: &ReplacementFragment,
    ) -> ReplacementResult {
        let mut command =
            insert::ReplaceSelectionCommand::new(self, target.options, target.input_type);
        command.DoApply(target.command, fragment, target.start, target.end)
    }
}
