//! Read only the current frame's requested facts. Selection queries need
//! neither the Page's paint state nor a new lifecycle pass.
use super::{FrameDocument, FrameViewError, FrameViewHost, FrameViewScope, InteractionFrameId};
use interaction::embedder::{
    editing::{DragCaretForSelection, FrameCaretForSelection},
    frame::{CaretQuery, IFrameQueryProvider},
};
use layout::{lifecycle::ILayoutEngine, values::TextCaret};

impl FrameViewHost {
    /// The same Document lease and Layout heap as FrameHost::WithLayout.
    /// No lifecycle update or output delivery is allowed during this read.
    pub(super) fn ReadResidentLayout<T>(
        &self,
        frame: InteractionFrameId,
        read: impl FnOnce(&FrameDocument, &dyn ILayoutEngine) -> T,
    ) -> Result<T, FrameViewError> {
        let (_, _, doc) = self.Owners(frame)?;
        let _lease =
            super::super::LeaseLayoutDocument(&doc.engines.document).ok_or(FrameViewError::Busy)?;
        let _heap = Self::EnterLayoutHeap();
        let layout = doc
            .Layout()
            .try_borrow()
            .map_err(|_| FrameViewError::Busy)?;
        let _scope = FrameViewScope::Enter();
        Ok(read(&doc, &*layout))
    }
}

impl IFrameQueryProvider for FrameViewHost {
    fn IsPageFocused(&self, frame: InteractionFrameId) -> bool {
        self.Owners(frame)
            .ok()
            .and_then(|(_, local, _)| local.Page())
            .is_some_and(|page| page.IsPageFocused())
    }

    fn ActiveDocument(&self, frame: InteractionFrameId) -> Option<dom::Node> {
        let (_, _, doc) = self.Owners(frame).ok()?;
        let owner = doc.engines.document.Cell().try_borrow().ok()?;
        let native = owner.GetDocument();
        native.IsActive().then(|| native.RootHandle())
    }

    fn HasLayoutView(&self, frame: InteractionFrameId) -> bool {
        self.ReadResidentLayout(frame, |doc, layout| {
            doc.engines
                .document
                .Cell()
                .try_borrow()
                .is_ok_and(|owner| owner.GetDocument().IsActive())
                && layout.Query().Output().is_some()
        })
        .unwrap_or(false)
    }

    fn HasLayoutObject(&self, frame: InteractionFrameId, node: u64) -> bool {
        self.ReadResidentLayout(frame, |_, layout| {
            layout
                .EventRegistry()
                .EventRegistryLayout(Some(node))
                .is_some()
        })
        .unwrap_or(false)
    }

    fn TextOverflowOwner(&self, frame: InteractionFrameId, node: u64) -> Option<usize> {
        self.ReadResidentLayout(frame, |_, layout| {
            layout.Selection().SelectionTextOverflowOwnerIdentity(node)
        })
        .ok()
        .flatten()
    }

    fn Caret(
        &self,
        frame: InteractionFrameId,
        document: dom::Node,
        query: CaretQuery,
    ) -> Option<TextCaret> {
        self.ReadResidentLayout(frame, |doc, layout| {
            let owner = doc.engines.document.Cell().try_borrow().ok()?;
            let native = owner.GetDocument();
            if !native.IsActive() || native.RootHandle() != document {
                return None;
            }
            let output = layout.Query().Output()?;
            match query {
                CaretQuery::Insertion { focused } => {
                    let focused = focused?;
                    focused.AsNode().Index(native)?;
                    FrameCaretForSelection(
                        native,
                        output,
                        &doc.editing.selections,
                        Some(focused.Id()),
                    )
                }
                CaretQuery::Drag(selection) => {
                    DragCaretForSelection(native, output, Some(selection))
                }
            }
        })
        .ok()
        .flatten()
    }
}
