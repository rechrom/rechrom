//! The document lends text offsets. The editor owns the marker index.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// document_marker_controller.cc:628-664,759-819 and text_suggestion_controller.cc:78-103.
use layout::values::EditingPositionWithAffinity;

#[derive(Clone, Copy)]
pub enum MarkerProbe {
    /// Word around the original DOM hit, converted to the flat tree.
    Word,
    /// Check the parent-anchored DOM position before looking up the word.
    Spelling {
        focused: Option<u64>,
        page_default: bool,
    },
    /// Adjacent code units or graphemes at a text node boundary.
    Suggestion,
}

#[derive(Clone, Copy)]
pub struct MarkerTextRange {
    pub document: u128,
    pub node: u64,
    pub start: usize,
    pub end: usize,
    pub text_length: Option<usize>,
}

// Kept: both suggestion taps and flat-tree pointer hits borrow this view.
pub trait IMarkerGeometryQuery: super::positions::IDOMPositionQuery {
    /// Visit text nodes in source order until the caller returns false.
    fn VisitMarkerText(
        &self,
        position: EditingPositionWithAffinity,
        probe: MarkerProbe,
        visit: &mut dyn FnMut(MarkerTextRange) -> bool,
    );
}

use crate::position::Position;

/// Input ranges use DOM anchors. Grammar checks convert both endpoints to
/// the flat tree before intersecting spelling markers.
#[derive(Clone, Copy)]
pub enum MarkerRangeTree {
    DOM,
    Flat,
}

// Kept: the provider owns the text iterator and tree conversion. Only the
// document's marker controller owns groups, payloads and paint effects.
// input_method_controller.cc:810-887, document_marker_controller.cc:412-486.
pub trait ICompositionMarkerQuery {
    fn IsTextControl(&self, node: &u64) -> bool;
    fn ImeSpanRange(
        &self,
        root: &u64,
        start: usize,
        end: usize,
    ) -> Option<(Position<u64>, Position<u64>)>;
    fn SpellCheckingEnabledAt(&self, position: &Position<u64>) -> bool;
    fn DocumentIdentity(&self, node: &u64) -> u128;
    /// One nonempty rendered DOM run at a time, in TextIterator order.
    fn VisitRenderedMarkerText(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        visit: &mut dyn FnMut(u64, usize, usize),
    );
    /// Include unrendered text and stop when the caller has found a match.
    fn VisitMarkerRange(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        tree: MarkerRangeTree,
        visit: &mut dyn FnMut(u64, usize, usize) -> bool,
    );
}
