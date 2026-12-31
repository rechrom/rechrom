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

pub struct LayoutSelectionEngine;
impl ILayoutSelectionEngine for LayoutSelectionEngine {
    fn Apply(
        &self,
        pass: LayoutWrite<'_>,
        mutation: crate::layout_selection::SelectionMutation<'_>,
    ) -> bool {
        let engine = pass.0;
        use crate::layout_selection::SelectionMutation;
        match mutation {
            SelectionMutation::CommitLayoutSelection { range, hidden } => {
                engine.CommitLayoutSelection(range, hidden)
            }
            SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint { node_id } => {
                engine.MarkSelectionEndpointPaintingLayerNeedsRepaint(node_id);
                false
            }
            SelectionMutation::InvalidateBlockCaretText { anchors } => {
                engine.InvalidateBlockCaretText(anchors);
                false
            }
            SelectionMutation::InvalidateTextOverflowLayoutForNode { node_id } => {
                engine.InvalidateTextOverflowLayoutForNode(node_id)
            }
            SelectionMutation::InvalidateDocumentMarkerPaint { id } => {
                engine.InvalidateDocumentMarkerPaint(id)
            }
            SelectionMutation::MomentarilyRevealLastTypedCharacterIfSecure {
                node_id,
                offset,
                settings,
                scheduler,
            } => engine
                .MomentarilyRevealLastTypedCharacterIfSecure(node_id, offset, settings, scheduler),
        }
    }
    fn SelectionTextOverflowOwnerIdentity(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<usize> {
        pass.0.SelectionTextOverflowOwnerIdentity(node_id)
    }
    fn InvalidateStyleAndPaintForSelection(
        &self,
        pass: LayoutWrite<'_>,
    ) -> SelectionStyleAndPaintInvalidation {
        pass.0.InvalidateStyleAndPaintForSelection()
    }
    fn SetContainsSelectionFocusByIdentity(
        &self,
        pass: LayoutWrite<'_>,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64> {
        pass.0
            .SetContainsSelectionFocusByIdentity(owner_identity, contains_focus)
    }
    fn AbsoluteLayoutSelectionBounds(&self, pass: LayoutRead<'_>) -> gfx::Rect {
        pass.0.AbsoluteLayoutSelectionBounds()
    }
    fn TextControlValueWithHardLineBreaks(
        &self,
        pass: LayoutRead<'_>,
        inner_editor: u64,
    ) -> Option<Rc<[u16]>> {
        pass.0.TextControlValueWithHardLineBreaks(inner_editor)
    }
}
