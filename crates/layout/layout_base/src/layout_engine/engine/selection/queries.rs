use crate::internal::layout_pass_scope::LayoutPassScope;
use crate::layout_engine::{LayoutRead, LayoutWrite};
use crate::layout_selection::SelectionStyleAndPaintInvalidation;
use std::rc::Rc;

// Kept: embedders can replace or omit selection operations on resident layout.
pub trait ILayoutSelectionEngine: Send + Sync {
    fn Apply(
        &self,
        pass: LayoutWrite<'_>,
        mutation: crate::layout_selection::SelectionMutation<'_>,
    ) -> bool;
    fn SelectionTextOverflowOwnerIdentity(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<usize>;
    fn InvalidateStyleAndPaintForSelection(
        &self,
        pass: LayoutWrite<'_>,
    ) -> SelectionStyleAndPaintInvalidation;
    fn SetContainsSelectionFocusByIdentity(
        &self,
        pass: LayoutWrite<'_>,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64>;
    fn AbsoluteLayoutSelectionBounds(&self, pass: LayoutRead<'_>) -> gfx::Rect;
    fn TextControlValueWithHardLineBreaks(
        &self,
        pass: LayoutRead<'_>,
        inner_editor: u64,
    ) -> Option<Rc<[u16]>>;
}

// Keep native edit state and its corresponding paint update in one
// exclusive document transaction, including when the producer is omitted.
impl LayoutWrite<'_> {
    /// Commit the canonical FrameSelection's borrowed flat-tree projection.
    /// Layout owns SelectionPaintRange and the resident SelectionState bits.
    pub fn CommitLayoutSelection<I: Iterator<Item = u64> + Clone>(
        self,
        range: Option<crate::layout_selection::LayoutSelectionRange<I>>,
        hidden: bool,
    ) -> bool {
        let layout = self.0;
        let _scope = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        let Some(tree) = layout.tree_.as_mut() else {
            return false;
        };
        let editing = tree.EditingState();
        let changed = editing
            .selections
            .layout_selection
            .borrow_mut()
            .Commit(tree, range, hidden);
        layout.RefreshSelectionPaintInputs(&changed.paint_objects);
        changed.committed
    }
    pub fn InvalidateStyleAndPaintForSelection(
        self,
    ) -> crate::layout_selection::SelectionStyleAndPaintInvalidation {
        let layout = self.0;
        let _scope = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        let Some(tree) = layout.tree_.as_mut() else {
            return Default::default();
        };
        let editing = tree.EditingState();
        let mut effects = editing
            .selections
            .layout_selection
            .borrow()
            .InvalidateStyleAndPaintForSelection(tree);
        layout.RefreshSelectionPaintInputs(&effects.paint_objects);
        effects.paint_objects.clear();
        effects
    }

    /// CaretDisplayItemClient::UpdateStyleAndLayout, cc:272-299. Page routes
    /// only the previous/current anchor ids; Layout retains native ownership,
    /// kCaret invalidation and targeted resident PrePaint input publication.
    pub fn InvalidateBlockCaretText(self, anchors: &[u64]) {
        let layout = self.0;
        let _scope = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        let Some(tree) = layout.tree_.as_mut() else {
            return;
        };
        let mut objects = Vec::new();
        for &anchor in anchors {
            objects.extend(tree.InvalidateCaretTextPaint(anchor));
        }
        layout.RefreshSelectionPaintInputs(&objects);
    }
}
