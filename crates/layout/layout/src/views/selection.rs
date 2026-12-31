//! Wave E: selection, caret and editing queries.
//!
//! Commands of this family cross boundary 3 as
//! `LayoutMutation::Selection(SelectionMutation)`; the calls below return
//! data and stay synchronous queries over the same resident engine.

pub use layout_base::layout_selection::SelectionStyleAndPaintInvalidation;

pub use layout_base::layout_selection::{LayoutSelectionNodes, SelectionMutation};

use crate::LayoutEngine;

// Kept: embedders implement this query surface for their own resident state.
pub trait SelectionQueries {
    /// Call-scoped identity of the node's ContainingBlockForTextOverflow.
    fn SelectionTextOverflowOwnerIdentity(&self, node_id: u64) -> Option<usize>;
}

// Kept: embedders implement this query surface for their own resident state.
pub trait SelectionQueriesMut: SelectionQueries {
    fn InvalidateStyleAndPaintForSelection(&mut self) -> SelectionStyleAndPaintInvalidation;

    fn SetContainsSelectionFocusByIdentity(
        &mut self,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64>;
}

impl LayoutEngine {
    #[inline]
    pub fn Selection(&self) -> &dyn SelectionQueries {
        self
    }

    #[inline]
    pub fn SelectionMut(&mut self) -> &mut dyn SelectionQueriesMut {
        self
    }
}

impl SelectionQueries for LayoutEngine {
    #[inline]
    fn SelectionTextOverflowOwnerIdentity(&self, node_id: u64) -> Option<usize> {
        let (engine, pass) = self.engine.SelectionEngine()?;
        engine.SelectionTextOverflowOwnerIdentity(pass, node_id)
    }
}

impl SelectionQueriesMut for LayoutEngine {
    #[inline]
    fn InvalidateStyleAndPaintForSelection(&mut self) -> SelectionStyleAndPaintInvalidation {
        self.engine
            .SelectionEngineMut()
            .map_or_else(Default::default, |(engine, pass)| {
                engine.InvalidateStyleAndPaintForSelection(pass)
            })
    }
    #[inline]
    fn SetContainsSelectionFocusByIdentity(
        &mut self,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64> {
        let (engine, pass) = self.engine.SelectionEngineMut()?;
        engine.SetContainsSelectionFocusByIdentity(pass, owner_identity, contains_focus)
    }
}
