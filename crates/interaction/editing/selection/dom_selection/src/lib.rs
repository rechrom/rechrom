//! Blink core/editing/dom_selection.cc:65-105, 587-609, 687-718, 742-745,
//! 875-894. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The Window lends its frame selection for one synchronous operation.

#![allow(non_snake_case)]

use interaction_editing_core::core::editing::local_frame_selection::{
    NativeEditingBoundaryPoint, PageFrameSelection,
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};

/// Script Selection's directional endpoints projected from the canonical
/// FrameSelection.  Range ordering remains a DOM concern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DOMSelectionSnapshot {
    pub anchor: dom::DOMBoundaryPoint,
    pub focus: dom::DOMBoundaryPoint,
}

/// The Selection API preserves direction, while getRangeAt can resolve a
/// cached or visible range (dom_selection.cc:587-609,687-718).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMSelectionQuery {
    Endpoints,
    PrimaryRange,
}

// Kept: an embedder can replace script-facing selection reads and writes
// while retaining the page's native focus and text-control behavior.
pub trait IDOMSelectionEngine {
    fn Snapshot(
        &self,
        frame: &PageFrameSelection,
        query: DOMSelectionQuery,
    ) -> Option<DOMSelectionSnapshot>;
    fn SetRange(&self, frame: &PageFrameSelection, range: Option<dom::DOMStaticRange>) -> bool;
    fn Text(&self, frame: &PageFrameSelection) -> Vec<u16>;
}

pub struct DOMSelectionEngine;

impl IDOMSelectionEngine for DOMSelectionEngine {
    fn Snapshot(
        &self,
        frame: &PageFrameSelection,
        query: DOMSelectionQuery,
    ) -> Option<DOMSelectionSnapshot> {
        let selection = match query {
            DOMSelectionQuery::Endpoints => frame.Current()?,
            DOMSelectionQuery::PrimaryRange => frame.SelectionForDocumentRange()?,
        };
        let owner = frame.DocumentOwner().borrow();
        let document = owner.GetDocument();
        let anchor = NativeEditingBoundaryPoint(document, selection.anchor)?;
        let focus = NativeEditingBoundaryPoint(document, selection.focus)?;
        document.ValidateRangeBoundaryPoints(anchor, focus).ok()?;
        Some(DOMSelectionSnapshot { anchor, focus })
    }

    fn SetRange(&self, frame: &PageFrameSelection, range: Option<dom::DOMStaticRange>) -> bool {
        let Some(range) = range else {
            frame.ClearSelection();
            return true;
        };
        frame.SetSelectionFromRange(DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: EditingTextAffinity::Downstream,
        });
        true
    }

    /// Use the resident text iterator over the frame selection.
    fn Text(&self, frame: &PageFrameSelection) -> Vec<u16> {
        let Some(selection) = frame.Current() else {
            return Vec::new();
        };
        frame
            .SelectedTextForClipboard(selection, false)
            .unwrap_or_default()
    }
}
