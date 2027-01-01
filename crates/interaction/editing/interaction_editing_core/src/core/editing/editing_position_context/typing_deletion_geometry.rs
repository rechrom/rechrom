//! Read-only geometry for one synchronous typing deletion query.
//! Source typing_command.cc:179-193,931-1067,1124-1223.
use super::*;
use crate::core::editing::visible_selection::VisibleSelection;
use crate::core::editing::{
    backspace_state_machine::PreviousBackwardDeletionOffset, visible_navigation,
    visible_units_commands,
};
use interaction_query::deletion::{AnonymousPlaceholderFacts, IDeletionQuery, ITargetRangeQuery};

impl ITargetRangeQuery for EditingPositionContext<'_> {
    fn VisibleDOMSelection(&self, selection: DOMSelection) -> VisibleSelection<u64> {
        self.VisibleDOMSelection(selection)
    }
    fn ComparePositions(&self, a: &Position<u64>, b: &Position<u64>) -> Option<std::cmp::Ordering> {
        self.ComparePositions(a, b)
    }
    fn StaticRange(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> Option<dom::DOMStaticRange> {
        self.StaticRange(start, end)
    }
    fn PreviousBackwardDeletionPosition(&self, position: &Position<u64>) -> Position<u64> {
        position.PreviousWithOffset(self, |node, offset| {
            if offset <= 1 {
                return 0;
            }
            if !self.IsText(node) {
                return offset - 1;
            }
            PreviousBackwardDeletionOffset(&self.CharacterDataUTF16ForDeletion(node), offset)
        })
    }
}

impl IDeletionQuery for EditingPositionContext<'_> {
    fn VisibleSelectionForDeletion(&self, selection: DOMSelection) -> VisibleSelection<u64> {
        CreateVisibleDOMSelectionForFocus(
            self.document,
            self.layout.expect("resident deletion geometry"),
            Some(selection),
        )
        .map(VisibleSelection::FromDOMSelection)
        .unwrap_or_default()
    }
    fn PreviousPosition(&self, p: &Position<u64>) -> VisiblePosition<u64> {
        visible_navigation::PreviousPositionOf(self, p, Rule::CannotCross)
    }
    fn NextPosition(&self, p: &PositionWithAffinity<u64>) -> VisiblePosition<u64> {
        visible_navigation::NextPositionOf(self, p, Rule::CannotCross)
    }
    fn MostForwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.MostForwardCaretPosition(p)
    }
    fn MostBackwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.MostBackwardCaretPosition(p)
    }
    fn IsStartOfParagraph(&self, p: &VisiblePosition<u64>) -> bool {
        visible_units_commands::IsStartOfParagraph(self, p)
    }
    fn EndOfParagraph(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64> {
        visible_units_commands::EndOfParagraph(self, p)
    }
    fn IsEndOfParagraph(&self, p: &VisiblePosition<u64>) -> bool {
        visible_units_commands::IsEndOfParagraph(self, p)
    }
    fn EnclosingTableCell(&self, position: &Position<u64>) -> Option<u64> {
        EditingPositionContext::EnclosingTableCell(self, position)
    }
    fn TableElementJustBefore(&self, position: &VisiblePosition<u64>) -> Option<u64> {
        EditingPositionContext::TableElementJustBefore(self, position)
    }
    fn TableElementJustAfter(&self, position: &VisiblePosition<u64>) -> Option<u64> {
        let downstream = visible_units::MostForwardCaretPosition(
            self,
            position.DeepEquivalent(),
            Rule::CannotCross,
            SnapToClient::Editing,
        );
        let node = *downstream.AnchorNode()?;
        (PositionDOM::IsDisplayInsideTable(self, &node)
            && downstream.AtFirstEditingPositionForNode(self))
        .then_some(node)
    }
    fn TableCaretMinOffset(&self, node: &u64) -> usize {
        self.Layout(node)
            .and_then(|node| node.EditingTextFacts(0, false))
            .map_or(0, |facts| facts.caret_min_offset)
    }
    fn AnonymousPlaceholderFacts(&self, node: &u64) -> Option<AnonymousPlaceholderFacts<u64>> {
        let facts = self.Layout(node)?.EditingAnonymousPlaceholderFacts();
        Some(AnonymousPlaceholderFacts {
            is_br: facts.is_br,
            has_layout_sibling: facts.has_layout_sibling,
            parent_is_anonymous: facts.parent_is_anonymous,
            previous_parent_non_pseudo_node: facts.previous_parent_non_pseudo_node,
        })
    }
}
