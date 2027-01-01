//! Synchronous navigation queries. The movement engines own the choice of
//! direction and boundary. The provider owns DOM, layout, locale and the
//! lifetime of a single prepared traversal.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// selection_modifier.cc:54-1165, selection_modifier_line.cc:240-682.
use crate::position::{
    EditingBoundaryCrossingRule as Rule, Position, PositionDOM, PositionTree, PositionWithAffinity,
    TextAffinity,
};
use foundation::{LayoutUnit, TextDirection};
pub use interaction_output::core::editing::editing_behavior::{
    EditingBehaviorType, InteractionTextSettings,
};
use layout::values::DOMSelection;
use std::cmp::Ordering;

// Kept: EditingPositionContext supplies Blink TreeScope ancestry for DOM
// positions (position.cc:60-67, tree_scope.cc:843-863). Flat traversal
// needs only PositionTree and must not infer shadow ancestry from its parents.
pub trait PositionTreeScope: PositionTree {
    fn IsShadowRoot(&self, node: &Self::Node) -> bool;
    fn ShadowHost(&self, root: &Self::Node) -> Option<Self::Node>;
    fn TreeScopeRoot(&self, node: &Self::Node) -> Self::Node;
    fn IsShadowHost(&self, node: &Self::Node) -> bool;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSegmentPosition {
    None,
    Before(usize),
    After(usize),
}
pub trait TextSegmentFinder {
    fn Find(&mut self, text: &[u16], offset: usize) -> TextSegmentPosition;
}
/// Distinguish a missing line (which searches the DOM for another line) from
/// an existing line with no usable caret (which uses the content boundary).
pub enum LinePositionResult {
    NoLine,
    Line(Option<PositionWithAffinity<u64>>),
}

#[derive(Clone, Debug)]
pub struct VisualCaretMoveResult<N> {
    pub position: PositionWithAffinity<N>,
    pub bidi_level: Option<u8>,
    pub entered_bidi_run: bool,
}
#[derive(Clone, Debug)]
pub struct VisibleSelection<N> {
    pub anchor: Position<N>,
    pub focus: Position<N>,
    pub affinity: TextAffinity,
}
impl VisibleSelection<u64> {
    /// Convert anchors without moving them or changing the selection order.
    pub fn FromDOMSelection(selection: DOMSelection) -> Self {
        let anchor = Position::from(selection.anchor);
        let affinity = if !anchor.IsNull()
            && selection.affinity == layout::values::EditingTextAffinity::Upstream
        {
            TextAffinity::Upstream
        } else {
            TextAffinity::Downstream
        };
        Self {
            anchor,
            focus: Position::from(selection.focus),
            affinity,
        }
    }
}
impl<N> Default for VisibleSelection<N> {
    fn default() -> Self {
        Self {
            anchor: Position::default(),
            focus: Position::default(),
            affinity: TextAffinity::Downstream,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisiblePosition<N> {
    position: PositionWithAffinity<N>,
}
impl<N> Default for VisiblePosition<N> {
    fn default() -> Self {
        Self {
            position: PositionWithAffinity::default(),
        }
    }
}
impl VisiblePosition<u64> {
    pub fn IsNull(&self) -> bool {
        self.position.position.IsNull()
    }
    pub fn DeepEquivalent(&self) -> &Position<u64> {
        &self.position.position
    }
    pub fn IntoDeepEquivalent(self) -> Position<u64> {
        self.position.position
    }
    pub fn ToPositionWithAffinity(&self) -> &PositionWithAffinity<u64> {
        &self.position
    }

    /// The provider has already resolved affinity and the deep equivalent.
    pub fn FromCanonical(position: PositionWithAffinity<u64>) -> Self {
        Self { position }
    }
    pub fn Create(
        context: &(impl IVisiblePositionQuery + ?Sized),
        position: PositionWithAffinity<u64>,
    ) -> Self {
        context.VisiblePosition(position)
    }
    pub fn CreateDownstream(
        context: &(impl IVisiblePositionQuery + ?Sized),
        position: PositionWithAffinity<u64>,
    ) -> Self {
        debug_assert_eq!(position.affinity, TextAffinity::Downstream);
        context.VisiblePosition(position)
    }
}

// Kept: both DOM deletion and flat-tree navigation resolve visible carets.
pub trait IVisiblePositionQuery {
    fn VisiblePosition(&self, position: PositionWithAffinity<u64>) -> VisiblePosition<u64>;
}

// Kept: text and line movement constrain their final candidate the same way.
pub trait IEditingBoundaryQuery {
    fn AdjustForEditingBoundary(
        &self,
        candidate: PositionWithAffinity<u64>,
        start: &Position<u64>,
        forward: bool,
    ) -> PositionWithAffinity<u64>;
}

// Kept: the finder borrows each inline text run directly during the search.
pub trait ITextNavigationQuery: IEditingBoundaryQuery {
    fn FindBoundary(
        &self,
        position: &Position<u64>,
        finder: &mut dyn TextSegmentFinder,
        backward: bool,
    ) -> Position<u64>;
}

// Kept: a word provider needs only the locale's word boundaries.
pub trait IWordNavigationQuery: ITextNavigationQuery {
    fn PrecedingWordBoundary(&self, text: &[u16], offset: usize) -> Option<usize>;
    fn FollowingWordBoundary(&self, text: &[u16], offset: usize) -> Option<usize>;
}

// Kept: sentence edges use the same service as sentence movement.
pub trait ISentenceNavigationQuery: ITextNavigationQuery {
    fn PrecedingSentenceBoundary(&self, text: &[u16], offset: usize) -> Option<usize>;
    fn FollowingSentenceBoundary(&self, text: &[u16], offset: usize) -> Option<usize>;
    fn StartOfSentence(&self, position: &Position<u64>) -> Position<u64>;
    fn EndOfSentence(&self, position: &Position<u64>) -> PositionWithAffinity<u64>;
}

// Kept: PositionDOM and PositionTreeScope supply the current flat-tree strategy.
pub trait ILineNavigationQuery:
    IEditingBoundaryQuery + IVisiblePositionQuery + PositionDOM<Node = u64> + PositionTreeScope
{
    fn IsVisuallyEquivalentCandidate(&self, position: &Position<u64>) -> bool;
    fn AdjustInlinePosition(
        &self,
        position: PositionWithAffinity<u64>,
    ) -> PositionWithAffinity<u64>;
    fn HasInlineFormattingContext(&self, position: &Position<u64>) -> bool;
    fn RootEditableElementInDOM(&self, node: &u64) -> Option<u64>;
    fn HasLayoutObject(&self, node: &u64) -> bool;
    fn IsEditable(&self, node: &u64) -> bool;
    fn InSameLine(&self, a: &PositionWithAffinity<u64>, b: &PositionWithAffinity<u64>) -> bool;
    fn HighestEditableRoot(&self, p: &Position<u64>) -> Option<u64>;
    fn IsBR(&self, node: &u64) -> bool;
    fn CaretMaxOffset(&self, node: &u64) -> usize;
    fn CaretMinOffset(&self, node: &u64) -> usize;
    fn MostForwardCaretPosition(&self, p: &Position<u64>) -> Position<u64>;
    fn MostBackwardCaretPosition(&self, p: &Position<u64>) -> Position<u64>;
    fn IsLayoutBlock(&self, n: &u64) -> bool;
    fn DOMContains(&self, a: &u64, n: &u64) -> bool;
    fn IsEditablePosition(&self, p: &Position<u64>) -> bool;
    fn DocumentElement(&self, node: &u64) -> Option<u64>;
    fn IsLayoutBlockFlowNode(&self, node: &u64) -> bool;
    fn NativeLogicalStartOfLine(
        &self,
        position: &PositionWithAffinity<u64>,
    ) -> PositionWithAffinity<u64>;
    fn NativeLogicalEndOfLine(
        &self,
        position: &PositionWithAffinity<u64>,
    ) -> PositionWithAffinity<u64>;
    fn NativePositionOnLine(
        &self,
        position: &PositionWithAffinity<u64>,
        coordinate: LayoutUnit,
        adjacent: Option<bool>,
        only_editable: bool,
    ) -> LinePositionResult;
    fn AtomicInlineFormattingContextNode(&self, position: &Position<u64>) -> Option<u64>;
}

// Kept: a single provider supplies every child for the entire move.
pub trait ISelectionMovementQuery:
    ILineNavigationQuery + IWordNavigationQuery + ISentenceNavigationQuery
{
    fn RootUserSelectAllForNode(&self, node: &u64) -> Option<u64>;
    fn ParagraphBoundary(&self, position: &Position<u64>, end: bool, rule: Rule) -> Position<u64>;
    fn AdjacentCharacter(
        &self,
        position: &PositionWithAffinity<u64>,
        forward: bool,
    ) -> VisiblePosition<u64>;
    fn ContentBoundary(&self, position: &Position<u64>, editable: bool, end: bool)
        -> Position<u64>;
    fn ComparePositions(&self, a: &Position<u64>, b: &Position<u64>) -> Option<Ordering>;
    fn EnclosingBlock(&self, position: &Position<u64>, rule: Rule) -> Option<u64>;
    fn BoundaryCaretPosition(&self, p: &Position<u64>, rule: Rule, backward: bool)
        -> Position<u64>;
    fn FlatSelectionPositions(&self, selection: DOMSelection) -> VisibleSelection<u64>;
    fn PageMovementFacts(&self, node: u64) -> Option<(bool, i32, i32)>;
    fn BidiVisualOrderCaretMovementEnabled(&self) -> bool;
    fn SelectionFocusAffinityEnabled(&self) -> bool;
    fn ModifyParagraphCrossEditingBoundaryEnabled(&self) -> bool;
    fn Behavior(&self) -> EditingBehaviorType;
    fn WithPreparedMovement(&self, run: &mut dyn FnMut() -> bool) -> bool;
    fn IsSpatialNavigationEnabled(&self) -> bool;
    fn CreateVisibleSelectionInFlatTree(
        &self,
        selection: &VisibleSelection<u64>,
    ) -> VisibleSelection<u64>;
    fn CreateVisibleSelectionInDOMTree(
        &self,
        selection: &VisibleSelection<u64>,
    ) -> VisibleSelection<u64>;
    fn LayoutTextDirection(&self, node: &u64) -> Option<TextDirection>;
    fn NativeCaretDirections(
        &self,
        adjusted: &PositionWithAffinity<u64>,
    ) -> Option<(TextDirection, TextDirection)>;
    fn NativeMoveCaretVisually(
        &self,
        position: &PositionWithAffinity<u64>,
        level: Option<u8>,
        entered: bool,
        right: bool,
    ) -> VisualCaretMoveResult<u64>;
    fn CaretLineDirectionCoordinateIgnoringTransforms(
        &self,
        position: &PositionWithAffinity<u64>,
    ) -> Option<LayoutUnit>;
    fn AbsoluteCaretBounds(&self, position: &PositionWithAffinity<u64>) -> gfx::Rect;
}
