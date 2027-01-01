//! Flat-tree facts borrowed for a single SelectionController read.
//! Positions use the original DOM endpoints and affinity on both sides.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/editing/selection_controller.cc:72-1524 and frame_selection.cc:931-970.
use layout::values::{
    DOMSelection, EditingPosition, EditingPositionOptions, EditingPositionWithAffinity as Caret,
};
use std::cmp::Ordering;

// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/text_granularity.h:31-43
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextGranularity {
    #[default]
    kCharacter,
    kWord,
    kSentence,
    kLine,
    kParagraph,
    kSentenceBoundary,
    kLineBoundary,
    kParagraphBoundary,
    kDocumentBoundary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionStartNeedsLayoutTreeUpdate;

// Kept: the range child owns selection policy. The provider streams the
// current tree synchronously, without retaining a cursor across layout.
pub trait IFlatRangeQuery {
    fn RangeLength(&self, selection: DOMSelection) -> usize;
    fn HasSelectableWord(&self, selection: DOMSelection) -> bool;
    fn RootUserSelectAllBounds(&self, node: u64) -> Option<(Caret, Caret)>;
    fn IsLastPositionInEditableRoot(
        &self,
        position: EditingPosition,
        selection: DOMSelection,
    ) -> bool;
    fn SkipWhitespace(&self, position: Caret) -> Option<Caret>;
    /// Start at the supplied position, excluding the terminal cursor.
    /// Stop immediately when the visitor returns false.
    fn VisitPositions(
        &self,
        from: Caret,
        forward: bool,
        visit: &mut dyn FnMut(Caret, Option<u64>) -> bool,
    );
    fn IsNonSelectableLayoutElement(&self, node: u64) -> bool;
}

// Kept: the host supplies the frame's document and prepared text geometry.
pub trait IFlatTreeQuery: IFlatRangeQuery + crate::markers::IMarkerGeometryQuery {
    fn CanStartSelection(&self, node: u64) -> Result<bool, SelectionStartNeedsLayoutTreeUpdate>;
    fn CanStartSelectionAfterLayoutTreeUpdate(&self, node: u64) -> bool;
    fn Compare(&self, a: EditingPosition, b: EditingPosition) -> Option<Ordering>;
    fn Equivalent(&self, a: Caret, b: Caret) -> bool;
    fn VisibleCaret(&self, position: Caret) -> Option<Caret>;
    fn IsValidDOMPosition(&self, position: Caret) -> bool;
    fn VisibleFlatSelection(&self, selection: DOMSelection) -> Option<DOMSelection>;
    fn SelectionHasFocus(&self, selection: Option<DOMSelection>, focused: Option<u64>) -> bool;
    fn IsSelectable(&self, node: u64) -> bool;
    fn NodeIsDraggable(&self, node: u64) -> bool;
    fn RootEditableHasChildren(&self, node: u64) -> Option<bool>;
    fn EnclosingBlock(&self, node: u64) -> Option<u64>;
    fn FirstVisibleInOrBefore(&self, node: u64) -> Option<Caret>;
    fn FirstPositionInNode(&self, node: u64) -> Option<Caret>;
    fn LastPositionInNode(&self, node: u64) -> Option<Caret>;
    fn ParentAnchoredPosition(&self, position: Caret) -> Option<Caret>;
    fn PreviousPosition(&self, position: Caret) -> Option<Caret>;
    fn PositionRespectingEditingBoundary(
        &self,
        anchor: EditingPosition,
        target: u64,
        hit: Caret,
        point: foundation::PhysicalOffset,
        options: EditingPositionOptions,
    ) -> Option<Caret>;
    fn ExpandWithGranularity(
        &self,
        selection: DOMSelection,
        granularity: TextGranularity,
    ) -> Option<DOMSelection>;
    fn StartRespectingGranularity(
        &self,
        position: Caret,
        granularity: TextGranularity,
    ) -> Option<Caret>;
    fn EndRespectingGranularity(
        &self,
        start: Caret,
        position: Caret,
        granularity: TextGranularity,
    ) -> Option<Caret>;
    fn AdjustAtBidiBoundary(&self, a: Caret, b: Caret) -> Option<DOMSelection>;
}
