//! Blink core/editing/dom_selection.cc:65-105, 587-609, 687-718, 742-745,
//! 875-894. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The Window lends its frame selection for one synchronous operation.

use interaction_editing_core::core::editing::{
    editing_owners::InteractionDocument,
    local_frame_selection::{
        CompositionTextQuery, CompositionTextResult, NativeEditingBoundaryPoint, PageFrameSelection,
    },
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity, SelectionState};
use std::rc::Rc;

/// Script Selection's directional endpoints projected from the canonical
/// FrameSelection.  Range ordering remains a DOM concern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DOMSelectionSnapshot {
    pub anchor: dom::DOMBoundaryPoint,
    pub focus: dom::DOMBoundaryPoint,
}

pub struct DomSelection<'a>(pub &'a PageFrameSelection);

impl DomSelection<'_> {
    /// Mouse focus and label activation both inspect the current selection
    /// (mouse_event_manager.cc:541-639, html_label_element.cc:222-240).
    /// A text control can hold the active range without DOM endpoints.
    pub fn IsRange(document: &InteractionDocument, selections: &SelectionState) -> bool {
        selections
            .DOMSelection()
            .is_some_and(|s| s.anchor != s.focus)
            || selections
                .ActiveControl()
                .and_then(|id| selections.Get(document.borrow().GetDocument(), id))
                .is_some_and(|s| !s.Collapsed())
    }

    /// Raw directional positions. Node IDs are local to their Document.
    pub fn Snapshot(&self, document: &InteractionDocument) -> Option<DOMSelectionSnapshot> {
        if !Rc::ptr_eq(document, self.0.DocumentOwner()) {
            return None;
        }
        self.Boundaries(self.0.Current()?)
    }

    /// PrimaryRangeOrNull may compute visible positions and populate the
    /// cache. Reject another Document before doing either.
    pub fn RangeSnapshot(&self, document: &InteractionDocument) -> Option<DOMSelectionSnapshot> {
        if !Rc::ptr_eq(document, self.0.DocumentOwner()) {
            return None;
        }
        self.Boundaries(self.0.SelectionForDocumentRange()?)
    }

    fn Boundaries(&self, selection: DOMSelection) -> Option<DOMSelectionSnapshot> {
        let owner = self.0.DocumentOwner().borrow();
        let document = owner.GetDocument();
        let anchor = NativeEditingBoundaryPoint(document, selection.anchor)?;
        let focus = NativeEditingBoundaryPoint(document, selection.focus)?;
        document.ValidateRangeBoundaryPoints(anchor, focus).ok()?;
        Some(DOMSelectionSnapshot { anchor, focus })
    }

    pub fn UpdateFrameSelection(&self, range: Option<dom::DOMStaticRange>) -> bool {
        let Some(range) = range else {
            self.0.ClearSelection();
            return true;
        };
        self.0.SetSelectionFromRange(DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: EditingTextAffinity::Downstream,
        });
        true
    }

    /// Use the resident text iterator over the frame selection.
    pub fn Text(&self) -> Vec<u16> {
        let Some(selection) = self.0.Current() else {
            return Vec::new();
        };
        match self
            .0
            .CompositionText(CompositionTextQuery::SelectedTextForClipboard {
                selection,
                include_image_alt_text: false,
            }) {
            Some(CompositionTextResult::Text(text)) => text,
            _ => Vec::new(),
        }
    }
}
