//! SelectionController geometry, projected through the active flat tree.
//! No cursor, document reference or borrowed fragment escapes a query.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/editing/selection_controller.cc:72-1524 and bidi_adjustment.cc:536-589.
use super::{
    visible_navigation, visible_selection, DomSelection, EditingPositionContext, FlatSelection,
    Position, PositionTree, PositionWithAffinity, Rule, TextAffinity, VisiblePosition,
};
use crate::core::editing::{
    bidi_adjustment,
    selection_adjuster::{self, WordInclusion},
    text_granularity::TextGranularity,
};
use interaction_query::IFlatTreeQuery;
use layout::values::{
    DOMSelection, EditingPosition, EditingPositionOptions, EditingPositionWithAffinity as Caret,
    EditingTextAffinity,
};
use std::cmp::Ordering;

impl EditingPositionContext<'_> {
    fn Endpoint(&self, position: Position<u64>, affinity: TextAffinity) -> Option<Caret> {
        self.NativeCaretPosition(&PositionWithAffinity { position, affinity })
    }
}

impl IFlatTreeQuery for EditingPositionContext<'_> {
    fn CanStartSelection(
        &self,
        node: u64,
    ) -> Result<bool, interaction_query::flat_tree::SelectionStartNeedsLayoutTreeUpdate> {
        interaction_hit_testing::core::dom::node_hit_test::CanStartSelection(
            &self.SelectionStartFacts(node),
        )
    }
    fn CanStartSelectionAfterLayoutTreeUpdate(&self, node: u64) -> bool {
        interaction_hit_testing::core::dom::node_hit_test::CanStartSelectionAfterLayoutTreeUpdate(
            &self.SelectionStartFacts(node),
        )
    }

    fn Compare(&self, a: EditingPosition, b: EditingPosition) -> Option<Ordering> {
        let flat = |position| {
            self.SourceCaretPosition(Caret {
                position,
                affinity: EditingTextAffinity::Downstream,
            })
            .position
        };
        self.ComparePositions(&flat(a), &flat(b))
    }
    fn Equivalent(&self, a: Caret, b: Caret) -> bool {
        self.SourceCaretPosition(a)
            .position
            .IsEquivalent(self, &self.SourceCaretPosition(b).position)
    }
    fn VisibleCaret(&self, position: Caret) -> Option<Caret> {
        let p = VisiblePosition::Create(self, self.SourceCaretPosition(position));
        self.NativeCaretPosition(p.ToPositionWithAffinity())
    }
    fn IsValidDOMPosition(&self, position: Caret) -> bool {
        self.IsValidDOMPosition(position)
    }
    fn VisibleFlatSelection(&self, selection: DOMSelection) -> Option<DOMSelection> {
        self.VisibleFlatSelection(selection)
    }
    fn SelectionHasFocus(&self, selection: Option<DOMSelection>, focused: Option<u64>) -> bool {
        self.SelectionHasFocus(selection, focused)
    }
    fn IsSelectable(&self, node: u64) -> bool {
        self.IsSelectable(&node)
    }
    fn NodeIsDraggable(&self, node: u64) -> bool {
        self.NodeIsDraggable(node)
    }
    fn RootEditableHasChildren(&self, node: u64) -> Option<bool> {
        let p = Position::FirstPositionInOrBeforeNode(self, &node);
        let root = self.RootEditableElementOf(&p)?;
        Some(self.Dom().ChildCount(&root) > 0)
    }
    fn EnclosingBlock(&self, node: u64) -> Option<u64> {
        self.EnclosingBlock(
            &Position::FirstPositionInOrBeforeNode(self, &node),
            Rule::CanCross,
        )
    }
    fn FirstVisibleInOrBefore(&self, node: u64) -> Option<Caret> {
        let p = VisiblePosition::Create(
            self,
            PositionWithAffinity {
                position: Position::FirstPositionInOrBeforeNode(self, &node),
                affinity: TextAffinity::Downstream,
            },
        );
        self.NativeCaretPosition(p.ToPositionWithAffinity())
    }
    fn FirstPositionInNode(&self, node: u64) -> Option<Caret> {
        self.Endpoint(
            Position::FirstPositionInNode(node),
            TextAffinity::Downstream,
        )
    }
    fn LastPositionInNode(&self, node: u64) -> Option<Caret> {
        self.Endpoint(
            Position::LastPositionInNode(self, &node),
            TextAffinity::Downstream,
        )
    }
    fn ParentAnchoredPosition(&self, position: Caret) -> Option<Caret> {
        let p = self.SourceCaretPosition(position);
        self.Endpoint(p.position.ParentAnchoredEquivalent(self), p.affinity)
    }
    fn PreviousPosition(&self, position: Caret) -> Option<Caret> {
        let p = self.SourceCaretPosition(position);
        let previous = visible_navigation::PreviousPositionOf(self, &p.position, Rule::CanCross);
        self.NativeCaretPosition(previous.ToPositionWithAffinity())
    }
    fn PositionRespectingEditingBoundary(
        &self,
        anchor: EditingPosition,
        target: u64,
        hit: Caret,
        point: foundation::PhysicalOffset,
        options: EditingPositionOptions,
    ) -> Option<Caret> {
        self.PositionRespectingEditingBoundary(anchor, target, hit, point, options)
    }
    fn ExpandWithGranularity(
        &self,
        selection: DOMSelection,
        granularity: TextGranularity,
    ) -> Option<DOMSelection> {
        let (a, f, affinity) = FlatSelection(self, selection);
        DomSelection(
            self,
            visible_selection::ComputeVisibleSelectionInFlatTree(
                self,
                &a,
                &f,
                affinity,
                granularity,
                WordInclusion::Default,
            ),
        )
    }
    fn StartRespectingGranularity(
        &self,
        position: Caret,
        granularity: TextGranularity,
    ) -> Option<Caret> {
        let p = self.SourceCaretPosition(position);
        self.Endpoint(
            selection_adjuster::ComputeStartRespectingGranularity(
                self,
                &p,
                granularity,
                WordInclusion::Default,
            ),
            p.affinity,
        )
    }
    fn EndRespectingGranularity(
        &self,
        start: Caret,
        position: Caret,
        granularity: TextGranularity,
    ) -> Option<Caret> {
        let start = self.SourceCaretPosition(start);
        let p = self.SourceCaretPosition(position);
        self.Endpoint(
            selection_adjuster::ComputeEndRespectingGranularity(
                self,
                &start.position,
                &p,
                granularity,
                WordInclusion::Default,
            ),
            p.affinity,
        )
    }
    fn AdjustAtBidiBoundary(&self, a: Caret, b: Caret) -> Option<DOMSelection> {
        let (a, b) = bidi_adjustment::AdjustForRangeSelection(
            self,
            &self.SourceCaretPosition(a),
            &self.SourceCaretPosition(b),
        );
        Some(DOMSelection {
            anchor: self.Endpoint(a, TextAffinity::Downstream)?.position,
            focus: self.Endpoint(b, TextAffinity::Downstream)?.position,
            affinity: EditingTextAffinity::Downstream,
        })
    }
}
