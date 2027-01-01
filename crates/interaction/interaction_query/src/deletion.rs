//! DOM positions paired with a single flat-tree modifier read.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// editor_command.cc:221-259, typing_command.cc:179-193,931-1067,1124-1223.
use crate::movement::{IVisiblePositionQuery, VisiblePosition, VisibleSelection};
use crate::position::{Position, PositionDOM, PositionWithAffinity};
use layout::values::DOMSelection;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug)]
pub struct AnonymousPlaceholderFacts<N> {
    pub is_br: bool,
    pub has_layout_sibling: bool,
    pub parent_is_anonymous: bool,
    pub previous_parent_non_pseudo_node: Option<N>,
}

// Kept: beforeinput and typing use the same backward deletion unit.
pub trait ITargetRangeQuery: PositionDOM<Node = u64> {
    fn VisibleDOMSelection(&self, selection: DOMSelection) -> VisibleSelection<u64>;
    fn ComparePositions(&self, a: &Position<u64>, b: &Position<u64>) -> Option<Ordering>;
    fn StaticRange(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> Option<dom::DOMStaticRange>;
    fn PreviousBackwardDeletionPosition(&self, position: &Position<u64>) -> Position<u64>;
}

// Kept: the typing engine handles list breakout, tables and undo. These
// DOM navigation steps stay within the current editable boundary.
pub trait IDeletionQuery: ITargetRangeQuery + IVisiblePositionQuery {
    /// Normalize through the source DOM endpoints, including null positions.
    fn VisibleSelectionForDeletion(&self, selection: DOMSelection) -> VisibleSelection<u64>;
    fn PreviousPosition(&self, p: &Position<u64>) -> VisiblePosition<u64>;
    fn NextPosition(&self, p: &PositionWithAffinity<u64>) -> VisiblePosition<u64>;
    fn MostForwardCaretPosition(&self, p: &Position<u64>) -> Position<u64>;
    fn MostBackwardCaretPosition(&self, p: &Position<u64>) -> Position<u64>;
    fn IsStartOfParagraph(&self, p: &VisiblePosition<u64>) -> bool;
    fn EndOfParagraph(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64>;
    fn IsEndOfParagraph(&self, p: &VisiblePosition<u64>) -> bool;
    fn EnclosingTableCell(&self, p: &Position<u64>) -> Option<u64>;
    fn TableElementJustBefore(&self, p: &VisiblePosition<u64>) -> Option<u64>;
    fn TableElementJustAfter(&self, p: &VisiblePosition<u64>) -> Option<u64>;
    fn TableCaretMinOffset(&self, node: &u64) -> usize;
    fn AnonymousPlaceholderFacts(&self, node: &u64) -> Option<AnonymousPlaceholderFacts<u64>>;
}
