// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/drag_caret.cc:55-57,76-87
// (IsContentRichlyEditable, NodeWillBeRemoved); core/page/drag_controller.cc:
// 503-504 (SetCaretPosition), 550-575 (SetSelectionToDragCaret), 577-597
// (DispatchTextInputEventFor); editing_utilities.cc:1976-1984.
//! Page::GetDragCaret(): the drop caret's PositionWithAffinity, kept as a
//! live DOM Range on the frame's Document so the Range fixup follows DOM
//! edits made by drop listeners. No position copy outlives the Document.

use crate::core::editing::{
    editing_owners::InteractionDocument,
    editing_position_context::{CompositionTextQuery, CompositionTextResult},
    local_frame_selection::PageFrameSelection,
};
use layout::editing::{DOMSelection, EditingPosition, EditingTextAffinity};
use std::rc::Rc;

pub struct DragCaret {
    document: InteractionDocument,
    range: dom::DOMRangeHandle,
    affinity: EditingTextAffinity,
    /// The source PositionWithAffinity's anchor, which Range's fixup does
    /// not move.
    original_anchor: u64,
}

impl DragCaret {
    /// TryDocumentDrag's caret placement
    /// (drag_controller.cc:503-504): the caret position for the viewport
    /// `point`, through the frame's FrameSelection
    /// (CreateVisiblePosition(frame->PositionForPoint(point))).
    pub fn ForViewportPoint(
        frame: &PageFrameSelection,
        point: (i32, i32),
    ) -> Result<Option<Rc<Self>>, &'static str> {
        let Some(selection) = frame.CaretSelectionForViewportPoint(point) else {
            return Ok(None);
        };
        let Some(CompositionTextResult::Range(range)) =
            frame.CompositionText(CompositionTextQuery::SelectionRange(selection))
        else {
            return Err("DragCaret native boundary range");
        };
        let document = frame.DocumentOwner().clone();
        let range = document
            .borrow_mut()
            .GetDocumentMut()
            .CreateRange(range.start, range.end)
            .map_err(|_| "DragCaret native range")?;
        Ok(Some(Rc::new(Self {
            document,
            range,
            affinity: selection.affinity,
            original_anchor: selection.anchor.node_id.ok_or("DragCaret missing anchor")?,
        })))
    }

    /// DragCaret::CaretPosition() as a collapsed DOM selection.
    pub fn Selection(&self) -> Option<DOMSelection> {
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        let range = d.Range(&self.range)?;
        Some(DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: self.affinity,
        })
    }

    fn Node(&self) -> Option<u64> {
        self.Selection()?.anchor.node_id
    }

    /// The caret position is still in its connected Document
    /// (PositionWithAffinity::IsConnected).
    pub fn IsConnected(&self) -> bool {
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        d.IsActive()
            && d.FindNodeById(self.original_anchor)
                .is_some_and(|node| d.IsConnectedToDocument(node))
            && d.Range(&self.range).is_some_and(|range| {
                [range.start, range.end].iter().all(|p| {
                    d.FindNodeById(p.node_id)
                        .is_some_and(|n| d.IsConnectedToDocument(n))
                })
            })
    }

    /// DragCaret::IsContentRichlyEditable (drag_caret.cc:55-57).
    pub fn IsRichlyEditable(&self) -> bool {
        let Some(node) = self.Node() else {
            return false;
        };
        let owner = self.document.borrow();
        foundation::editable::IsRichlyEditable(
            &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
            node,
            Default::default(),
        )
    }

    /// FindEventTargetFrom(frame, the caret's visible selection)
    /// (editing_utilities.cc:1976-1984), as DispatchTextInputEventFor targets the
    /// drop's TextEvent (drag_controller.cc:577-597): the caret's nearest
    /// element, across shadow hosts.
    pub fn EventTargetElement(&self) -> Option<u64> {
        let node = self.Node()?;
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        let mut node = d.FindNodeById(node);
        while let Some(i) = node {
            if d.Node(i).Type() == dom::DOMNodeType::kElement {
                return Some(d.Node(i).Id());
            }
            node = d.Node(i).Parent().or_else(|| d.OwnerShadowHost(i));
        }
        None
    }

    /// ConcludeEditDrag's `inner_frame->Selection().SetSelection(
    /// SelectionInDOMTree::Builder().Collapse(drag_caret).Build())`
    /// (drag_controller.cc:550-575): true when the caret is connected and the
    /// new selection has an editable root.
    pub fn SetFrameSelection(&self, frame: &PageFrameSelection) -> bool {
        let Some(selection) = self.Selection() else {
            return false;
        };
        let connected = {
            let owner = self.document.borrow();
            let d = owner.GetDocument();
            [selection.anchor, selection.focus].iter().all(|p| {
                p.node_id
                    .and_then(|id| d.FindNodeById(id))
                    .is_some_and(|node| d.IsConnectedToDocument(node))
            })
        };
        if !connected {
            return false;
        }
        frame.SetSelection(self.Selection(), Default::default());
        frame.PrepareEditing();
        frame.VisibleSelectionRootEditableElement().is_some()
    }

    /// DragCaret::NodeWillBeRemoved (drag_caret.cc:76-87), from
    /// Document::NodeWillBeRemoved (document.cc:6467-6471): whether the
    /// removed `node` of `owner`'s Document is a shadow-including inclusive
    /// ancestor of the caret's anchor. The DOM is borrowed for the removal,
    /// so only the caret's own identities are read.
    pub fn NodeWillBeRemoved(
        &self,
        owner: &InteractionDocument,
        document: &dom::Document,
        node: usize,
    ) -> bool {
        if !Rc::ptr_eq(&self.document, owner) {
            return false;
        }
        let Some(anchor) = document.FindNodeById(self.original_anchor) else {
            return false;
        };
        document.IsShadowIncludingInclusiveAncestor(node, anchor)
    }
}
