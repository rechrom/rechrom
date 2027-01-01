//! Structural editing facts over the current DOM and layout. All positions
//! refer to the same document during a read. Only values survive a mutation.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// composite_edit_command.cc:486-495,666-708,868-943,1102-1118,
// apply_style_command.cc:242-353 and editing_commands_utilities.cc:866-879.
use crate::position::{EditingBoundaryCrossingRule, Position, TextAffinity};
use layout::values::DOMSelection;

#[derive(Clone, Copy, Default)]
pub struct StructuralNodeFacts {
    pub has_layout: bool,
    pub special_element: bool,
    pub richly_editable: bool,
    pub insignificant_text: bool,
    pub block: bool,
    pub block_flow: bool,
    pub list_item: bool,
    pub inline: bool,
    pub table_cell: bool,
    pub table_structure: bool,
    pub br: bool,
    pub atomic_block: bool,
    pub preserve_breaks: bool,
    pub preserve_spaces: bool,
    pub caret_min: usize,
    pub caret_max: usize,
    pub visible: bool,
}

#[derive(Clone, Copy, Default)]
pub struct BlockPlaceholderFacts {
    pub block_flow: bool,
    pub height_zero: bool,
    pub empty_list_item: bool,
}

#[derive(Clone, Copy)]
pub enum StructuralEdge {
    ParagraphStart,
    ParagraphEnd,
    BlockStart,
    BlockEnd,
}

// Kept: a command compares visible equivalents and raw DOM edges within
// one read. Raw line breaks and breaks at canonical positions can differ.
pub trait IStructuralPositionQuery {
    fn DeepEquivalent(&self, position: &Position<u64>, affinity: TextAffinity) -> Position<u64>;
    fn MostBackwardCaretPosition(&self, position: &Position<u64>) -> Position<u64>;
    fn MostForwardCaretPosition(&self, position: &Position<u64>) -> Position<u64>;
    fn PreviousCandidate(&self, position: &Position<u64>) -> Position<u64>;
    fn PreviousPosition(
        &self,
        position: &Position<u64>,
        rule: EditingBoundaryCrossingRule,
    ) -> Position<u64>;
    fn NextPosition(
        &self,
        position: &Position<u64>,
        rule: EditingBoundaryCrossingRule,
    ) -> Position<u64>;
    fn Edge(&self, position: &Position<u64>, edge: StructuralEdge) -> Position<u64>;
    fn IsRenderedCharacter(&self, position: &Position<u64>) -> bool;
    fn IsVisuallyEquivalentCandidate(&self, position: &Position<u64>) -> bool;
    fn RendersInDifferentPosition(&self, a: &Position<u64>, b: &Position<u64>) -> bool;
    fn IsStartOfLine(&self, position: &Position<u64>) -> bool;
    fn LineBreakExistsAtPosition(&self, position: &Position<u64>) -> bool;
    fn StructuralNodeFacts(&self, node: u64) -> StructuralNodeFacts;
    fn EnclosingBlock(&self, position: &Position<u64>) -> Option<u64>;
    fn CanonicalSelection(
        &self,
        anchor: &Position<u64>,
        focus: &Position<u64>,
    ) -> Option<DOMSelection>;
}

// Kept: paragraph transfer counts and scoped visible indices use different
// text iterator policies. Re-resolve indices after each layout change.
pub trait IParagraphQuery {
    fn MovingParagraphLength(&self, start: &Position<u64>, end: &Position<u64>) -> usize;
    fn MovingParagraphPositionForIndex(&self, index: usize) -> Option<Position<u64>>;
    fn IndexForVisiblePosition(&self, position: &Position<u64>) -> Option<(u64, usize)>;
    fn VisiblePositionForIndex(&self, scope: u64, index: usize) -> Option<Position<u64>>;
}

// Kept: the replacement engine needs layout facts for fragments, lists,
// placeholders, smart spacing and grapheme traversal.
pub trait IReplacementQuery {
    fn LayoutCanHaveChildren(&self, node: u64) -> bool;
    fn NodeHasVisibleLayoutText(&self, node: u64) -> bool;
    fn ListItemNumber(&self, node: u64) -> Option<i32>;
    fn InlineAlwaysCreateLineBoxes(&self, node: u64) -> Option<bool>;
    fn BlockPlaceholderFacts(&self, node: u64) -> BlockPlaceholderFacts;
    fn TestRenderingText(&self, holder: u64) -> Option<Vec<u16>>;
    fn CharacterCodePointAtVisibleBoundary(&self, position: &Position<u64>, before: bool) -> u32;
    fn MoveByGrapheme(&self, position: &Position<u64>, forward: bool) -> Position<u64>;
}

// Kept: restore both endpoints in one walk of the styled text runs.
pub trait IStyleRangeQuery {
    fn StyleTextIndices(&self, root: u64, start: &Position<u64>, end: &Position<u64>)
        -> [usize; 2];
    fn StylePositionsAtIndices(
        &self,
        root: u64,
        indices: [usize; 2],
    ) -> Option<(Position<u64>, Position<u64>)>;
    fn StyleVisiblyContained(&self, node: u64, start: &Position<u64>, end: &Position<u64>) -> bool;
    fn DistinctCandidate(&self, position: &Position<u64>, forward: bool) -> Position<u64>;
    fn HasRenderedDescendants(&self, node: u64) -> bool;
}
