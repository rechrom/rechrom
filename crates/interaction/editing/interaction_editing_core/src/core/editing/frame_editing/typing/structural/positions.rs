//! Structural commands read original DOM positions against the current layout.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! visible_units_paragraph.cc:161-183, editing_commands_utilities.cc:866-879,
//! composite_edit_command.cc:486-495,666-708,868-943,1102-1118.
use super::StructuralCommand;
use interaction_query::{
    position::{EditingBoundaryCrossingRule as Rule, Position, TextAffinity},
    structural::{IStructuralPositionQuery, StructuralEdge, StructuralNodeFacts},
};
use layout::values::DOMSelection;

impl StructuralCommand<'_> {
    fn ReadPosition<T: Default>(
        &self,
        p: &Position<u64>,
        read: impl FnOnce(&dyn IStructuralPositionQuery, &Position<u64>) -> T,
    ) -> T {
        if p.IsNull() {
            return T::default();
        }
        self.dom
            .WithPositions(|ctx| read(ctx.StructuralPositions(), p))
            .unwrap_or_default()
    }

    pub fn VisibleDeepEquivalent(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.DeepEquivalent(p, TextAffinity::Downstream))
    }
    pub fn UpstreamDeepEquivalent(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.DeepEquivalent(p, TextAffinity::Upstream))
    }
    pub fn MostBackwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.MostBackwardCaretPosition(p))
    }
    pub fn MostForwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.MostForwardCaretPosition(p))
    }
    pub fn PreviousCandidate(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.PreviousCandidate(p))
    }
    fn Previous(&self, p: &Position<u64>, rule: Rule) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.PreviousPosition(p, rule))
    }
    fn Next(&self, p: &Position<u64>, rule: Rule) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.NextPosition(p, rule))
    }
    pub fn PreviousPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.Previous(p, Rule::CanCross)
    }
    pub fn NextPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.Next(p, Rule::CanCross)
    }
    pub fn PreviousPositionWithinEditable(&self, p: &Position<u64>) -> Position<u64> {
        self.Previous(p, Rule::CannotCross)
    }
    pub fn NextPositionWithinEditable(&self, p: &Position<u64>) -> Position<u64> {
        self.Next(p, Rule::CannotCross)
    }

    pub fn StartOfParagraph(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.Edge(p, StructuralEdge::ParagraphStart))
    }
    pub fn EndOfParagraph(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.Edge(p, StructuralEdge::ParagraphEnd))
    }
    pub fn StartOfBlock(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.Edge(p, StructuralEdge::BlockStart))
    }
    pub fn EndOfBlock(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| ctx.Edge(p, StructuralEdge::BlockEnd))
    }

    // Derive the boundary from the original position. Compare both deep
    // equivalents in one layout. Only IsBlockEdge accepts two null positions.
    fn MatchesEdge(&self, p: &Position<u64>, edge: StructuralEdge, allow_null: bool) -> bool {
        if p.IsNull() {
            return allow_null;
        }
        self.dom
            .WithPositions(|ctx| {
                let positions = ctx.StructuralPositions();
                let visible = positions.DeepEquivalent(p, TextAffinity::Downstream);
                if !allow_null && visible.IsNull() {
                    return false;
                }
                let boundary = positions.Edge(p, edge);
                if boundary.IsNull() {
                    return visible.IsNull();
                }
                visible == positions.DeepEquivalent(&boundary, TextAffinity::Downstream)
            })
            .unwrap_or(allow_null)
    }

    pub fn IsStartOfParagraph(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, StructuralEdge::ParagraphStart, false)
    }
    pub fn IsEndOfParagraph(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, StructuralEdge::ParagraphEnd, false)
    }
    pub fn IsStartOfBlock(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, StructuralEdge::BlockStart, false)
    }
    pub fn IsEndOfBlock(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, StructuralEdge::BlockEnd, false)
    }
    pub(crate) fn MatchesBlockEdge(&self, p: &Position<u64>, start: bool) -> bool {
        self.MatchesEdge(
            p,
            if start {
                StructuralEdge::BlockStart
            } else {
                StructuralEdge::BlockEnd
            },
            true,
        )
    }

    pub fn IsRenderedCharacter(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, |ctx, p| ctx.IsRenderedCharacter(p))
    }
    pub fn IsVisuallyEquivalentCandidate(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, |ctx, p| ctx.IsVisuallyEquivalentCandidate(p))
    }
    pub fn RendersInDifferentPosition(&self, a: &Position<u64>, b: &Position<u64>) -> bool {
        !b.IsNull() && self.ReadPosition(a, |ctx, a| ctx.RendersInDifferentPosition(a, b))
    }
    pub fn IsStartOfLine(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, |ctx, p| ctx.IsStartOfLine(p))
    }
    pub fn LineBreakExistsAtVisiblePosition(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, |ctx, p| {
            let visible = ctx.DeepEquivalent(p, TextAffinity::Downstream);
            ctx.LineBreakExistsAtPosition(&visible)
        })
    }
    pub fn NodeFacts(&self, node: u64) -> StructuralNodeFacts {
        self.dom
            .WithPositions(|ctx| ctx.StructuralPositions().StructuralNodeFacts(node))
            .unwrap_or_default()
    }
    pub fn EnclosingBlock(&self, p: &Position<u64>) -> Option<u64> {
        self.ReadPosition(p, |ctx, p| ctx.EnclosingBlock(p))
    }

    pub(super) fn CanonicalSelection(
        &self,
        anchor: &Position<u64>,
        focus: &Position<u64>,
    ) -> Option<DOMSelection> {
        if anchor.IsNull() || focus.IsNull() {
            return None;
        }
        self.dom
            .WithPositions(|ctx| ctx.StructuralPositions().CanonicalSelection(anchor, focus))?
    }
}
