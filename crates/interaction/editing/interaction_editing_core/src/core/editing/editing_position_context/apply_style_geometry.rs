//! ApplyStyleCommand's selection survives block mutations as two text indices.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! commands/apply_style_command.cc:242-353, plain_text_range.cc:59-205.
use super::text_run_positions::TextRunPositions;
use super::*;
use crate::core::editing::iterators::{
    text_iterator::{RangeLength, TextIterator},
    text_iterator_behavior::TextIteratorBehavior,
};

impl interaction_query::structural::IStyleRangeQuery for EditingPositionContext<'_> {
    fn DistinctCandidate(&self, p: &Position<u64>, forward: bool) -> Position<u64> {
        if forward {
            editing_boundaries::NextVisuallyDistinctCandidate(self, p)
        } else {
            editing_boundaries::PreviousVisuallyDistinctCandidate(self, p)
        }
    }

    fn StyleTextIndices(
        &self,
        root: u64,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> [usize; 2] {
        let origin = Position::FirstPositionInNode(root);
        let behavior =
            TextIteratorBehavior::AllVisiblePositionsIncludingShadowRootRangeLengthBehavior();
        let first = RangeLength(self, &origin, start, behavior);
        let last = if start == end {
            first
        } else {
            RangeLength(self, &origin, end, behavior)
        };
        [first, last]
    }

    // Each endpoint belongs to the first run that reaches it, including at
    // an exact run boundary. A missing endpoint leaves the selection alone.
    fn StylePositionsAtIndices(
        &self,
        root: u64,
        indices: [usize; 2],
    ) -> Option<(Position<u64>, Position<u64>)> {
        let start = Position::FirstPositionInNode(root);
        let end = Position::LastPositionInNode(self, &root);
        let mut iterator = TextIterator::new(
            self,
            &start,
            &end,
            TextIteratorBehavior::AllVisiblePositionsIncludingShadowRootRangeLengthBehavior(),
        );
        if iterator.AtEnd() && indices == [0, 0] {
            let p = Position::new(iterator.CurrentContainer(), 0);
            return Some((p.clone(), p));
        }

        let mut offset = 0;
        let mut positions = [None, None];
        while !iterator.AtEnd() {
            let length = iterator.length();
            let limit = offset + length;
            let in_run = |index| offset <= index && index <= limit;
            if !(0..2).any(|i| positions[i].is_none() && in_run(indices[i])) {
                offset = limit;
                iterator.Advance();
                continue;
            }
            let mut run = TextRunPositions::Current(self, &iterator);
            let advanced = run.ResolveEnd(self, &mut iterator, Rule::CannotCross);
            for (slot, index) in positions.iter_mut().zip(indices) {
                if slot.is_none() && in_run(index) {
                    *slot = Some(run.PositionAt(self, index - offset));
                }
            }
            if positions.iter().all(Option::is_some) {
                break;
            }
            offset = limit;
            if !advanced {
                iterator.Advance();
            }
        }
        let [start, end] = positions;
        Some((start?, end?))
    }

    fn StyleVisiblyContained(&self, node: u64, start: &Position<u64>, end: &Position<u64>) -> bool {
        let before = Position::BeforeNode(node).ToOffsetInAnchor(self);
        let after = Position::AfterNode(node).ToOffsetInAnchor(self);
        let Some(left) = compare_positions::CompareDOMPositions(self, start, &before) else {
            return false;
        };
        let Some(right) = compare_positions::CompareDOMPositions(self, &after, end) else {
            return false;
        };
        if !left.is_gt() && !right.is_gt() {
            return true;
        }
        let visible = |p: &Position<u64>| {
            VisiblePosition::Create(
                self,
                PositionWithAffinity {
                    position: p.clone(),
                    affinity: TextAffinity::Downstream,
                },
            )
            .IntoDeepEquivalent()
        };
        let same_start = visible(&before) == visible(start);
        if same_start && right.is_lt() {
            return true;
        }
        (left.is_lt() || same_start) && visible(&after) == visible(end)
    }

    fn HasRenderedDescendants(&self, node: u64) -> bool {
        self.Layout(&node)
            .is_some_and(|n| n.HasRenderedNonAnonymousDescendantsWithHeight())
    }
}
