//! ReplacementFragment construction and test rendering outside undo.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! replace_selection_command.cc:193-454.
#![allow(non_snake_case)]

mod prepare;
use interaction_editing_core::core::editing::commands::selection_replacement::{
    FragmentPreparationContext, IFragmentPreparationEngine, ReplacementFragment, ReplacementResult,
};

pub struct FragmentPreparationEngine;

impl IFragmentPreparationEngine for FragmentPreparationEngine {
    fn Prepare(
        &self,
        source: &FragmentPreparationContext<'_, '_, '_>,
    ) -> ReplacementResult<ReplacementFragment> {
        let root = match source.fragment {
            Some(root) => root,
            None => source.GetDocument().CreateDocumentFragment()?,
        };
        let mut fragment = ReplacementFragment::new(root);
        prepare::Prepare(&mut fragment, source, source.root)?;
        Ok(fragment)
    }
}
