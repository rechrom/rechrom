// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-1524.
//! Flat range reads over the existing editing iterator and visible positions.
use super::PositionTree;
use crate::core::editing::position_iterator::PositionIterator;
use crate::core::editing::{
    editing_position_context::{EditingPositionContext, FlatSelection},
    editing_strategy,
    iterators::{
        text_iterator::{RangeLength, TextIterator},
        text_iterator_behavior::TextIteratorBehavior,
    },
    position::{Position, PositionWithAffinity, TextAffinity},
    visible_navigation,
    visible_position::VisiblePosition,
    visible_units::{self, EditingBoundaryCrossingRule as Rule, SnapToClient},
};
use interaction_query::flat_tree::IFlatRangeQuery;
use layout::values::EditingPosition;
use layout::values::{DOMSelection, EditingPositionWithAffinity};
use std::cmp::Ordering;

fn OrderedRange(
    ctx: &EditingPositionContext<'_>,
    selection: DOMSelection,
) -> (Position<u64>, Position<u64>) {
    let (a, f, _) = FlatSelection(ctx, selection);
    if ctx.ComparePositions(&a, &f) == Some(Ordering::Greater) {
        (f, a)
    } else {
        (a, f)
    }
}

fn TextBehavior(ctx: &EditingPositionContext<'_>, start: &Position<u64>) -> TextIteratorBehavior {
    let mut behavior = TextIteratorBehavior::default();
    behavior.SetEmitsObjectReplacementCharacter(
        start.AnchorNode().is_some_and(|node| ctx.IsEditable(node)),
    );
    behavior
}

impl IFlatRangeQuery for EditingPositionContext<'_> {
    fn RangeLength(&self, selection: DOMSelection) -> usize {
        let (start, end) = OrderedRange(self, selection);
        if start.IsNull() || end.IsNull() {
            return 0;
        }
        RangeLength(self, &start, &end, TextBehavior(self, &start))
    }
    fn HasSelectableWord(&self, selection: DOMSelection) -> bool {
        let (start, end) = OrderedRange(self, selection);
        if start.IsNull() || end.IsNull() {
            return false;
        }
        let mut text = TextIterator::new(self, &start, &end, TextBehavior(self, &start));
        let mut first = true;
        while !text.AtEnd() {
            for index in 0..text.length() {
                let ch = text.CharacterAt(index);
                if first && ch == 10 {
                    return false;
                }
                if !foundation::unicode::IsSpaceOrNewline(ch) {
                    return true;
                }
                first = false;
            }
            text.Advance();
        }
        false
    }
    fn RootUserSelectAllBounds(
        &self,
        id: u64,
    ) -> Option<(EditingPositionWithAffinity, EditingPositionWithAffinity)> {
        let root = editing_strategy::RootUserSelectAllForNode(self, &id)?;
        let start = visible_units::MostBackwardCaretPosition(
            self,
            &Position::BeforeNode(root),
            Rule::CanCross,
            SnapToClient::Editing,
        );
        let end = visible_units::MostForwardCaretPosition(
            self,
            &Position::AfterNode(root),
            Rule::CanCross,
            SnapToClient::Editing,
        );
        let native = |position| {
            self.NativeCaretPosition(&PositionWithAffinity {
                position,
                affinity: TextAffinity::Downstream,
            })
        };
        Some((native(start)?, native(end)?))
    }
    fn IsLastPositionInEditableRoot(
        &self,
        position: EditingPosition,
        selection: DOMSelection,
    ) -> bool {
        let (start, _) = OrderedRange(self, selection);
        let Some(root) = self.RootEditableElementOf(&start) else {
            return false;
        };
        let last = VisiblePosition::Create(
            self,
            PositionWithAffinity {
                position: Position::LastPositionInNode(self, &root),
                affinity: TextAffinity::Downstream,
            },
        );
        let position = self.SourceCaretPosition(EditingPositionWithAffinity {
            position,
            affinity: selection.affinity,
        });
        position.position == *last.DeepEquivalent()
    }
    fn SkipWhitespace(
        &self,
        position: EditingPositionWithAffinity,
    ) -> Option<EditingPositionWithAffinity> {
        let mut caret = self.SourceCaretPosition(position);
        caret.position = visible_navigation::SkipWhitespace(self, &caret.position);
        self.NativeCaretPosition(&caret)
    }

    fn IsNonSelectableLayoutElement(&self, node: u64) -> bool {
        !self.IsText(&node) && self.HasLayoutObject(&node) && !self.IsSelectable(&node)
    }

    // selection_controller.cc:209-262, position_iterator.cc:40-392.
    fn VisitPositions(
        &self,
        from: EditingPositionWithAffinity,
        forward: bool,
        visit: &mut dyn FnMut(EditingPositionWithAffinity, Option<u64>) -> bool,
    ) {
        let mut iter = PositionIterator::new(self, &self.SourceCaretPosition(from).position);
        while !(if forward {
            iter.AtEnd(self)
        } else {
            iter.AtStart(self)
        }) {
            let caret = self
                .NativeCaretPosition(&PositionWithAffinity {
                    position: iter.ComputePosition(self),
                    affinity: TextAffinity::Downstream,
                })
                .unwrap_or(from);
            if !visit(caret, iter.GetNode().copied()) {
                break;
            }
            if forward {
                iter.Increment(self)
            } else {
                iter.Decrement(self)
            }
        }
    }
}
