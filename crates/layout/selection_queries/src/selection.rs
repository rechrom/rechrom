use layout_base::internal::layout_object::LayoutObject;
use layout_base::layout_engine::{ILayoutSelectionEngine, LayoutRead, LayoutWrite};
use layout_base::layout_selection::{SelectionMutation, SelectionStyleAndPaintInvalidation};
use std::rc::Rc;

pub struct LayoutSelectionEngine;
impl ILayoutSelectionEngine for LayoutSelectionEngine {
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: SelectionMutation<'_>) -> bool {
        match mutation {
            SelectionMutation::CommitLayoutSelection { range, hidden } => {
                pass.CommitLayoutSelection(range, hidden)
            }
            SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint { node_id } => {
                self.MarkEndpointForRepaint(pass, node_id);
                false
            }
            SelectionMutation::InvalidateBlockCaretText { anchors } => {
                pass.InvalidateBlockCaretText(anchors);
                false
            }
            SelectionMutation::InvalidateTextOverflowLayoutForNode { node_id } => {
                self.InvalidateTextOverflowLayoutForNode(pass, node_id)
            }
            SelectionMutation::InvalidateDocumentMarkerPaint { id } => {
                pass.InvalidateDocumentMarkerPaint(id)
            }
            SelectionMutation::MomentarilyRevealLastTypedCharacterIfSecure {
                node_id,
                offset,
                settings,
                scheduler,
            } => pass
                .MomentarilyRevealLastTypedCharacterIfSecure(node_id, offset, settings, scheduler),
        }
    }
    fn SelectionTextOverflowOwnerIdentity(
        &self,
        pass: LayoutRead<'_>,
        node_id: u64,
    ) -> Option<usize> {
        pass.WithLayoutTables(|| {
            let object = pass.Tree()?.GetLayoutObjectForNode(node_id)?;
            let owner = object.ContainingBlockForTextOverflow();
            (!owner.is_null()).then_some(owner as usize)
        })
    }
    fn InvalidateStyleAndPaintForSelection(
        &self,
        pass: LayoutWrite<'_>,
    ) -> SelectionStyleAndPaintInvalidation {
        pass.InvalidateStyleAndPaintForSelection()
    }
    /// The owner may be anonymous. The frame holds the same document
    /// throughout the synchronous lookup and update.
    fn SetContainsSelectionFocusByIdentity(
        &self,
        pass: LayoutWrite<'_>,
        owner_identity: usize,
        contains_focus: bool,
    ) -> Option<u64> {
        pass.Read().WithLayoutTables(|| {
            let owner = owner_identity as *mut LayoutObject;
            assert!(!owner.is_null(), "selection text-overflow owner");
            let owner = unsafe { &mut *owner };
            if owner.StyleRef().TextOverflow().IsClip()
                || owner.ContainsSelectionFocus() == contains_focus
            {
                return None;
            }
            owner.SetContainsSelectionFocus(contains_focus);
            owner.DOMNodeHandle().map(|node| node.Id())
        })
    }
    fn AbsoluteLayoutSelectionBounds(&self, pass: LayoutRead<'_>) -> gfx::Rect {
        pass.WithLayoutTables(|| {
            let Some(tree) = pass.Tree() else {
                return gfx::Rect::default();
            };
            let editing = tree.EditingState();
            let bounds = editing
                .selections
                .layout_selection
                .borrow()
                .AbsoluteSelectionBounds(tree);
            bounds
        })
    }
    fn TextControlValueWithHardLineBreaks(
        &self,
        pass: LayoutRead<'_>,
        inner_editor: u64,
    ) -> Option<Rc<[u16]>> {
        pass.WithLayoutTables(|| self.HardWrappedValue(pass.Tree()?, inner_editor))
    }
}

impl LayoutSelectionEngine {
    /// selection_controller.cc:145-160. Only the endpoint layer needs repaint.
    fn MarkEndpointForRepaint(&self, pass: LayoutWrite<'_>, node_id: u64) {
        pass.Read().WithLayoutTables(|| {
            let Some(tree) = pass.Read().Tree() else {
                return;
            };
            let Some(object) = tree.GetLayoutObjectForNode(node_id) else {
                return;
            };
            if let Some(layer) = unsafe { object.PaintingLayerDefault().as_mut() } {
                layer.SetNeedsRepaint();
            }
        })
    }

    /// SelectionEditor::InvalidateTextOverflowLayoutForNode,
    /// selection_editor.cc:196-212. Only the deferred document task dirties
    /// the block and its children. Hit testing stays layout-clean.
    fn InvalidateTextOverflowLayoutForNode(&self, pass: LayoutWrite<'_>, node_id: u64) -> bool {
        pass.Read().WithLayoutTables(|| {
            let Some(owner) = pass
                .Read()
                .Tree()
                .and_then(|tree| tree.GetLayoutObjectForNode(node_id))
                .map(|owner| owner as *const LayoutObject as *mut LayoutObject)
            else {
                return false;
            };
            let reason =
                std::ptr::addr_of!(layout_base::internal::layout_invalidation_reason::kStyleChange);
            unsafe { &mut *owner }.SetNeedsLayout(reason);
            let mut child = unsafe { &*owner }.SlowFirstChild();
            while let Some(current) = unsafe { child.as_mut() } {
                let next = current.NextSibling();
                if current.IsLayoutBlock() {
                    current.SetNeedsLayout(reason);
                }
                child = next;
            }
            true
        })
    }
}
